//! Ladybird LibIPC over Mach ports.

mod memory;

use std::{
    ffi::CString,
    process::{Child, Command},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};
use mach2::{
    bootstrap::{bootstrap_port, bootstrap_register},
    mach_port::{mach_port_construct, mach_port_deallocate, mach_port_mod_refs},
    message::*,
    notify::MACH_NOTIFY_NO_SENDERS,
    port::*,
    traps::mach_task_self,
};
pub use memory::{BackingStore, Mapping};
pub(super) use memory::{file_port, theme};

use super::wire::Packet;

const BOOTSTRAP: u32 = 0x1234_cafe;
const DATA: u32 = 0x4950_c001;
const INLINE: u32 = 0x4950_c002;
const CHANNEL_PORTS: u32 = 0x4950_c002;
const HEADER: usize = size_of::<mach_msg_header_t>() / 4;
const MAX_PORTS: usize = 16_000;

unsafe extern "C" {
    fn mach_port_request_notification(
        task: u32,
        name: u32,
        id: i32,
        sync: u32,
        notify: u32,
        disposition: u32,
        previous: *mut u32,
    ) -> i32;
}

fn check(code: i32) -> Result<()> {
    ensure!(code == MACH_MSG_SUCCESS, "Mach IPC error {code:#x}");

    Ok(())
}

// A send right, including fileports and IOSurfaces received from the Hub.
pub struct Attachment(u32);

impl Drop for Attachment {
    fn drop(&mut self) {
        unsafe { mach_port_deallocate(mach_task_self(), self.0) };
    }
}

struct ReceivePort(u32);

impl ReceivePort {
    fn pair() -> Result<(Self, Attachment)> {
        let mut name = 0;
        let mut options = mach_port_options_t {
            flags: MPO_QLIMIT | MPO_INSERT_SEND_RIGHT,
            mpl: mach_port_limits_t {
                mpl_qlimit: MACH_PORT_QLIMIT_MAX,
            },
            ..Default::default()
        };
        check(unsafe { mach_port_construct(mach_task_self(), &mut options, 0, &mut name) })?;

        Ok((Self(name), Attachment(name)))
    }
}

impl Drop for ReceivePort {
    fn drop(&mut self) {
        unsafe { mach_port_mod_refs(mach_task_self(), self.0, MACH_PORT_RIGHT_RECEIVE, -1) };
    }
}

// Mach headers and descriptors are aligned to 32 bits. The kernel owns the
// layout of received descriptors, including out-of-line memory mappings.
struct Received<'a>(&'a mut [u32]);

impl Drop for Received<'_> {
    fn drop(&mut self) {
        unsafe { mach_msg_destroy(self.0.as_mut_ptr().cast()) };
    }
}

fn send(words: &mut [u32]) -> Result<()> {
    let size = size_of_val(words) as u32;
    words[1] = size;

    check(unsafe {
        mach_msg(
            words.as_mut_ptr().cast(),
            MACH_SEND_MSG | MACH_SEND_TIMEOUT,
            size,
            0,
            0,
            5000,
            0,
        )
    })
}

#[repr(C)]
#[derive(Default)]
struct Request {
    header: mach_msg_header_t,
    body: mach_msg_body_t,
    task: mach_msg_port_descriptor_t,
    trailer: mach_msg_audit_trailer_t,
}

impl Request {
    fn is_from_hub(&self, pid: u32) -> bool {
        let bits = self.header.msgh_bits;

        self.header.msgh_size as usize == std::mem::offset_of!(Request, trailer)
            && self.header.msgh_id as u32 == BOOTSTRAP
            && bits & MACH_MSGH_BITS_COMPLEX != 0
            && bits & MACH_MSGH_BITS_REMOTE_MASK == MACH_MSG_TYPE_MOVE_SEND_ONCE
            && self.body.msgh_descriptor_count == 1
            && self.task.type_ as u32 == MACH_MSG_PORT_DESCRIPTOR
            && self.task.disposition as u32 == MACH_MSG_TYPE_MOVE_SEND
            && self.trailer.msgh_trailer_size as usize >= size_of::<mach_msg_audit_trailer_t>()
            && self.trailer.msgh_audit.val[5] == pid
    }
}

impl Drop for Request {
    fn drop(&mut self) {
        unsafe { mach_msg_destroy(std::ptr::from_mut(self).cast()) };
    }
}

fn bootstrap(server: &ReceivePort, child: &mut Child) -> Result<(Reader, Writer)> {
    // The only public port is the startup listener. Authenticate the sender
    // using the kernel's audit trailer before handing over either endpoint.
    let start = Instant::now();
    loop {
        ensure!(
            start.elapsed() < Duration::from_secs(30),
            "Ladybird startup timed out"
        );
        if let Some(status) = child.try_wait()? {
            bail!("Ladybird exited before connecting ({status})");
        }

        let mut request = Request::default();
        let options = MACH_RCV_MSG | MACH_RCV_TIMEOUT | ((MACH_RCV_TRAILER_AUDIT as i32) << 24);
        let status = unsafe {
            mach_msg(
                std::ptr::from_mut(&mut request).cast(),
                options,
                0,
                size_of::<Request>() as u32,
                server.0,
                200,
                0,
            )
        };
        if status != MACH_MSG_SUCCESS {
            // No message was received, so there's nothing to destroy.
            std::mem::forget(request);
            if status == MACH_RCV_TIMED_OUT || status == MACH_RCV_TOO_LARGE {
                continue;
            }

            bail!("Mach bootstrap error {status:#x}");
        }

        if !request.is_from_hub(child.id()) {
            continue;
        }

        let (local, to_ui) = ReceivePort::pair()?;
        let (remote, to_hub) = ReceivePort::pair()?;

        // Notify the reader when the Hub drops its last send right.
        let mut previous = 0;
        check(unsafe {
            mach_port_request_notification(
                mach_task_self(),
                local.0,
                MACH_NOTIFY_NO_SENDERS,
                0,
                local.0,
                MACH_MSG_TYPE_MAKE_SEND_ONCE,
                &mut previous,
            )
        })?;

        let mut reply = [
            MACH_MSGH_BITS_COMPLEX | MACH_MSG_TYPE_MOVE_SEND_ONCE,
            0,
            request.header.msgh_remote_port,
            0,
            0,
            CHANNEL_PORTS,
            2,
            remote.0,
            0,
            MACH_MSG_TYPE_MOVE_RECEIVE << 16,
            to_ui.0,
            0,
            MACH_MSG_TYPE_COPY_SEND << 16,
        ];
        send(&mut reply)?;

        // The reply consumed the send-once right and remote receive right.
        request.header.msgh_remote_port = MACH_PORT_NULL;
        std::mem::forget(remote);

        let reader = Reader {
            port: local,
            buffer: vec![0; HEADER + 1 + MAX_PORTS * 3 + 4 + 2],
        };

        return Ok((reader, Writer { port: to_hub }));
    }
}

pub fn spawn(command: &mut Command) -> Result<(Child, Reader, Writer)> {
    let (server, registration) = ReceivePort::pair()?;
    let name = format!("org.janua.hub.{:016x}", rand::random::<u64>());
    let service = CString::new(name.as_str())?;
    check(unsafe {
        bootstrap_register(bootstrap_port, service.as_ptr().cast_mut(), registration.0)
    })
    .context("Could not register the Ladybird Mach server")?;

    let mut child = command.arg(format!("--ui-mach-server={name}")).spawn()?;

    match bootstrap(&server, &mut child) {
        Ok((reader, writer)) => Ok((child, reader, writer)),
        Err(err) => {
            let _ = child.kill();
            let _ = child.wait();

            Err(err)
        }
    }
}

pub struct Writer {
    port: Attachment,
}

impl Writer {
    pub fn disconnect(self) {
        // Closing the send right delivers MACH_NOTIFY_NO_SENDERS to the Hub.
        drop(self);
    }

    pub fn send(&mut self, bytes: &[u8], handles: &[Attachment]) -> Result<()> {
        let len = u32::try_from(bytes.len())?;
        let ports = if handles.is_empty() {
            0
        } else {
            4 + size_of::<mach_msg_port_descriptor_t>() * handles.len()
        };
        let inline = size_of::<mach_msg_header_t>() + ports + 4 + bytes.len() <= 4096;
        let descriptors = handles.len() as u32 + u32::from(!inline);
        let mut words = vec![
            MACH_MSG_TYPE_COPY_SEND,
            0,
            self.port.0,
            0,
            0,
            if inline { INLINE } else { DATA },
        ];
        if descriptors != 0 {
            words[0] |= MACH_MSGH_BITS_COMPLEX;
            words.push(descriptors);
        }
        for port in handles {
            words.extend([port.0, 0, MACH_MSG_TYPE_COPY_SEND << 16]);
        }

        if inline {
            words.push(len);
            let (full, tail) = bytes.as_chunks::<4>();
            words.extend(full.iter().copied().map(u32::from_ne_bytes));
            if !tail.is_empty() {
                let mut last = [0; 4];
                last[..tail.len()].copy_from_slice(tail);
                words.push(u32::from_ne_bytes(last));
            }
        } else {
            // The kernel copies the borrowed bytes before mach_msg returns.
            let address = bytes.as_ptr() as u64;
            let flags = MACH_MSG_OOL_DESCRIPTOR << 24 | MACH_MSG_VIRTUAL_COPY << 8;
            words.extend([address as u32, (address >> 32) as u32, flags, len]);
        }

        send(&mut words)
    }
}

pub struct Reader {
    port: ReceivePort,
    buffer: Vec<u32>,
}

impl Reader {
    pub fn recv(&mut self) -> Result<Packet> {
        check(unsafe {
            mach_msg(
                self.buffer.as_mut_ptr().cast(),
                MACH_RCV_MSG,
                0,
                size_of_val(self.buffer.as_slice()) as u32,
                self.port.0,
                0,
                0,
            )
        })?;

        Received(&mut self.buffer).packet()
    }
}

impl Received<'_> {
    fn packet(&mut self) -> Result<Packet> {
        let words = &mut *self.0;
        let id = words[5];
        ensure!(id != MACH_NOTIFY_NO_SENDERS as u32, "Ladybird disconnected");
        ensure!(id == DATA || id == INLINE, "Invalid Ladybird message");

        let complex = words[0] & MACH_MSGH_BITS_COMPLEX != 0;
        let size = words[1] as usize / 4;
        let mut body = words
            .get_mut(HEADER..size)
            .context("Invalid Mach message size")?;
        let mut handles = Vec::new();
        if complex {
            let (&mut count, rest) = body.split_first_mut().context("Missing descriptor count")?;
            let ports = (count as usize)
                .checked_sub(usize::from(id == DATA))
                .context("Missing payload")?;
            ensure!(
                ports <= MAX_PORTS && rest.len() >= ports * 3,
                "Invalid port count"
            );
            let (descriptors, payload) = rest.split_at_mut(ports * 3);
            body = payload;
            for port in descriptors.as_chunks_mut::<3>().0 {
                ensure!(
                    port[2] >> 16 == MACH_MSG_TYPE_MOVE_SEND
                        && !matches!(port[0], MACH_PORT_NULL | MACH_PORT_DEAD),
                    "Invalid Mach port"
                );
                // Transfer ownership out of the message before mach_msg_destroy.
                handles.push(Attachment(std::mem::take(&mut port[0])));
            }
        }

        let (data, len) = if id == DATA {
            ensure!(
                complex && body.len() == 4 && body[2] >> 24 == MACH_MSG_OOL_DESCRIPTOR,
                "Invalid Mach payload"
            );

            let address = body[0] as usize | ((body[1] as usize) << 32);

            (address as *const u8, body[3] as usize)
        } else {
            let (&len, data) = body.split_first().context("Missing message length")?;
            ensure!(len as usize <= size_of_val(data), "Truncated Mach payload");

            (data.as_ptr().cast(), len as usize)
        };
        ensure!(
            !data.is_null() && (1..=64 * 1024 * 1024).contains(&len),
            "Invalid Mach payload size"
        );

        // Either the inline buffer or a kernel-mapped region owned by message.
        let bytes = unsafe { std::slice::from_raw_parts(data, len) }.to_vec();

        Ok(Packet { bytes, handles })
    }
}

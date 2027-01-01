//! Unix LibIPC frames. File descriptors accompany the first byte of each header.
//!
use std::{
    fs::File,
    io::{IoSlice, IoSliceMut, Read, Write},
    net::Shutdown,
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::{net::UnixStream, process::CommandExt},
    },
    process::{Child, Command},
};

use anyhow::{Result, ensure};
use nix::{
    fcntl::{FcntlArg, FdFlag, fcntl},
    sys::{
        memfd::{MFdFlags, memfd_create},
        socket::{ControlMessage, ControlMessageOwned, MsgFlags, recvmsg, sendmsg},
    },
};

use super::wire::{Packet, Reader, Wire};

pub type Attachment = File;

pub(super) fn theme(bytes: &[u8]) -> Result<Attachment> {
    // The Hub seals the buffer against shrinking before reading it.
    let flags = MFdFlags::MFD_CLOEXEC | MFdFlags::MFD_ALLOW_SEALING;
    let mut file = File::from(memfd_create(c"janua-theme", flags)?);
    file.write_all(bytes)?;

    Ok(file)
}

pub struct Mapping(memmap2::Mmap);

impl Mapping {
    pub fn read(file: &Attachment, len: usize) -> Result<Self> {
        ensure!(
            len > 0 && len <= 512 * 1024 * 1024 && file.metadata()?.len() >= len as u64,
            "Invalid shared memory size"
        );

        // The compositor keeps each shared bitmap allocated until retirement.
        Ok(Self(unsafe {
            memmap2::MmapOptions::new().len(len).map(file)?
        }))
    }

    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
}

pub struct Channel(UnixStream);

pub fn spawn(command: &mut Command) -> Result<(Child, Channel, Channel)> {
    let (local, remote) = UnixStream::pair()?;
    command.env(
        "INHERITED_HANDLES",
        format!("ipc:socket:{}", remote.as_raw_fd()),
    );
    // Change CLOEXEC only in the child. No allocations or locks between fork and exec.
    unsafe {
        command.pre_exec(move || {
            fcntl(&remote, FcntlArg::F_SETFD(FdFlag::empty()))?;

            Ok(())
        });
    }
    let writer = local.try_clone()?;

    Ok((command.spawn()?, Channel(local), Channel(writer)))
}

impl Channel {
    pub fn disconnect(&self) {
        let _ = self.0.shutdown(Shutdown::Both);
    }

    pub fn send(&mut self, bytes: &[u8], handles: &[Attachment]) -> Result<()> {
        ensure!(bytes.len() <= 65536, "IPC message too large");
        let mut frame = Vec::with_capacity(bytes.len() + 12);
        frame.put(0u32);
        frame.put(bytes.len() as u32);
        frame.put(handles.len() as u32);
        frame.extend(bytes);

        let mut written = 0;
        if !handles.is_empty() {
            let rights: Vec<_> = handles.iter().map(AsRawFd::as_raw_fd).collect();
            written = sendmsg::<()>(
                self.0.as_raw_fd(),
                &[IoSlice::new(&frame)],
                &[ControlMessage::ScmRights(&rights)],
                MsgFlags::MSG_NOSIGNAL,
                None,
            )?;
        }
        self.0.write_all(&frame[written..])?;

        Ok(())
    }

    pub fn recv(&mut self) -> Result<Packet> {
        let mut handles = vec![];
        loop {
            let mut header = [0; 12];
            let mut space = nix::cmsg_space!([i32; 253]);
            let mut iov = [IoSliceMut::new(&mut header)];

            let msg = recvmsg::<()>(
                self.0.as_raw_fd(),
                &mut iov,
                Some(&mut space),
                MsgFlags::MSG_CMSG_CLOEXEC,
            )?;

            for control in msg.cmsgs()? {
                if let ControlMessageOwned::ScmRights(fds) = control {
                    // recvmsg transfers ownership of these descriptors.
                    handles.extend(fds.into_iter().map(|fd| unsafe { File::from_raw_fd(fd) }));
                }
            }

            ensure!(
                msg.bytes != 0 && handles.len() <= 16001,
                "Ladybird socket closed"
            );

            let read = msg.bytes;
            self.0.read_exact(&mut header[read..])?;

            let mut r = Reader(&header);
            let kind = r.u32()?;
            let len = r.u32()? as usize;
            let count = r.u32()? as usize;

            if kind == 1 && len == 0 {
                continue;
            }

            ensure!(
                count == handles.len() && len <= 64 * 1024 * 1024,
                "Invalid socket frame"
            );

            let bytes = if kind == 2 && count != 0 {
                Mapping::read(&handles.pop().unwrap(), len)?
                    .bytes()
                    .to_vec()
            } else {
                ensure!(kind == 0 && len <= 65536, "Invalid inline message");
                let mut bytes = vec![0; len];
                self.0.read_exact(&mut bytes)?;
                bytes
            };

            return Ok(Packet { bytes, handles });
        }
    }
}

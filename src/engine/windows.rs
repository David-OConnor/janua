//! Windows LibIPC transport. The Hub brokers shared sections over a second duplex pipe.
use std::{
    ffi::OsStr,
    io::{self, Read, Write},
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    process::{Child, Command},
    ptr::{null, null_mut},
    sync::{Arc, Mutex},
};

use anyhow::{Result, ensure};
use windows_sys::Win32::{
    Foundation::{ERROR_IO_PENDING, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE},
    Security::SECURITY_ATTRIBUTES,
    Storage::FileSystem::{
        CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, OPEN_EXISTING,
        PIPE_ACCESS_DUPLEX, ReadFile, WriteFile,
    },
    System::{
        IO::{GetOverlappedResult, OVERLAPPED},
        Memory::{
            CreateFileMappingW, FILE_MAP_READ, FILE_MAP_WRITE, MEMORY_MAPPED_VIEW_ADDRESS,
            MapViewOfFile, PAGE_READWRITE, UnmapViewOfFile,
        },
        Pipes::{CreateNamedPipeW, PIPE_REJECT_REMOTE_CLIENTS},
        Threading::{CREATE_NO_WINDOW, CreateEventW},
    },
};

use super::wire::{Packet, Reader, Wire};

pub type Attachment = OwnedHandle;

pub struct Mapping(MEMORY_MAPPED_VIEW_ADDRESS, usize);

impl Mapping {
    pub fn read(handle: &Attachment, len: usize) -> Result<Self> {
        Self::map(handle, len, FILE_MAP_READ)
    }

    fn map(handle: &Attachment, len: usize, access: u32) -> Result<Self> {
        ensure!(
            len > 0 && len <= 512 * 1024 * 1024,
            "Invalid shared memory size"
        );

        let view = unsafe { MapViewOfFile(handle.as_raw_handle(), access, 0, 0, len) };
        if view.Value.is_null() {
            return Err(io::Error::last_os_error().into());
        }

        Ok(Self(view, len))
    }

    pub fn bytes(&self) -> &[u8] {
        // Read only while we own the front buffer. Release happens after copying the pixels.
        unsafe { std::slice::from_raw_parts(self.0.Value.cast(), self.1) }
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        unsafe {
            UnmapViewOfFile(self.0);
        }
    }
}

fn section(bytes: &[u8]) -> Result<Attachment> {
    let file = owned(unsafe {
        CreateFileMappingW(
            INVALID_HANDLE_VALUE,
            null(),
            PAGE_READWRITE,
            0,
            bytes.len() as u32,
            null(),
        )
    })?;
    let view = Mapping::map(&file, bytes.len(), FILE_MAP_WRITE)?;

    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), view.0.Value.cast(), bytes.len()) };

    Ok(file)
}

pub(super) fn owned(handle: HANDLE) -> io::Result<OwnedHandle> {
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }

    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

pub(super) struct Pipe {
    file: Arc<OwnedHandle>,
    event: OwnedHandle,
}

impl Pipe {
    pub(super) fn new(file: Arc<OwnedHandle>) -> io::Result<Self> {
        let event = owned(unsafe { CreateEventW(null(), 1, 0, null()) })?;

        Ok(Self { file, event })
    }

    fn pair() -> io::Result<(Self, OwnedHandle)> {
        let nonce = std::hash::BuildHasher::hash_one(
            &std::collections::hash_map::RandomState::new(),
            std::process::id(),
        );
        let name = format!(r"\\.\pipe\janua-{nonce:016x}");
        let name: Vec<_> = OsStr::new(&name).encode_wide().chain([0]).collect();
        let server = owned(unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED,
                PIPE_REJECT_REMOTE_CLIENTS,
                1,
                131072,
                131072,
                0,
                null(),
            )
        })?;
        let security = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: null_mut(),
            bInheritHandle: 1,
        };
        let child = owned(unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                &security,
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                null_mut(),
            )
        })?;

        Ok((Self::new(Arc::new(server))?, child))
    }

    // Each direction has a dedicated thread and event. Always complete pending I/O before returning.
    pub(super) fn transfer(
        &mut self,
        start: impl FnOnce(HANDLE, *mut OVERLAPPED) -> i32,
    ) -> io::Result<usize> {
        let mut op = OVERLAPPED {
            hEvent: self.event.as_raw_handle(),
            ..Default::default()
        };
        let file = self.file.as_raw_handle();
        if start(file, &mut op) == 0 {
            let err = io::Error::last_os_error();
            if err.raw_os_error() != Some(ERROR_IO_PENDING as i32) {
                return Err(err);
            }
        }

        let mut count = 0;
        if unsafe { GetOverlappedResult(file, &op, &mut count, 1) } == 0 {
            return Err(io::Error::last_os_error());
        }

        Ok(count as usize)
    }

    fn frame(&mut self, payload: &[u8], token: Option<u64>) -> io::Result<()> {
        let mut frame = Vec::with_capacity(20 + payload.len());
        frame.put(payload.len() as u32);
        frame.put(u32::from(token.is_some()));
        frame.put(0u32);
        if let Some(token) = token {
            frame.put(token);
        }
        frame.extend(payload);

        self.write_all(&frame)
    }

    fn header(&mut self) -> Result<(usize, usize, bool)> {
        let mut bytes = [0; 12];
        self.read_exact(&mut bytes)?;
        let mut r = Reader(&bytes);
        let length = r.u32()? as usize;
        let count = r.u32()? as usize;
        let shared = r.u8()? != 0;
        ensure!(
            length <= 64 * 1024 * 1024 && count <= 16001 && shared == (length > 1024 * 1024),
            "Invalid IPC frame"
        );

        Ok((length, count, shared))
    }

    fn exchange(
        &mut self,
        token: u64,
        handle: Option<&Attachment>,
    ) -> Result<(u64, Vec<Attachment>)> {
        let operation = u8::from(handle.is_none()); // Park or redeem
        let mut request = vec![operation];
        request.put(token);
        request.put(1u64); // One UI channel
        request.put(u32::from(handle.is_some()));
        if let Some(handle) = handle {
            request.put(handle.as_raw_handle() as u64);
            request.put(0u32);
        }
        request.extend([0; 6]); // Pipe kind, empty path and file flags
        self.frame(&request, None)?;

        let (len, n, shared) = self.header()?;
        ensure!(n == 0 && !shared, "Invalid broker response");
        let mut bytes = vec![0; len];
        self.read_exact(&mut bytes)?;
        let mut r = Reader(&bytes);
        ensure!(
            r.u8()? == operation && r.u32()? == 0,
            "Hub refused shared memory transfer"
        );
        let token = r.u64()?;
        let mut handles = Vec::new();
        for _ in 0..r.u32()? {
            let raw = r.u64()?;
            ensure!(r.u32()? == 0, "Expected a section handle");
            // The Hub has duplicated the section into this process and transferred ownership.
            handles.push(owned(raw as HANDLE)?);
        }

        Ok((token, handles))
    }
}

impl Read for Pipe {
    fn read(&mut self, dst: &mut [u8]) -> io::Result<usize> {
        self.transfer(|file, op| unsafe {
            ReadFile(file, dst.as_mut_ptr(), dst.len() as u32, null_mut(), op)
        })
    }
}

impl Write for Pipe {
    fn write(&mut self, src: &[u8]) -> io::Result<usize> {
        self.transfer(|file, op| unsafe {
            WriteFile(file, src.as_ptr(), src.len() as u32, null_mut(), op)
        })
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub struct Channel {
    pipe: Pipe,
    broker: Arc<Mutex<Pipe>>,
}

pub fn spawn(command: &mut Command) -> Result<(Child, Channel, Channel)> {
    let (pipe, ipc) = Pipe::pair()?;
    let (broker, other) = Pipe::pair()?;
    let handles = format!(
        "ipc:overlapped:{};ui-handle-broker:overlapped:{}",
        ipc.as_raw_handle() as usize,
        other.as_raw_handle() as usize
    );
    let broker = Arc::new(Mutex::new(broker));
    let writer = Channel {
        pipe: Pipe::new(pipe.file.clone())?,
        broker: broker.clone(),
    };
    let child = command
        .env("INHERITED_HANDLES", handles)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()?;

    Ok((child, Channel { pipe, broker }, writer))
}

impl Channel {
    pub fn disconnect(&self) {
        unsafe {
            windows_sys::Win32::System::Pipes::DisconnectNamedPipe(self.pipe.file.as_raw_handle());
        }
    }

    pub fn send(&mut self, bytes: &[u8], theme: Option<&[u8]>) -> Result<()> {
        let token = if let Some(data) = theme {
            let section = section(data)?;
            Some(self.broker.lock().unwrap().exchange(0, Some(&section))?.0)
        } else {
            None
        };
        self.pipe.frame(bytes, token)?;

        Ok(())
    }

    pub fn recv(&mut self) -> Result<Packet> {
        let (length, count, shared) = self.pipe.header()?;
        let mut handles = Vec::new();
        if count != 0 {
            let mut bytes = [0; 8];
            self.pipe.read_exact(&mut bytes)?;
            handles = self
                .broker
                .lock()
                .unwrap()
                .exchange(u64::from_le_bytes(bytes), None)?
                .1;
            ensure!(handles.len() == count, "Wrong number of IPC attachments");
        }

        let bytes = if shared {
            let file = handles
                .pop()
                .ok_or_else(|| anyhow::anyhow!("Missing shared payload"))?;
            Mapping::read(&file, length)?.bytes().to_vec()
        } else {
            let mut data = vec![0; length];
            self.pipe.read_exact(&mut data)?;
            data
        };

        Ok(Packet { bytes, handles })
    }
}

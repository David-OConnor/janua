use std::{
    io,
    os::windows::io::OwnedHandle,
    ptr::{null, null_mut},
    sync::Arc,
};

use windows_sys::Win32::{
    Foundation::{ERROR_PIPE_CONNECTED, GENERIC_READ, GENERIC_WRITE},
    Storage::FileSystem::{
        CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, OPEN_EXISTING,
        PIPE_ACCESS_DUPLEX,
    },
    System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, PIPE_REJECT_REMOTE_CLIENTS},
};

use super::super::platform::{Pipe, owned};

pub struct Listener {
    name: String,
    handle: Arc<OwnedHandle>,
}

impl Listener {
    pub fn new() -> io::Result<Self> {
        let name = format!(r"\\.\pipe\janua-login-{:032x}", rand::random::<u128>());
        let wide: Vec<_> = name.encode_utf16().chain([0]).collect();
        let handle = owned(unsafe {
            CreateNamedPipeW(
                wide.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED,
                PIPE_REJECT_REMOTE_CLIENTS,
                1,
                65536,
                65536,
                0,
                null(),
            )
        })?;

        Ok(Self {
            name,
            handle: Arc::new(handle),
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn accept(self) -> io::Result<(Pipe, Pipe)> {
        let mut reader = Pipe::new(self.handle.clone())?;
        if let Err(err) = reader.transfer(|file, op| unsafe { ConnectNamedPipe(file, op) })
            && err.raw_os_error() != Some(ERROR_PIPE_CONNECTED as i32)
        {
            return Err(err);
        }

        Ok((reader, Pipe::new(self.handle)?))
    }
}

pub fn connect(name: &str) -> io::Result<(Pipe, Pipe)> {
    let wide: Vec<_> = name.encode_utf16().chain([0]).collect();
    let handle = Arc::new(owned(unsafe {
        CreateFileW(
            wide.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            0,
            null(),
            OPEN_EXISTING,
            FILE_FLAG_OVERLAPPED,
            null_mut(),
        )
    })?);

    Ok((Pipe::new(handle.clone())?, Pipe::new(handle)?))
}

use std::{
    io,
    os::unix::net::{UnixListener, UnixStream},
    path::PathBuf,
};

pub struct Listener {
    _dir: tempfile::TempDir,
    name: PathBuf,
    socket: UnixListener,
}

impl Listener {
    pub fn new() -> io::Result<Self> {
        let dir = tempfile::Builder::new()
            .permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700))
            .tempdir()?;
        let name = dir.path().join("passwords");
        let socket = UnixListener::bind(&name)?;

        Ok(Self {
            _dir: dir,
            name,
            socket,
        })
    }

    pub fn name(&self) -> &std::path::Path {
        &self.name
    }

    pub fn accept(self) -> io::Result<(UnixStream, UnixStream)> {
        let (stream, _) = self.socket.accept()?;

        Ok((stream.try_clone()?, stream))
    }
}

pub fn connect(name: &str) -> io::Result<(UnixStream, UnixStream)> {
    let stream = UnixStream::connect(name)?;

    Ok((stream.try_clone()?, stream))
}

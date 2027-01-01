use std::{
    ffi::CString,
    fs::File,
    io,
    os::fd::{AsRawFd, FromRawFd},
    ptr, slice,
};

use anyhow::{Context, Result, ensure};
use eframe::egui::ColorImage;
use objc2_core_foundation::CFRetained;
use objc2_io_surface::{IOSurfaceLockOptions, IOSurfaceRef};

use super::{super::surface, Attachment};

unsafe extern "C" {
    fn fileport_makeport(fd: i32, port: *mut u32) -> i32;
    fn fileport_makefd(port: u32) -> i32;
}

pub(in crate::engine) fn theme(bytes: &[u8]) -> Result<Attachment> {
    // Ladybird requires POSIX shared memory, and rejects regular files.
    let name = CString::new(format!("/janua-{:016x}", rand::random::<u64>()))?;
    let flags = libc::O_RDWR | libc::O_CREAT | libc::O_EXCL;
    let fd = unsafe { libc::shm_open(name.as_ptr(), flags, 0o600) };
    if fd < 0 {
        return Err(io::Error::last_os_error().into());
    }

    let file = unsafe { File::from_raw_fd(fd) };
    if unsafe { libc::shm_unlink(name.as_ptr()) } != 0 {
        return Err(io::Error::last_os_error().into());
    }

    file.set_len(bytes.len() as u64)?;

    // The mapping is private to Janua until we pass the fileport to the Hub.
    let mut mapping = unsafe {
        memmap2::MmapOptions::new()
            .len(bytes.len())
            .map_mut(&file)?
    };
    mapping.copy_from_slice(bytes);

    file_port(file)
}

pub(in crate::engine) fn file_port(file: File) -> Result<Attachment> {
    let mut port = 0;
    if unsafe { fileport_makeport(file.as_raw_fd(), &mut port) } != 0 {
        return Err(io::Error::last_os_error().into());
    }

    Ok(Attachment(port))
}

// Favicons, extension icons and accessibility data arrive as fileports.
pub struct Mapping(memmap2::Mmap);

impl Mapping {
    pub fn read(handle: &Attachment, len: usize) -> Result<Self> {
        let fd = unsafe { fileport_makefd(handle.0) };
        if fd < 0 {
            return Err(io::Error::last_os_error().into());
        }

        let file = unsafe { File::from_raw_fd(fd) };
        let metadata = file.metadata()?;
        ensure!(
            !metadata.is_file()
                && (1..=512 * 1024 * 1024).contains(&len)
                && metadata.len() >= len as u64,
            "Invalid Ladybird shared memory"
        );

        // The Hub keeps the shared object intact for the lifetime of the message.
        Ok(Self(unsafe {
            memmap2::MmapOptions::new().len(len).map(&file)?
        }))
    }

    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
}

pub struct BackingStore {
    surface: CFRetained<IOSurfaceRef>,
    pub size: [usize; 2],
}

impl BackingStore {
    pub fn new(handle: &Attachment) -> Result<Self> {
        let surface =
            IOSurfaceRef::lookup_from_mach_port(handle.0).context("Invalid Ladybird IOSurface")?;
        let size = [surface.width(), surface.height()];
        let stride = surface.bytes_per_row();
        ensure!(
            surface.pixel_format() == u32::from_be_bytes(*b"BGRA")
                && surface.bytes_per_element() == 4
                && size.iter().all(|s| (1..=32768).contains(s))
                && stride >= size[0] * 4
                && stride <= surface.alloc_size() / size[1]
                && surface.alloc_size() <= 512 * 1024 * 1024,
            "Unsupported Ladybird IOSurface"
        );

        Ok(Self { surface, size })
    }

    pub fn copy(&self, rect: [usize; 4]) -> Option<ColorImage> {
        let surface = &self.surface;
        let flags = IOSurfaceLockOptions::ReadOnly;
        if unsafe { surface.lock(flags, ptr::null_mut()) } != 0 {
            return None;
        }

        // Only the front buffer is read, while locked. Rows can have padding.
        let bytes = unsafe {
            slice::from_raw_parts(surface.base_address().as_ptr().cast(), surface.alloc_size())
        };
        let image = surface::copy_pixels(bytes, surface.bytes_per_row(), true, rect);
        unsafe { surface.unlock(flags, ptr::null_mut()) };

        Some(image)
    }
}

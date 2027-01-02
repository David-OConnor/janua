use std::{collections::BTreeSet, fs::File, path::PathBuf};

use anyhow::{Context, Result, bail, ensure};

use super::{
    Engine, Outgoing,
    messages::client,
    platform::Attachment,
    wire::{CLIENT, MAX_INLINE, Packet, Reader, Wire, header, put_utf16},
};

// One SCM_RIGHTS message on Linux. Other transports use Ladybird's attachment limit.
pub(super) const MAX_FILES: usize = if cfg!(target_os = "linux") {
    253
} else {
    16_000
};

pub struct FilePicker {
    pub view: u64,
    pub multiple: bool,
    pub extensions: Vec<String>,
}

impl FilePicker {
    pub(super) fn read(mut r: Reader) -> Result<Self> {
        let view = r.u64()?;
        let mut extensions = BTreeSet::new();
        for _ in 0..r.u32()? {
            let mime = match r.u8()? {
                0 => match r.u32()? {
                    0 => "audio/*".into(),
                    1 => "image/*".into(),
                    2 => "video/*".into(),
                    _ => bail!("Unknown media filter"),
                },
                1 => r.utf16()?,
                2 => {
                    let ext = r.utf16()?;
                    if !ext.is_empty()
                        && ext
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                    {
                        extensions.insert(ext.to_ascii_lowercase());
                    }

                    continue;
                }
                _ => bail!("Unknown file filter"),
            };

            if let Some(exts) = mime_guess2::get_mime_extensions_str(&mime) {
                extensions.extend(exts.iter().map(|s| s.to_string()));
            }
        }

        Ok(Self {
            view,
            multiple: r.u32()? == 1,
            extensions: extensions.into_iter().collect(),
        })
    }
}

impl Engine {
    pub fn answer_file_picker(&self, request: u64, files: Vec<PathBuf>) {
        let _ = self.tx.send(Outgoing::PickedFiles { request, files });
    }
}

pub(super) fn picker_reply(request: u64, files: &[PathBuf]) -> Vec<u8> {
    let mut data = header(CLIENT, client::REQUEST_FILE_PICKER + 1, request);
    put_files(&mut data, files);

    data
}

pub(super) fn put_files(data: &mut Vec<u8>, paths: &[PathBuf]) {
    data.put(paths.len() as u32);
    for path in paths {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        put_utf16(data, &name);
        data.put(0u8); // Attached IPC::File
        data.put(false); // No last-modified override
    }
}

pub(super) fn check_count(count: usize) -> Result<()> {
    ensure!(
        count <= MAX_FILES,
        "Choose at most {MAX_FILES} files at once."
    );

    Ok(())
}

pub(super) fn open_selection(request: u64, paths: &[PathBuf]) -> Result<Packet> {
    check_count(paths.len())?;

    let bytes = picker_reply(request, paths);
    ensure!(bytes.len() <= MAX_INLINE, "Choose fewer files at once.");

    Ok(Packet {
        bytes,
        handles: open_files(paths)?,
    })
}

pub(super) fn open_files(paths: &[PathBuf]) -> Result<Vec<Attachment>> {
    let mut handles = Vec::with_capacity(paths.len());
    for path in paths {
        ensure!(
            path.is_file(),
            "Can't attach {}. Choose a regular file.",
            path.display()
        );

        let file = File::open(path).with_context(|| format!("Can't open {}", path.display()))?;

        #[cfg(windows)]
        handles.push(file.into());
        #[cfg(target_os = "linux")]
        handles.push(file);
        #[cfg(target_os = "macos")]
        handles.push(super::platform::file_port(file)?);
    }

    Ok(handles)
}

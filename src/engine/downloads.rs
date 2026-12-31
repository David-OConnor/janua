use std::path::{Path, PathBuf};

use anyhow::{Result, bail};

use super::{
    Engine, Event,
    messages::{client, server},
    wire::{CLIENT, Reader, SERVER, Wire, header},
};

pub enum DownloadStatus {
    InProgress,
    Paused,
    Completed,
    Canceled,
    Failed(Option<String>),
}

pub struct Download {
    pub id: u64,
    pub path: PathBuf,
    pub status: DownloadStatus,
    pub received: u64,
    pub total: Option<u64>,
}

impl Download {
    fn read(mut r: Reader) -> Result<Self> {
        let id = r.u64()?;
        r.u8()?; // Private browsing
        r.skip_url()?;
        let path = PathBuf::from(r.text()?);
        let status = r.u8()?;
        let received = r.u64()?;
        let total = if r.u8()? != 0 { Some(r.u64()?) } else { None };
        let status = match status {
            0 => DownloadStatus::InProgress,
            1 => DownloadStatus::Paused,
            2 => DownloadStatus::Completed,
            3 => DownloadStatus::Canceled,
            4 => DownloadStatus::Failed(if r.u8()? != 0 { Some(r.text()?) } else { None }),
            _ => bail!("Unknown download status"),
        };

        Ok(Self {
            id,
            path,
            status,
            received,
            total,
        })
    }

    pub fn is_active(&self) -> bool {
        matches!(
            self.status,
            DownloadStatus::InProgress | DownloadStatus::Paused
        )
    }
}

impl Engine {
    pub fn answer_download_path(&self, request: u64, path: Option<&Path>) {
        let mut reply = header(CLIENT, client::APP_ASK_USER_FOR_DOWNLOAD_PATH + 1, request);
        reply.put(path.is_some());
        if let Some(path) = path {
            reply.put(path.to_string_lossy().as_ref());
        }

        self.send(reply);
    }

    pub fn downloads(&self) -> &[Download] {
        &self.downloads
    }

    pub fn clear_finished_downloads(&self) {
        let mut data = header(SERVER, server::PRUNE_INACTIVE_DOWNLOADS, 0);
        data.put(self.private);
        self.send(data);
    }

    pub(super) fn download_event(&mut self, id: u32, mut r: Reader) -> Result<Option<Event>> {
        if id == client::DOWNLOAD_REMOVED {
            let removed = r.u64()?;
            self.downloads.retain(|d| d.id != removed);

            return Ok(None);
        }

        let item = Download::read(r)?;
        if let Some(previous) = self.downloads.iter_mut().rfind(|d| d.id == item.id) {
            *previous = item;
        } else {
            self.downloads.push(item);
        }

        Ok((id == client::DOWNLOAD_ADDED).then_some(Event::DownloadStarted))
    }
}

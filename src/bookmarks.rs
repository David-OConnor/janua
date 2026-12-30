use std::{fs, io::ErrorKind, path::PathBuf};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
pub struct Bookmark {
    pub title: String,
    pub url: String,
}

pub struct Bookmarks {
    path: PathBuf,
    pub items: Vec<Bookmark>,
    writable: bool,
}

impl Bookmarks {
    pub fn open(path: PathBuf) -> (Self, Option<String>) {
        let result = match fs::read(&path) {
            Ok(data) => serde_json::from_slice(&data).context("Invalid bookmarks.json"),
            Err(err) if err.kind() == ErrorKind::NotFound => Ok(Vec::new()),
            Err(err) => Err(err.into()),
        };
        let mut store = Self {
            path,
            items: Vec::new(),
            writable: result.is_ok(),
        };

        let error = match result {
            Ok(items) => {
                store.items = items;
                None
            }
            Err(err) => Some(format!(
                "Could not read bookmarks. File left intact. {err:#}"
            )),
        };

        (store, error)
    }

    pub fn find(&self, url: &str) -> Option<usize> {
        self.items.iter().position(|b| b.url == url)
    }

    pub fn change(&mut self, index: Option<usize>, entry: Option<Bookmark>) -> Result<()> {
        ensure!(
            self.writable,
            "Repair bookmarks.json and restart Janua before editing bookmarks"
        );
        let mut items = self.items.clone();
        match (index, entry) {
            (Some(i), None) => {
                items.remove(i);
            }
            (Some(i), Some(value)) => items[i] = value,
            (None, Some(value)) => items.push(value),
            (None, None) => return Ok(()),
        }

        let temp = self
            .path
            .with_extension(format!("{}.tmp", std::process::id()));
        fs::write(&temp, serde_json::to_vec_pretty(&items)?)?;
        fs::rename(temp, &self.path)?;
        self.items = items;

        Ok(())
    }
}

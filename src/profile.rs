use std::{
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use tempfile::NamedTempFile;

use crate::navigation::SearchSettings;

#[derive(Clone, Copy, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MemorySettings {
    pub discard_hidden_tabs_after_minutes: u32,
    pub keep_spare_web_content_process: bool,
}

#[derive(Clone, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct BrowsingSettings {
    pub languages: Vec<String>,
    pub autoscroll: bool,
    pub focus_bookmark_tabs: bool,
    pub focus_link_tabs: bool,
}

impl Default for BrowsingSettings {
    fn default() -> Self {
        Self {
            languages: vec!["en-US".into()],
            autoscroll: cfg!(windows),
            focus_bookmark_tabs: true,
            focus_link_tabs: false,
        }
    }
}

#[derive(Clone, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Session {
    // Pinned tabs are saved separately. The active index includes them.
    pub tabs: Vec<String>,
    pub active: usize,
}

#[derive(Clone, Deserialize, PartialEq, Serialize)]
pub struct DeveloperExtension {
    pub folder: PathBuf,
    pub name: String,
    pub id: Option<String>,
}

#[derive(Clone, Copy, Default, Deserialize, PartialEq, Serialize)]
pub enum BookmarksBar {
    #[default]
    Always,
    NewTab,
    Never,
}

fn read_bookmarks_bar<'de, D: serde::Deserializer<'de>>(d: D) -> Result<BookmarksBar, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Setting {
        Mode(BookmarksBar),
        Hidden(bool),
    }

    Ok(match Setting::deserialize(d)? {
        Setting::Mode(mode) => mode,
        Setting::Hidden(true) => BookmarksBar::Never,
        Setting::Hidden(false) => BookmarksBar::Always,
    })
}

#[derive(Clone, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Preferences {
    #[serde(alias = "hide_bookmarks_bar", deserialize_with = "read_bookmarks_bar")]
    pub bookmarks_bar: BookmarksBar,
    pub pinned_tabs: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<Session>,
    pub new_tab_url: String,
    pub browsing: BrowsingSettings,
    pub search: SearchSettings,
    pub memory: MemorySettings,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub developer_extensions: Vec<DeveloperExtension>,
}

pub struct Store<T> {
    path: PathBuf,
    writable: bool,
    pub data: T,
}

impl<T: Default + DeserializeOwned + Serialize> Store<T> {
    pub fn open(path: PathBuf) -> (Self, Option<String>) {
        let result = match fs::read(&path) {
            Ok(data) => serde_json::from_slice(&data).context("Invalid JSON"),
            Err(err) if err.kind() == ErrorKind::NotFound => Ok(T::default()),
            Err(err) => Err(err.into()),
        };
        let error = result.as_ref().err().map(|err| {
            format!(
                "Could not read {}. File left intact. {err:#}",
                path.display()
            )
        });
        let store = Self {
            path,
            writable: result.is_ok(),
            data: result.unwrap_or_default(),
        };

        (store, error)
    }

    pub fn save(&mut self, data: T) -> Result<()> {
        ensure!(
            self.writable,
            "Repair {} and restart Janua before editing",
            self.path.display()
        );

        write_atomic(&self.path, &serde_json::to_vec_pretty(&data)?)?;
        self.data = data;

        Ok(())
    }
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut temp = NamedTempFile::new_in(path.parent().context("Invalid file path")?)?;
    temp.write_all(bytes)?;
    temp.persist(path)?;

    Ok(())
}

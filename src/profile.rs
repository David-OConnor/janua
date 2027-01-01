use std::{
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use eframe::egui::ThemePreference;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use tempfile::NamedTempFile;

use crate::navigation::SearchSettings;

pub fn private_dir() -> std::io::Result<tempfile::TempDir> {
    let mut builder = tempfile::Builder::new();
    builder.prefix(".jn-");
    #[cfg(unix)]
    builder.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700));

    builder.tempdir()
}

#[derive(Clone, Copy, Default, Deserialize, PartialEq, Serialize)]
pub enum TabLayout {
    #[default]
    Top,
    Side,
    Sidebar,
}

#[derive(Clone, Copy, Default, Deserialize, PartialEq, Serialize)]
pub enum TabWidth {
    #[default]
    Small,
    Medium,
    Large,
}

#[derive(Clone, Copy, Default, Deserialize, PartialEq, Serialize)]
pub enum SidebarPosition {
    #[default]
    Left,
    Right,
}

#[derive(Clone, Copy, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Appearance {
    pub interface: ThemePreference,
    pub websites: ThemePreference,
    pub layout: TabLayout,
    pub minimum_tab_width: TabWidth,
    pub expand_on_hover: bool,
    pub sidebar_position: SidebarPosition,
}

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
    pub autocomplete_history: bool,
    pub history_recency_days: u32,
}

impl Default for BrowsingSettings {
    fn default() -> Self {
        Self {
            languages: vec!["en-US".into()],
            autoscroll: cfg!(windows),
            focus_bookmark_tabs: true,
            focus_link_tabs: false,
            autocomplete_history: false,
            history_recency_days: 30,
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

#[derive(Clone, Copy, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct SyncSchedule {
    pub on_startup: bool,
    pub interval_minutes: u32,
    pub bookmark_delay_seconds: u32,
}

impl Default for SyncSchedule {
    fn default() -> Self {
        Self {
            on_startup: true,
            interval_minutes: 15,
            bookmark_delay_seconds: 60,
        }
    }
}

#[derive(Clone, Copy, Default, Deserialize, PartialEq, Serialize)]
pub enum AutoLock {
    #[default]
    Session,
    Idle,
    Never,
}

#[derive(Clone, Copy, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct PasswordSettings {
    pub auto_lock: AutoLock,
    pub idle_minutes: u32,
}

impl Default for PasswordSettings {
    fn default() -> Self {
        Self {
            auto_lock: AutoLock::Session,
            idle_minutes: 5,
        }
    }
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
    pub appearance: Appearance,
    pub sidebar_collapsed: bool,
    #[serde(alias = "hide_bookmarks_bar", deserialize_with = "read_bookmarks_bar")]
    pub bookmarks_bar: BookmarksBar,
    pub pinned_tabs: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<Session>,
    pub new_tab_url: String,
    pub browsing: BrowsingSettings,
    pub search: SearchSettings,
    pub memory: MemorySettings,
    pub passwords: PasswordSettings,
    pub sync_schedule: SyncSchedule,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub developer_extensions: Vec<DeveloperExtension>,
}

impl Preferences {
    pub fn for_private_window(self) -> Self {
        Self {
            appearance: self.appearance,
            sidebar_collapsed: self.sidebar_collapsed,
            bookmarks_bar: self.bookmarks_bar,
            search: self.search,
            ..Self::default()
        }
    }
}

pub struct Store<T> {
    path: Option<PathBuf>,
    pub writable: bool,
    pub generation: u64,
    pub data: T,
}

impl<T: Default + DeserializeOwned + Serialize> Store<T> {
    pub fn open(path: PathBuf, private: bool) -> (Self, Option<String>) {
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
            path: (!private).then_some(path),
            writable: private || result.is_ok(),
            generation: 0,
            data: result.unwrap_or_default(),
        };

        (store, error)
    }

    pub fn save(&mut self, data: T) -> Result<()> {
        if let Some(path) = &self.path {
            ensure!(
                self.writable,
                "Repair {} and restart Janua before editing",
                path.display()
            );

            write_atomic(path, &serde_json::to_vec_pretty(&data)?)?;
        }

        self.data = data;
        self.generation += 1;

        Ok(())
    }
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut temp = NamedTempFile::new_in(path.parent().context("Invalid file path")?)?;
    temp.write_all(bytes)?;
    temp.persist(path)?;

    Ok(())
}

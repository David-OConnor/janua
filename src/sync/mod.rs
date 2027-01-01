//! This module synchronizes bookmarks, settings, and extensions among Janua instances
//! on multiple computers. It uses a central server with a login system. It uses typical
//! simple state synchronization mechanisms.
//!
//! todo: Login/password synchronization, but that will require more care due to security.

pub mod api;
mod bookmarks;
pub mod extensions;
mod settings;

use std::{collections::BTreeSet, path::Path};

use anyhow::{Result, ensure};
use extensions::Installed;
use serde::{Deserialize, Serialize};
use settings::Settings;

use crate::{
    bookmarks::Bookmarks,
    profile::{Preferences, Store},
};

#[derive(Clone, Copy, Deserialize, PartialEq, Serialize)]
pub struct Choices {
    pub bookmarks: bool,
    pub settings: bool,
    pub extensions: bool,
}

impl Default for Choices {
    fn default() -> Self {
        Self {
            bookmarks: true,
            settings: true,
            extensions: true,
        }
    }
}

impl Choices {
    pub fn any(self) -> bool {
        self.bookmarks || self.settings || self.extensions
    }
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Account {
    pub login: api::Login,
    pub choices: Choices,
    last: Batch,
    pub seen: Installed,
    #[serde(default)]
    pub offered: BTreeSet<String>,
}

#[derive(Clone, Deserialize, Serialize)]
struct Version<T> {
    revision: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<T>,
}

#[derive(Clone, Default, Deserialize, Serialize)]
pub struct Batch {
    #[serde(skip_serializing_if = "Option::is_none")]
    bookmarks: Option<Version<Vec<bookmarks::Row>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    settings: Option<Version<Settings>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    extensions: Option<Version<Installed>>,
}

pub struct Request {
    pub batch: Batch,
    pub bookmark_generation: Option<u64>,
    inventory: Installed,
}

impl Request {
    pub fn unchanged(&self, account: &Account, reply: &Batch) -> bool {
        fn same<T>(sent: &Option<Version<T>>, reply: &Option<Version<T>>) -> bool {
            match (sent, reply) {
                (None, None) => true,
                (Some(s), Some(r)) => {
                    s.data.is_none() && r.data.is_none() && s.revision == r.revision
                }
                _ => false,
            }
        }

        same(&self.batch.bookmarks, &reply.bookmarks)
            && same(&self.batch.settings, &reply.settings)
            && same(&self.batch.extensions, &reply.extensions)
            && (!account.choices.extensions || self.inventory == account.seen)
    }
}

pub struct Update {
    pub account: Account,
    pub bookmarks: Option<Bookmarks>,
    pub preferences: Option<(Preferences, bool)>,
    pub retry: bool,
}

fn change<T: PartialEq>(last: &Option<Version<T>>, data: T) -> Version<T> {
    let revision = last.as_ref().map_or(0, |v| v.revision);
    let changed = last.as_ref().and_then(|v| v.data.as_ref()) != Some(&data);

    Version {
        revision,
        data: changed.then_some(data),
    }
}

/// A reply with data means the revision was stale and the server ignored this upload.
fn accept<T>(
    last: &mut Option<Version<T>>,
    sent: Option<Version<T>>,
    reply: Option<Version<T>>,
) -> Result<Option<&T>> {
    let Some(sent) = sent else {
        ensure!(reply.is_none(), "Unexpected sync collection.");

        return Ok(None);
    };

    let Some(mut reply) = reply else {
        anyhow::bail!("Missing sync collection.")
    };

    if reply.data.is_some() {
        ensure!(
            reply.revision > 0 && reply.revision != sent.revision,
            "Invalid sync revision."
        );
        *last = Some(reply);

        return Ok(last.as_ref().and_then(|v| v.data.as_ref()));
    }

    ensure!(
        sent.revision.checked_add(u64::from(sent.data.is_some())) == Some(reply.revision),
        "Sync revision changed unexpectedly."
    );
    if sent.data.is_some() {
        reply.data = sent.data;
        *last = Some(reply);
    }

    Ok(None)
}

impl Account {
    pub fn new(login: api::Login, choices: Choices) -> Self {
        Self {
            login,
            choices,
            last: Batch::default(),
            seen: Installed::new(),
            offered: BTreeSet::new(),
        }
    }

    pub fn target(&self) -> Option<&Installed> {
        self.last.extensions.as_ref()?.data.as_ref()
    }

    pub fn bookmark_snapshot(&self) -> Option<(u64, usize)> {
        let version = self.last.bookmarks.as_ref()?;

        Some((version.revision, version.data.as_ref()?.len()))
    }

    pub fn request(
        &self,
        profile: &Path,
        library: &mut Store<Bookmarks>,
        prefs: &Store<Preferences>,
        synced: Option<u64>,
    ) -> Result<Request> {
        let mut batch = Batch::default();
        if self.choices.bookmarks {
            batch.bookmarks = Some(match &self.last.bookmarks {
                Some(last) if synced == Some(library.generation) => Version {
                    revision: last.revision,
                    data: None,
                },
                last => change(last, bookmarks::capture(library)?),
            });
        }
        if self.choices.settings {
            ensure!(
                prefs.writable,
                "Repair preferences.json before syncing settings."
            );
            batch.settings = Some(change(&self.last.settings, Settings::capture(&prefs.data)?));
        }

        let mut inventory = Installed::new();
        if self.choices.extensions {
            inventory = extensions::installed(profile)?;
            let desired = match self.target() {
                // Treat a missing registry as a fresh profile.
                Some(remote) if !profile.join(extensions::REGISTRY).try_exists()? => remote.clone(),
                Some(remote) => extensions::desired(remote, &self.seen, &inventory),
                None => inventory.clone(),
            };
            batch.extensions = Some(change(&self.last.extensions, desired));
        }

        let bookmark_generation = self.choices.bookmarks.then_some(library.generation);

        Ok(Request {
            batch,
            inventory,
            bookmark_generation,
        })
    }

    pub fn receive(
        &self,
        request: Request,
        reply: Batch,
        library: &mut Store<Bookmarks>,
        prefs: &Preferences,
    ) -> Result<Update> {
        let mut account = self.clone();
        let last = &mut account.last;
        let sent = request.batch;
        let mut bookmarks = None;
        let mut preferences = None;
        let mut retry = false;

        if let Some(remote) = accept(&mut last.bookmarks, sent.bookmarks, reply.bookmarks)? {
            bookmarks::validate(remote)?;
            let base = self.last.bookmarks.as_ref().and_then(|v| v.data.as_deref());
            let local = bookmarks::capture(library)?;
            if local != *remote {
                let mut merged = bookmarks::merge(base, local, remote);
                merged.restore_metadata(&library.data);
                bookmarks = Some(merged);
                retry = true;
            }
        }

        let original = self
            .last
            .settings
            .as_ref()
            .or(sent.settings.as_ref())
            .and_then(|v| v.data.clone());
        if let Some(remote) = accept(&mut last.settings, sent.settings, reply.settings)? {
            remote.validate()?;
            let mut merged = prefs.clone();
            let restore = remote.apply(original.as_ref(), &mut merged);
            preferences = Some((merged, restore));
            retry = true;
        }

        if let Some(remote) = accept(&mut last.extensions, sent.extensions, reply.extensions)? {
            ensure!(
                remote.keys().all(|id| extensions::allowed(id)),
                "Invalid extension ID."
            );
            retry = true;
        } else if self.choices.extensions {
            account.seen = request.inventory;
        }
        if let Some(target) = last.extensions.as_ref().and_then(|v| v.data.as_ref()) {
            account
                .offered
                .retain(|id| target.get(id) == Some(&true) && !account.seen.contains_key(id));
        }

        Ok(Update {
            account,
            bookmarks,
            preferences,
            retry,
        })
    }
}

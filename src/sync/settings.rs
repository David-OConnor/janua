use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

use crate::{
    navigation::{SearchSettings, saved_url},
    profile::{Appearance, BookmarksBar, BrowsingSettings, MemorySettings, Preferences},
};

// Explicit allowlist. In particular, only the restore switch travels with the account.
#[derive(Clone, Deserialize, PartialEq, Serialize)]
pub struct Settings {
    #[serde(default)]
    appearance: Appearance,
    bookmarks_bar: BookmarksBar,
    restore_tabs: bool,
    new_tab_url: String,
    browsing: BrowsingSettings,
    search: SearchSettings,
    memory: MemorySettings,
}

impl Settings {
    pub fn capture(prefs: &Preferences) -> Result<Self> {
        let settings = Self {
            appearance: prefs.appearance,
            bookmarks_bar: prefs.bookmarks_bar,
            restore_tabs: prefs.session.is_some(),
            new_tab_url: prefs.new_tab_url.clone(),
            browsing: prefs.browsing.clone(),
            search: prefs.search.clone(),
            memory: prefs.memory,
        };
        settings.validate()?;

        Ok(settings)
    }

    pub fn validate(&self) -> Result<()> {
        if !self.new_tab_url.is_empty() {
            saved_url(&self.new_tab_url)?;
        }

        let mut search = SearchSettings::default();
        for engine in &self.search.custom {
            search.add(engine)?;
        }
        ensure!(
            self.search
                .engine
                .as_ref()
                .is_none_or(|name| search.engines().any(|(n, _)| n == name)),
            "Unknown search engine."
        );
        let languages = &self.browsing.languages;
        ensure!(
            !languages.is_empty()
                && languages.iter().all(|tag| !tag.is_empty()
                    && tag.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')),
            "Invalid website languages."
        );

        Ok(())
    }

    pub fn apply(&self, base: Option<&Self>, prefs: &mut Preferences) -> bool {
        // Independent switches can change on different machines while offline.
        macro_rules! update {
            ($($field:ident).+) => {
                if base.is_none_or(|old| prefs.$($field).+ == old.$($field).+) {
                    prefs.$($field).+.clone_from(&self.$($field).+);
                }
            };
        }

        update!(appearance.interface);
        update!(appearance.websites);
        update!(appearance.layout);
        update!(appearance.minimum_tab_width);
        update!(appearance.expand_on_hover);
        update!(appearance.sidebar_position);
        update!(bookmarks_bar);
        update!(new_tab_url);
        update!(search);
        update!(memory.discard_hidden_tabs_after_minutes);
        update!(memory.keep_spare_web_content_process);
        update!(browsing.languages);
        update!(browsing.autoscroll);
        update!(browsing.focus_bookmark_tabs);
        update!(browsing.focus_link_tabs);
        update!(browsing.autocomplete_history);
        update!(browsing.history_recency_days);

        let restore = prefs.session.is_some();
        if base.is_some_and(|old| restore != old.restore_tabs) {
            return restore;
        }

        self.restore_tabs
    }
}

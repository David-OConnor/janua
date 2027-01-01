use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

use crate::{
    navigation::{SearchEngine, SearchSettings, saved_url},
    profile::{BookmarksBar, BrowsingSettings, Preferences},
};

// The v1 server checks exact keys, including nested objects. Keep the wire
// types separate from preferences.json so new local fields stay local.
#[derive(Clone, Deserialize, PartialEq, Serialize)]
pub struct Settings {
    #[serde(with = "BarMode")]
    bookmarks_bar: BookmarksBar,
    restore_tabs: bool,
    new_tab_url: String,
    browsing: Browsing,
    search: Search,
    memory: Memory,
}

#[derive(Deserialize, Serialize)]
#[serde(remote = "BookmarksBar")]
enum BarMode {
    Always,
    NewTab,
    Never,
}

#[derive(Clone, Deserialize, PartialEq, Serialize)]
#[serde(default)]
struct Browsing {
    languages: Vec<String>,
    autoscroll: bool,
    focus_bookmark_tabs: bool,
    focus_link_tabs: bool,
    autocomplete_history: bool,
    history_recency_days: u32,
}

impl From<&BrowsingSettings> for Browsing {
    fn from(prefs: &BrowsingSettings) -> Self {
        Self {
            languages: prefs.languages.clone(),
            autoscroll: prefs.autoscroll,
            focus_bookmark_tabs: prefs.focus_bookmark_tabs,
            focus_link_tabs: prefs.focus_link_tabs,
            autocomplete_history: prefs.autocomplete_history,
            history_recency_days: prefs.history_recency_days,
        }
    }
}

impl Default for Browsing {
    fn default() -> Self {
        Self::from(&BrowsingSettings::default())
    }
}

#[derive(Clone, Deserialize, PartialEq, Serialize)]
#[serde(default)]
struct Search {
    engine: Option<String>,
    custom: Vec<Engine>,
}

#[derive(Clone, Deserialize, PartialEq, Serialize)]
struct Engine {
    name: String,
    url: String,
}

impl From<&SearchSettings> for Search {
    fn from(prefs: &SearchSettings) -> Self {
        Self {
            engine: prefs.engine.clone(),
            custom: prefs
                .custom
                .iter()
                .map(|engine| Engine {
                    name: engine.name.clone(),
                    url: engine.url.clone(),
                })
                .collect(),
        }
    }
}

impl Default for Search {
    fn default() -> Self {
        Self::from(&SearchSettings::default())
    }
}

impl From<&Engine> for SearchEngine {
    fn from(engine: &Engine) -> Self {
        Self {
            name: engine.name.clone(),
            url: engine.url.clone(),
        }
    }
}

#[derive(Clone, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
struct Memory {
    discard_hidden_tabs_after_minutes: u32,
    keep_spare_web_content_process: bool,
}

impl Settings {
    pub fn capture(prefs: &Preferences) -> Result<Self> {
        let settings = Self {
            bookmarks_bar: prefs.bookmarks_bar,
            restore_tabs: prefs.session.is_some(),
            new_tab_url: prefs.new_tab_url.clone(),
            browsing: Browsing::from(&prefs.browsing),
            search: Search::from(&prefs.search),
            memory: Memory {
                discard_hidden_tabs_after_minutes: prefs.memory.discard_hidden_tabs_after_minutes,
                keep_spare_web_content_process: prefs.memory.keep_spare_web_content_process,
            },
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
            search.add(&SearchEngine::from(engine))?;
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

        update!(bookmarks_bar);
        update!(new_tab_url);
        update!(memory.discard_hidden_tabs_after_minutes);
        update!(memory.keep_spare_web_content_process);
        update!(browsing.languages);
        update!(browsing.autoscroll);
        update!(browsing.focus_bookmark_tabs);
        update!(browsing.focus_link_tabs);
        update!(browsing.autocomplete_history);
        update!(browsing.history_recency_days);

        // The selected engine and its definition must change together.
        if base.is_none_or(|old| Search::from(&prefs.search) == old.search) {
            prefs.search.engine.clone_from(&self.search.engine);
            prefs.search.custom = self.search.custom.iter().map(SearchEngine::from).collect();
        }

        let restore = prefs.session.is_some();
        if base.is_some_and(|old| restore != old.restore_tabs) {
            return restore;
        }

        self.restore_tabs
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::profile::TabLayout;

    #[test]
    fn v1_settings_round_trip_preserves_local_fields() -> Result<()> {
        let v1 = json!({
            "bookmarks_bar": "NewTab", "restore_tabs": true, "new_tab_url": "about:blank",
            "browsing": {
                "languages": ["fr", "en-US"], "autoscroll": true, "focus_bookmark_tabs": false,
                "focus_link_tabs": true, "autocomplete_history": true, "history_recency_days": 7
            },
            "search": {
                "engine": "Example",
                "custom": [{"name": "Example", "url": "https://example.org/?q=%s"}]
            },
            "memory": {"discardHiddenTabsAfterMinutes": 5, "keepSpareWebContentProcess": true}
        });
        let mut old_snapshot = v1.clone();
        old_snapshot["appearance"] = json!({"layout": "Top"});
        let remote: Settings = serde_json::from_value(old_snapshot)?;
        remote.validate()?;

        let mut prefs = Preferences::default();
        prefs.appearance.layout = TabLayout::Sidebar;
        prefs.pinned_tabs.push("https://local.example/".into());
        let base = Settings::capture(&prefs)?;
        assert!(remote.apply(Some(&base), &mut prefs));
        assert!(prefs.appearance.layout == TabLayout::Sidebar);
        prefs.session = Some(Default::default());
        assert_eq!(serde_json::to_value(Settings::capture(&prefs)?)?, v1);

        Ok(())
    }
}

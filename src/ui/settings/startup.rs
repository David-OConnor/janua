use eframe::egui::{self, ComboBox, DragValue, Key, RichText, TextEdit, Ui, vec2};

use super::{Browser, Icon, Page, SettingsText, heading, icons, section, setting, switch};
use crate::{
    navigation::{destination, saved_url},
    profile::BrowsingSettings,
};

const RESTORE: &str = "Restore previous tabs";
const NEW_TAB: &str = "New tab page URL";
const LANGUAGES: &str = "Website languages";
const AUTOSCROLL: &str = "Use autoscrolling";
const BOOKMARK_TABS: &str = "Switch to new tabs opened from bookmarks";
const LINK_TABS: &str = "Switch to new tabs opened from links";
const AUTOCOMPLETE: &str = "URL bar autocomplete";
const RECENCY: &str = "History recency";
const BOOKMARKS: &str = "Bookmarks only";
const HISTORY: &str = "Bookmarks and history";

impl Browser {
    pub(super) fn startup_page(&mut self, ui: &mut Ui, query: &str) -> bool {
        let restore = !self.private
            && (RESTORE.to_lowercase().contains(query) || "pinned session".contains(query));
        let url = NEW_TAB.to_lowercase().contains(query) || "home page".contains(query);
        let languages = LANGUAGES.to_lowercase().contains(query);
        let scroll =
            AUTOSCROLL.to_lowercase().contains(query) || "middle mouse button".contains(query);
        let focus =
            "focus foreground background middle click middle-click ctrl-click".contains(query);
        let bookmarks = focus || BOOKMARK_TABS.to_lowercase().contains(query);
        let links = focus || LINK_TABS.to_lowercase().contains(query);
        let autocomplete = !self.private
            && [
                AUTOCOMPLETE,
                RECENCY,
                BOOKMARKS,
                HISTORY,
                "address bar suggestions days",
            ]
            .iter()
            .any(|label| label.to_lowercase().contains(query));
        let show_browsing = languages || scroll || bookmarks || links || autocomplete;

        if !restore && !url && !show_browsing {
            return false;
        }

        heading(ui, Page::Startup);
        if restore || url {
            section(ui, "Startup", |ui| {
                if restore {
                    let mut enabled = self.preferences.data.session.is_some();
                    switch(
                        ui,
                        RESTORE,
                        "Reopen tabs when Janua starts. Pinned tabs always reopen.",
                        &mut enabled,
                    );
                    if enabled != self.preferences.data.session.is_some() {
                        self.save_tabs(enabled);
                    }
                }
                if restore && url {
                    ui.separator();
                }
                if url {
                    self.new_tab_setting(ui);
                }
            });
        }

        if show_browsing {
            let mut browsing = self.preferences.data.browsing.clone();
            section(ui, "Browsing", |ui| {
                if languages {
                    let editing = &mut self.settings.edit_languages;
                    setting(
                        ui,
                        LANGUAGES,
                        "Languages requested from websites, in order of preference.",
                        64.,
                        |ui| {
                            let label = if *editing { "Done" } else { "Edit…" };
                            if ui
                                .add_sized([64., 28.], egui::Button::new(ui.searchable_text(label)))
                                .clicked()
                            {
                                *editing = !*editing;
                            }
                        },
                    );
                    if *editing {
                        language_list(ui, &mut browsing.languages);
                    }
                }

                let mut separate = languages;
                for (visible, title, description, value) in [
                    (
                        scroll,
                        AUTOSCROLL,
                        "Scroll by pressing the middle mouse button and moving the mouse.",
                        &mut browsing.autoscroll,
                    ),
                    (
                        bookmarks,
                        BOOKMARK_TABS,
                        "",
                        &mut browsing.focus_bookmark_tabs,
                    ),
                    (links, LINK_TABS, "", &mut browsing.focus_link_tabs),
                ] {
                    if !visible {
                        continue;
                    }

                    if separate {
                        ui.separator();
                    }
                    switch(ui, title, description, value);
                    separate = true;
                }

                if autocomplete {
                    if separate {
                        ui.separator();
                    }
                    autocomplete_settings(ui, &mut browsing);
                }
            });

            if browsing != self.preferences.data.browsing {
                let mut prefs = self.preferences.data.clone();
                prefs.browsing = browsing;
                self.save_preferences(prefs);
            }
        }

        true
    }

    fn new_tab_setting(&mut self, ui: &mut Ui) {
        let width = ui.available_width().min(284.);
        let saved = &self.preferences.data.new_tab_url;
        let draft = self
            .settings
            .new_tab_url
            .get_or_insert_with(|| saved.clone());
        let mut commit = false;
        setting(ui, NEW_TAB, "", width, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.;
                let edit = ui.add(
                    TextEdit::singleline(draft)
                        .hint_text("about:newtab")
                        .desired_width(width - 40.)
                        .char_limit(16_383)
                        .margin(6.),
                );
                commit = edit.lost_focus();
                if commit && ui.input(|i| i.key_pressed(Key::Escape)) {
                    draft.clone_from(saved);
                }

                let (rect, _) = ui.allocate_exact_size(vec2(24., 24.), egui::Sense::hover());
                if icons::button(
                    ui,
                    rect,
                    Icon::Close,
                    "Reset new tab page",
                    !draft.is_empty(),
                )
                .clicked()
                {
                    draft.clear();
                    commit = true;
                }
            });
        });

        if commit {
            self.save_new_tab_url();
        }

        if let Some(err) = &self.settings.url_error {
            ui.searchable_label(RichText::new(err).color(ui.visuals().error_fg_color));
        }
    }

    pub(in crate::ui) fn save_new_tab_url(&mut self) {
        let Some(draft) = &self.settings.new_tab_url else {
            return;
        };

        self.settings.url_error = None;
        if draft == &self.preferences.data.new_tab_url {
            return;
        }

        let text = draft.trim();
        let url = if text.is_empty() || text.eq_ignore_ascii_case("about:newtab") {
            Ok(String::new())
        } else {
            destination(text, None).and_then(|url| saved_url(&url))
        };
        match url {
            Ok(url) => {
                let mut prefs = self.preferences.data.clone();
                prefs.new_tab_url = url;
                self.save_preferences(prefs);
                self.settings.new_tab_url = None;
            }
            Err(err) => {
                self.settings.url_error = Some(format!("Not saved. {err}"));
            }
        }
    }
}

fn autocomplete_settings(ui: &mut Ui, browsing: &mut BrowsingSettings) {
    let history = &mut browsing.autocomplete_history;
    let description = "Choose which suggestions appear as you type in the address bar.";
    setting(ui, AUTOCOMPLETE, description, 184., |ui| {
        ComboBox::from_id_salt("autocomplete")
            .width(184.)
            .selected_text(ui.searchable_text(if *history { HISTORY } else { BOOKMARKS }))
            .show_ui(ui, |ui| {
                ui.selectable_value(history, false, BOOKMARKS);
                ui.selectable_value(history, true, HISTORY);
            });
    });

    if *history {
        setting(
            ui,
            RECENCY,
            "How far back to look for suggestions.",
            106.,
            |ui| {
                ui.horizontal(|ui| {
                    ui.add(DragValue::new(&mut browsing.history_recency_days).range(1..=u32::MAX));
                    ui.searchable_label(if browsing.history_recency_days == 1 {
                        "day"
                    } else {
                        "days"
                    });
                });
            },
        );
    }
}

fn language_list(ui: &mut Ui, languages: &mut Vec<String>) {
    let mut action = None;
    for (index, code) in languages.iter().enumerate() {
        let name = CHOICES
            .iter()
            .find(|(tag, _)| tag == code)
            .map_or(code.as_str(), |(_, name)| *name);
        ui.push_id(index, |ui| {
            ui.horizontal(|ui| {
                let width = ui.available_width() - 94.;
                let (rect, _) = ui.allocate_exact_size(vec2(width, 24.), egui::Sense::hover());
                ui.searchable_caption(rect, name, 13.);
                ui.spacing_mut().item_spacing.x = 4.;
                for (icon, label, enabled) in [
                    (Icon::Up, "Move up", index > 0),
                    (Icon::Down, "Move down", index + 1 < languages.len()),
                    (Icon::Close, "Remove language", languages.len() > 1),
                ] {
                    let (rect, _) = ui.allocate_exact_size(vec2(24., 24.), egui::Sense::hover());
                    if icons::button(ui, rect, icon, label, enabled).clicked() {
                        action = Some((index, icon));
                    }
                }
            });
        });
    }

    match action {
        Some((index, Icon::Up)) => languages.swap(index, index - 1),
        Some((index, Icon::Down)) => languages.swap(index, index + 1),
        Some((index, Icon::Close)) => {
            languages.remove(index);
        }
        _ => {}
    }

    ComboBox::from_id_salt("add_language")
        .selected_text(ui.searchable_text("Add language…"))
        .width(196.)
        .show_ui(ui, |ui| {
            for &(code, name) in CHOICES {
                if !languages.iter().any(|l| l == code)
                    && ui.selectable_label(false, name).clicked()
                {
                    languages.push(code.into());
                }
            }
        });
}

const CHOICES: &[(&str, &str)] = &[
    ("ar", "Arabic"),
    ("bn", "Bengali"),
    ("bg", "Bulgarian"),
    ("ca", "Catalan"),
    ("zh-CN", "Chinese (Simplified)"),
    ("zh-TW", "Chinese (Traditional)"),
    ("hr", "Croatian"),
    ("cs", "Czech"),
    ("da", "Danish"),
    ("nl", "Dutch"),
    ("en", "English"),
    ("en-AU", "English (Australia)"),
    ("en-CA", "English (Canada)"),
    ("en-GB", "English (UK)"),
    ("en-US", "English (US)"),
    ("et", "Estonian"),
    ("fi", "Finnish"),
    ("fr", "French"),
    ("fr-CA", "French (Canada)"),
    ("de", "German"),
    ("el", "Greek"),
    ("he", "Hebrew"),
    ("hi", "Hindi"),
    ("hu", "Hungarian"),
    ("id", "Indonesian"),
    ("it", "Italian"),
    ("ja", "Japanese"),
    ("ko", "Korean"),
    ("lv", "Latvian"),
    ("lt", "Lithuanian"),
    ("ms", "Malay"),
    ("no", "Norwegian"),
    ("fa", "Persian"),
    ("pl", "Polish"),
    ("pt-BR", "Portuguese (Brazil)"),
    ("pt-PT", "Portuguese (Portugal)"),
    ("ro", "Romanian"),
    ("ru", "Russian"),
    ("sr", "Serbian"),
    ("sk", "Slovak"),
    ("sl", "Slovenian"),
    ("es", "Spanish"),
    ("es-MX", "Spanish (Mexico)"),
    ("sv", "Swedish"),
    ("ta", "Tamil"),
    ("th", "Thai"),
    ("tr", "Turkish"),
    ("uk", "Ukrainian"),
    ("ur", "Urdu"),
    ("vi", "Vietnamese"),
];

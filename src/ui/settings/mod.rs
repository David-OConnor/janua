mod addons;
mod appearance;
mod find;
mod privacy;
mod search;
mod startup;
mod sync;
pub(super) mod task;
mod updates;

use eframe::egui::{
    self, Align, Color32, ComboBox, CursorIcon, FontId, Frame, Layout, Rect, RichText, ScrollArea,
    Sense, StrokeKind, TextEdit, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};
pub(super) use find::SettingsText;
pub(super) use sync::SyncUi;

use super::{
    Browser,
    icons::{self, Icon},
};
use crate::{engine::TimeRangeMenu, navigation::SearchEngine, ui::theme::palette};

const UNLOAD: &str = "Unload tabs you haven’t looked at";
const SPARE: &str = "Keep a process ready for new tabs";
const EXTENSIONS_WIDTH: f32 = 760.;
const TIMES: &[(u32, &str)] = &[
    (0, "Never"),
    (15, "After 15 minutes"),
    (30, "After 30 minutes"),
    (60, "After 1 hour"),
    (120, "After 2 hours"),
    (240, "After 4 hours"),
    (480, "After 8 hours"),
    (1440, "After 24 hours"),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum Page {
    Search,
    #[default]
    Startup,
    Appearance,
    Memory,
    Privacy,
    Passwords,
    Extensions,
    Sync,
    Updates,
}

impl Page {
    fn title(self) -> &'static str {
        match self {
            Self::Search => "Search",
            Self::Startup => "Startup and browsing",
            Self::Appearance => "Appearance",
            Self::Memory => "Memory",
            Self::Privacy => "Privacy and security",
            Self::Passwords => "Passwords",
            Self::Extensions => "Extensions",
            Self::Sync => "Sync",
            Self::Updates => "Updates",
        }
    }
}

#[derive(Default)]
pub(super) struct SettingsUi {
    pub(super) query: String,
    pub(super) time_range: Option<TimeRangeMenu>,
    page: Page,
    find_scope: Option<egui::Id>,
    new_tab_url: Option<String>,
    url_error: Option<String>,
    edit_languages: bool,
    custom: Option<SearchEngine>,
    custom_error: Option<String>,
    addons: addons::AddonSearch,
    extension_settings_height: f32,
    #[cfg(not(target_os = "macos"))]
    updater: software_manager::Updater,
}

impl SettingsUi {
    pub(super) fn passwords_visible(&self) -> bool {
        self.page == Page::Passwords && self.query.trim().is_empty()
    }
}

fn heading(ui: &mut Ui, page: Page) {
    ui.searchable_label(
        RichText::new(page.title())
            .size(21.)
            .strong()
            .color(palette(ui).ink),
    );
    ui.add_space(6.);
}

fn centered(ui: &mut Ui, width: f32, body: impl FnOnce(&mut Ui)) {
    let inset = (ui.available_width() - width).max(32.) / 2.;
    let area = ui.available_rect_before_wrap().shrink2(vec2(inset, 0.));
    ui.scope_builder(UiBuilder::new().max_rect(area), body);
}

impl Browser {
    pub(super) fn open_extensions(&mut self) {
        self.save_new_tab_url();
        self.open_settings();
        if self.tabs[self.active].url == crate::engine::CLEAR_DATA {
            self.close_data_dialog(self.active);
        }
        self.settings.page = Page::Extensions;
        self.settings.addons.clear();
    }

    pub(super) fn manager_visible(&self) -> bool {
        self.tabs[self.active].is_local_settings()
            && self.settings.page == Page::Extensions
            && self.settings.query.trim().is_empty()
            && !self.settings.addons.active()
    }

    fn select_settings_page(&mut self, page: Page) {
        self.save_new_tab_url();
        self.settings.page = page;
        self.settings.query.clear();
    }

    fn settings_search(&mut self, ui: &mut Ui) {
        let search = ui.add(
            TextEdit::singleline(&mut self.settings.query)
                .id_salt("search settings")
                .hint_text("Search settings")
                .desired_width(f32::INFINITY)
                .font(FontId::proportional(12.))
                .margin(egui::Margin {
                    left: 30,
                    right: 6,
                    top: 6,
                    bottom: 6,
                }),
        );
        icons::draw(
            ui.painter(),
            search.rect.left_center() + vec2(15., 0.),
            Icon::Search,
            palette(ui).muted,
            0.72,
        );
    }

    fn settings_content(&mut self, ui: &mut Ui, forward: bool, page_keys: bool) {
        let page = ui.available_rect_before_wrap();
        let pages = [
            (Page::Search, Icon::Search),
            (Page::Startup, Icon::Restore),
            (Page::Appearance, Icon::Appearance),
            (Page::Memory, Icon::Memory),
            (Page::Privacy, Icon::Shield),
            (Page::Passwords, Icon::Key),
            (Page::Extensions, Icon::Extensions),
            (Page::Sync, Icon::Globe),
            (Page::Updates, Icon::Reload),
        ];

        let compact = page.width() < 470.;
        let (side, body) = if compact {
            let split = page.top() + 44.;

            (page.with_max_y(split), page.with_min_y(split))
        } else {
            let split = page.left() + (page.width() * 0.23).clamp(160., 226.);

            (page.with_max_x(split), page.with_min_x(split))
        };
        ui.painter().rect_filled(page, 0, palette(ui).page);
        ui.painter().rect_filled(side, 0, palette(ui).sidebar);

        let inset = if compact { 8. } else { 24. };
        let mut sidebar = ui.new_child(
            UiBuilder::new()
                .id_salt("settings_sidebar")
                .max_rect(side.shrink2(vec2(8., inset))),
        );
        sidebar.spacing_mut().item_spacing.y = 2.;
        sidebar.spacing_mut().interact_size.y = 28.;
        if compact {
            sidebar.horizontal(|ui| {
                ComboBox::from_id_salt("settings page")
                    .width((side.width() * 0.45).min(160.))
                    .truncate()
                    .selected_text(self.settings.page.title())
                    .show_ui(ui, |ui| {
                        for (page, _) in pages {
                            if ui
                                .selectable_label(self.settings.page == page, page.title())
                                .clicked()
                            {
                                self.select_settings_page(page);
                            }
                        }
                    });
                self.settings_search(ui);
            });
        } else {
            ui.painter()
                .vline(side.right(), side.y_range(), (1., palette(ui).line));
            self.settings_search(&mut sidebar);
            sidebar.add_space(14.);
            ScrollArea::vertical().show(&mut sidebar, |sidebar| {
                for (page, icon) in pages {
                    let (row, hit) = sidebar
                        .allocate_exact_size(vec2(sidebar.available_width(), 32.), Sense::click());
                    if self.settings.page == page && self.settings.query.is_empty() {
                        sidebar.painter().rect_filled(row, 6., palette(ui).selected);
                    } else if hit.hovered() {
                        sidebar.painter().rect_filled(row, 6., palette(ui).hover);
                    }
                    icons::draw(
                        sidebar.painter(),
                        row.left_center() + vec2(17., 0.),
                        icon,
                        palette(ui).ink,
                        0.9,
                    );
                    sidebar.searchable_caption(
                        row.with_min_x(row.left() + 33.),
                        page.title(),
                        if row.width() < 165. { 11. } else { 13. },
                    );
                    if hit.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        self.select_settings_page(page);
                    }
                }
            });
        }

        let query = self.settings.query.trim().to_lowercase();
        let mut content = ui.new_child(
            UiBuilder::new()
                .id_salt(("settings_content", self.settings.page, query.is_empty()))
                .max_rect(body),
        );
        if self.settings.passwords_visible() {
            if let Some(url) =
                self.passwords
                    .show(&mut content, &mut self.preferences, &mut self.history)
            {
                let index = self.add_tab(false);
                self.open(ui.ctx(), index, url, None);
            }

            return;
        }

        let show_manager = self.settings.page == Page::Extensions && query.is_empty();
        let width = if show_manager {
            self.settings.addons.show(&mut content, &self.extensions);
            if self.settings.addons.active() {
                return;
            }

            let available = content.available_height();
            let height =
                (available - self.settings.extension_settings_height).max(available * 0.55);
            self.extension_manager(&mut content, height, forward, page_keys);

            EXTENSIONS_WIDTH
        } else {
            600.
        };

        let scroll = ScrollArea::vertical().show(&mut content, |ui| {
            ui.add_space(24.);
            centered(ui, width, |ui| {
                ui.spacing_mut().item_spacing.y = 8.;
                if self.private && !matches!(self.settings.page, Page::Sync | Page::Updates) {
                    ui.colored_label(palette(ui).muted, "Preferences apply only to this private window.");
                }

                let mut found = false;
                for (page, _) in pages {
                    if query.is_empty() && self.settings.page != page {
                        continue;
                    }

                    let filter = if page.title().to_lowercase().contains(&query) {
                        ""
                    } else {
                        query.as_str()
                    };
                    ui.push_id(page, |ui| {
                        found |= match page {
                            Page::Search => self.search_page(ui, filter),
                            Page::Startup => self.startup_page(ui, filter),
                            Page::Appearance => self.appearance_page(ui, filter),
                            Page::Memory => self.memory_page(ui, filter),
                            Page::Privacy => self.privacy_page(ui, filter),
                            Page::Extensions => self.extensions_page(ui, filter),
                            Page::Sync => self.sync_page(ui, filter),
                            Page::Updates => self.updates_page(ui, filter),
                            Page::Passwords => {
                                let matches = "passwords logins accounts vault credentials auto-lock password timeout inactivity idle minutes session never"
                                    .contains(filter);
                                if matches && ui.searchable_button("Manage passwords").clicked() {
                                    self.settings.query.clear();
                                    self.settings.page = Page::Passwords;
                                }

                                matches
                            }
                        };
                    });
                }
                if !found {
                    ui.searchable_label(RichText::new("No matching settings.").color(palette(ui).muted));
                }
                ui.add_space(16.);
            });
        });

        // Give the manager any space freed by collapsing the developer settings.
        if show_manager && self.settings.extension_settings_height != scroll.content_size.y.ceil() {
            self.settings.extension_settings_height = scroll.content_size.y.ceil();
            ui.ctx().request_discard("Resize the extension manager");
        }
    }

    fn extensions_page(&mut self, ui: &mut Ui, query: &str) -> bool {
        let manage =
            "manage extensions add-ons addons plugins installed extensions install update remove permissions enabled options run in private windows xpi find extensions search extensions firefox add-ons mozilla"
                .contains(query);
        let unsigned = "allow unsigned extensions advanced zip".contains(query);
        let folders = &self.preferences.data.developer_extensions;
        let developer = "developer extensions load unpacked local folder manifest.json"
            .contains(query)
            || folders
                .iter()
                .any(|ext| ext.name.to_lowercase().contains(query));
        if !manage && !unsigned && !developer {
            return false;
        }

        if !self.manager_visible() {
            heading(ui, Page::Extensions);
            if manage && ui.searchable_button("Find and manage extensions").clicked() {
                self.open_extensions();
            }
        }

        if developer {
            let searching = !self.settings.query.trim().is_empty();
            collapsible_section(ui, "Developer extensions", searching, |ui| {
                setting(
                    ui,
                    "Load an unpacked extension",
                    "Choose manifest.json in a folder you trust.",
                    135.,
                    |ui| {
                        if ui
                            .add_sized(
                                [135., 28.],
                                egui::Button::new(ui.searchable_text("Choose manifest…")),
                            )
                            .clicked()
                        {
                            self.extensions.choose_manifest = true;
                        }
                    },
                );

                let mut remove = None;
                let folders = &self.preferences.data.developer_extensions;
                for (index, extension) in folders.iter().enumerate() {
                    ui.separator();
                    setting(
                        ui,
                        &extension.name,
                        &extension.folder.to_string_lossy(),
                        90.,
                        |ui| {
                            if ui
                                .add_sized(
                                    [90., 28.],
                                    egui::Button::new(ui.searchable_text("Remove")),
                                )
                                .clicked()
                            {
                                remove = Some(index);
                            }
                        },
                    );
                }

                if let Some(index) = remove {
                    let mut prefs = self.preferences.data.clone();
                    prefs.developer_extensions.remove(index);
                    self.save_preferences(prefs);
                }

                ui.searchable_label(
                    RichText::new(
                        "Restart Janua after adding, editing or removing a developer extension.",
                    )
                    .color(palette(ui).muted)
                    .size(12.),
                );
            });
        }

        if unsigned {
            section(ui, "Advanced", |ui| {
                if self.engine.is_none()
                    && self.error.is_some()
                    && !ui
                        .searchable_button("Retry loading extension settings")
                        .clicked()
                {
                    return;
                }

                let engine = self.engine(ui.ctx());
                let Some(mut allow) = engine.allow_unsigned_extensions() else {
                    ui.searchable_weak("Loading extension settings…");
                    return;
                };

                switch(
                    ui,
                    "Allow unsigned extensions",
                    "Only install packages you trust. Turning this off disables unsigned packages. Developer folders are managed separately.",
                    &mut allow,
                );
                if engine.allow_unsigned_extensions() != Some(allow) {
                    engine.set_allow_unsigned_extensions(allow);
                }
            });
        }

        true
    }

    fn memory_page(&mut self, ui: &mut Ui, query: &str) -> bool {
        let unload =
            UNLOAD.to_lowercase().contains(query) || "tabs inactivity timeout".contains(query);
        let spare = SPARE.to_lowercase().contains(query) || "tabs spare process".contains(query);
        if !unload && !spare {
            return false;
        }

        let mut memory = self.preferences.data.memory;
        heading(ui, Page::Memory);
        section(ui, "Tabs", |ui| {
            if unload {
                unload_timer(ui, &mut memory.discard_hidden_tabs_after_minutes);
            }
            if unload && spare {
                ui.separator();
            }
            if spare {
                switch(
                    ui,
                    SPARE,
                    "Open new tabs faster by keeping an extra process in memory.",
                    &mut memory.keep_spare_web_content_process,
                );
            }
        });

        if memory != self.preferences.data.memory {
            let mut prefs = self.preferences.data.clone();
            prefs.memory = memory;
            self.save_preferences(prefs);
            if self.preferences.data.memory.keep_spare_web_content_process {
                self.engine(ui.ctx());
            }
        }

        true
    }
}

fn unload_timer(ui: &mut Ui, minutes: &mut u32) {
    let description = "Free memory by unloading inactive tabs. They reload when you return. Pinned tabs and tabs with audio, downloads or unsaved changes stay loaded.";
    setting(ui, UNLOAD, description, 142., |ui| {
        let current = TIMES
            .iter()
            .find(|(value, _)| value == minutes)
            .map_or_else(
                || format!("After {minutes} minutes"),
                |(_, name)| name.to_string(),
            );
        ComboBox::from_id_salt("unload_after")
            .width(142.)
            .selected_text(ui.searchable_text(current))
            .show_ui(ui, |ui| {
                for &(value, label) in TIMES {
                    ui.selectable_value(minutes, value, label);
                }
            });
    });
}

fn collapsible_section(ui: &mut Ui, title: &str, default_open: bool, body: impl FnOnce(&mut Ui)) {
    let label = RichText::new(title).strong().color(palette(ui).ink);
    egui::CollapsingHeader::new(ui.searchable_text(label))
        .id_salt(title)
        .default_open(default_open)
        .show_unindented(ui, |ui| section(ui, "", body));
}

fn section(ui: &mut Ui, title: &str, body: impl FnOnce(&mut Ui)) {
    if !title.is_empty() {
        ui.searchable_label(RichText::new(title).strong().color(palette(ui).ink));
    }

    Frame::new()
        .fill(palette(ui).surface)
        .stroke((1., palette(ui).line))
        .corner_radius(10.)
        .inner_margin(egui::Margin::symmetric(16, 13))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.visuals_mut().text_edit_bg_color = Some(palette(ui).sidebar);
            ui.spacing_mut().item_spacing.y = 10.;
            body(ui);
        });
    ui.add_space(5.);
}

fn setting(ui: &mut Ui, title: &str, description: &str, width: f32, control: impl FnOnce(&mut Ui)) {
    let label = |ui: &mut Ui| {
        ui.spacing_mut().item_spacing.y = 4.;
        ui.searchable_label(RichText::new(title).size(13.).color(palette(ui).ink));
        if !description.is_empty() {
            ui.searchable_label(
                RichText::new(description)
                    .size(12.)
                    .color(palette(ui).muted),
            );
        }
    };

    let text_width = ui.available_width() - width - 14.;
    if text_width < 185. {
        ui.vertical(label);
        control(ui);
        return;
    }

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 14.;
        ui.allocate_ui_with_layout(vec2(text_width, 0.), Layout::top_down(Align::Min), |ui| {
            ui.set_width(text_width);
            label(ui);
        });
        control(ui);
    });
}

fn switch(ui: &mut Ui, title: &str, description: &str, value: &mut bool) {
    setting(ui, title, description, 34., |ui| {
        let (rect, mut hit) = ui.allocate_exact_size(vec2(34., 26.), Sense::click());
        if hit.clicked() {
            *value = !*value;
            hit.mark_changed();
        }
        hit.widget_info(|| {
            WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), *value, title)
        });
        let track = Rect::from_center_size(rect.center(), vec2(34., 18.));
        let color = if *value {
            Color32::from_rgb(30, 103, 192)
        } else {
            Color32::from_rgb(177, 184, 196)
        };
        let x = ui.ctx().animate_bool(hit.id, *value);
        ui.painter().rect_filled(track, 9., color);
        ui.painter().circle_filled(
            pos2(track.left() + 9. + 16. * x, track.center().y),
            7.,
            Color32::WHITE,
        );
        if hit.has_focus() || hit.hovered() {
            ui.painter().rect_stroke(
                track.expand(2.),
                11.,
                (1., palette(ui).ink),
                StrokeKind::Outside,
            );
        }
        hit.on_hover_cursor(CursorIcon::PointingHand);
    });
}

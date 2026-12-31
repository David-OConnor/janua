mod privacy;
mod search;
mod startup;
mod updates;

use eframe::egui::{
    self, Align, Color32, ComboBox, CursorIcon, FontId, Frame, Layout, Rect, RichText, ScrollArea,
    Sense, StrokeKind, TextEdit, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};

use super::{
    Browser,
    chrome::{INK, LINE, MUTED},
    icons::{self, Icon},
};
use crate::{engine::TimeRangeMenu, navigation::SearchEngine};

const UNLOAD: &str = "Unload tabs you haven’t looked at";
const SPARE: &str = "Keep a process ready for new tabs";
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
    Memory,
    Privacy,
    Passwords,
    Extensions,
    Updates,
}

impl Page {
    fn title(self) -> &'static str {
        match self {
            Self::Search => "Search",
            Self::Startup => "Startup and browsing",
            Self::Memory => "Memory",
            Self::Privacy => "Privacy and security",
            Self::Passwords => "Passwords",
            Self::Extensions => "Extensions",
            Self::Updates => "Updates",
        }
    }
}

#[derive(Default)]
pub(super) struct SettingsUi {
    pub(super) query: String,
    pub(super) time_range: Option<TimeRangeMenu>,
    page: Page,
    new_tab_url: Option<String>,
    url_error: Option<String>,
    edit_languages: bool,
    custom: Option<SearchEngine>,
    custom_error: Option<String>,
    updater: software_manager::Updater,
}

impl SettingsUi {
    pub(super) fn show_passwords(&mut self) {
        self.query.clear();
        self.page = Page::Passwords;
    }

    pub(super) fn passwords_visible(&self) -> bool {
        self.page == Page::Passwords && self.query.trim().is_empty()
    }
}

fn heading(ui: &mut Ui, page: Page) {
    ui.label(RichText::new(page.title()).size(21.).strong().color(INK));
    ui.add_space(6.);
}

impl Browser {
    pub(super) fn settings_page(&mut self, ui: &mut Ui) {
        let page = ui.available_rect_before_wrap();
        let split = page.left() + (page.width() * 0.23).clamp(160., 226.);
        let side = page.with_max_x(split);
        ui.painter()
            .rect_filled(page, 0, Color32::from_rgb(249, 250, 252));
        ui.painter()
            .rect_filled(side, 0, Color32::from_rgb(239, 241, 245));
        ui.painter().vline(split, page.y_range(), (1., LINE));

        let mut sidebar = ui.new_child(
            UiBuilder::new()
                .id_salt("settings_sidebar")
                .max_rect(side.shrink2(vec2(8., 24.))),
        );
        sidebar.spacing_mut().item_spacing.y = 2.;
        sidebar.spacing_mut().interact_size.y = 28.;
        let search = sidebar.add(
            TextEdit::singleline(&mut self.settings.query)
                .id(Self::settings_search_id())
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
            sidebar.painter(),
            search.rect.left_center() + vec2(15., 0.),
            Icon::Search,
            MUTED,
            0.72,
        );

        let pages = [
            (Page::Search, Icon::Search),
            (Page::Startup, Icon::Restore),
            (Page::Memory, Icon::Memory),
            (Page::Privacy, Icon::Shield),
            (Page::Passwords, Icon::Key),
            (Page::Extensions, Icon::Extensions),
            (Page::Updates, Icon::Reload),
        ];
        sidebar.add_space(14.);
        ScrollArea::vertical().show(&mut sidebar, |sidebar| {
            for (page, icon) in pages {
                let (row, hit) = sidebar
                    .allocate_exact_size(vec2(sidebar.available_width(), 32.), Sense::click());
                if self.settings.page == page && self.settings.query.is_empty() {
                    sidebar
                        .painter()
                        .rect_filled(row, 6., Color32::from_rgb(221, 226, 233));
                } else if hit.hovered() {
                    sidebar
                        .painter()
                        .rect_filled(row, 6., Color32::from_black_alpha(10));
                }
                icons::draw(
                    sidebar.painter(),
                    row.left_center() + vec2(17., 0.),
                    icon,
                    INK,
                    0.9,
                );
                sidebar.painter().text(
                    row.left_center() + vec2(33., 0.),
                    egui::Align2::LEFT_CENTER,
                    page.title(),
                    FontId::proportional(if row.width() < 165. { 11. } else { 13. }),
                    INK,
                );
                if hit.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    self.save_new_tab_url();
                    self.settings.page = page;
                    self.settings.query.clear();
                }
            }
        });

        let query = self.settings.query.trim().to_lowercase();
        let mut content = ui.new_child(
            UiBuilder::new()
                .id_salt(("settings_content", self.settings.page, query.is_empty()))
                .max_rect(page.with_min_x(split)),
        );
        if self.settings.passwords_visible() {
            if let Some(url) = self.passwords.show(&mut content) {
                let index = self.add_tab(false);
                self.open(ui.ctx(), index, url, None);
            }

            return;
        }

        ScrollArea::vertical().show(&mut content, |ui| {
            let inset = (ui.available_width() - 600.).max(32.) / 2.;
            ui.add_space(24.);
            let area = ui.available_rect_before_wrap().shrink2(vec2(inset, 0.));
            ui.scope_builder(UiBuilder::new().max_rect(area), |ui| {
                ui.spacing_mut().item_spacing.y = 8.;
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
                            Page::Memory => self.memory_page(ui, filter),
                            Page::Privacy => self.privacy_page(ui, filter),
                            Page::Extensions => self.extensions_page(ui, filter),
                            Page::Updates => self.updates_page(ui, filter),
                            Page::Passwords => {
                                let matches =
                                    "passwords logins accounts vault credentials".contains(filter);
                                if matches && ui.button("Manage passwords").clicked() {
                                    self.settings.show_passwords();
                                }

                                matches
                            }
                        };
                    });
                }
                if !found {
                    ui.label(RichText::new("No matching settings.").color(MUTED));
                }
                ui.add_space(16.);
            });
        });
    }

    fn extensions_page(&mut self, ui: &mut Ui, query: &str) -> bool {
        let manage =
            "manage extensions add-ons addons plugins install update remove permissions xpi"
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

        heading(ui, Page::Extensions);
        if manage {
            section(ui, "Manage extensions", |ui| {
                setting(
                    ui,
                    "Installed extensions",
                    "Install or update from a file, review permissions, and turn extensions on or off.",
                    90.,
                    |ui| {
                        if ui
                            .add_sized([90., 28.], egui::Button::new("Manage…"))
                            .clicked()
                        {
                            self.open_extensions(ui.ctx());
                        }
                    },
                );
            });
        }

        if developer {
            section(ui, "Developer extensions", |ui| {
                setting(
                    ui,
                    "Load an unpacked extension",
                    "Choose manifest.json in a folder you trust.",
                    135.,
                    |ui| {
                        if ui
                            .add_sized([135., 28.], egui::Button::new("Choose manifest…"))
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
                                .add_sized([90., 28.], egui::Button::new("Remove"))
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

                ui.label(
                    RichText::new(
                        "Restart Janua after adding, editing or removing a developer extension.",
                    )
                    .color(MUTED)
                    .size(12.),
                );
            });
        }

        if unsigned {
            section(ui, "Advanced", |ui| {
                if self.engine.is_none()
                    && self.error.is_some()
                    && !ui.button("Retry loading extension settings").clicked()
                {
                    return;
                }

                let engine = self.engine(ui.ctx());
                let Some(mut allow) = engine.allow_unsigned_extensions() else {
                    ui.weak("Loading extension settings…");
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
            .selected_text(current)
            .show_ui(ui, |ui| {
                for &(value, label) in TIMES {
                    ui.selectable_value(minutes, value, label);
                }
            });
    });
}

fn section(ui: &mut Ui, title: &str, body: impl FnOnce(&mut Ui)) {
    ui.label(RichText::new(title).strong().color(INK));
    Frame::new()
        .fill(Color32::WHITE)
        .stroke((1., LINE))
        .corner_radius(10.)
        .inner_margin(egui::Margin::symmetric(16, 13))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.visuals_mut().text_edit_bg_color = Some(Color32::from_rgb(239, 241, 245));
            ui.spacing_mut().item_spacing.y = 10.;
            body(ui);
        });
    ui.add_space(5.);
}

fn setting(ui: &mut Ui, title: &str, description: &str, width: f32, control: impl FnOnce(&mut Ui)) {
    let label = |ui: &mut Ui| {
        ui.spacing_mut().item_spacing.y = 4.;
        ui.label(RichText::new(title).size(13.).color(INK));
        if !description.is_empty() {
            ui.label(RichText::new(description).size(12.).color(MUTED));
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
            ui.painter()
                .rect_stroke(track.expand(2.), 11., (1., INK), StrokeKind::Outside);
        }
        hit.on_hover_cursor(CursorIcon::PointingHand);
    });
}

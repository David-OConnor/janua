pub(super) mod catalog;

use catalog::Addon;
use eframe::egui::{Button, Color32, Context, Key, RichText, ScrollArea, TextEdit, Ui, vec2};
use tempfile::TempPath;

use super::{Browser, EXTENSIONS_WIDTH, SettingsText, centered, section, setting, task::Task};
use crate::ui::{
    extensions::Extensions,
    theme::{PRIMARY, palette},
};

#[derive(Default)]
pub(super) struct AddonSearch {
    input: String,
    results: Option<Results>,
    download: Option<Download>,
}

struct Results {
    query: String,
    items: Vec<Addon>,
    search: Option<Task<Vec<Addon>>>,
    error: Option<String>,
}

struct Download {
    id: String,
    name: String,
    task: Task<TempPath>,
}

impl Browser {
    pub(in crate::ui) fn poll_extension_download(&mut self, ctx: &Context) {
        let Some(download) = &self.settings.addons.download else {
            return;
        };

        let Some(result) = download.task.poll() else {
            return;
        };

        match result {
            Ok(file) => {
                if let Err(err) = self.engine(ctx).install_downloaded_extension(file) {
                    self.error = Some(err.to_string());
                }
            }
            Err(err) => self.error = Some(format!("Could not download {}. {err:#}", download.name)),
        }

        self.settings.addons.download = None;
    }
}

impl AddonSearch {
    pub(super) fn downloading(&self) -> bool {
        self.download.is_some()
    }

    pub(super) fn active(&self) -> bool {
        self.results.is_some()
    }

    pub(super) fn clear(&mut self) {
        self.input.clear();
        self.results = None;
    }

    pub(super) fn show(&mut self, ui: &mut Ui, extensions: &Extensions) {
        ui.add_space(16.);
        centered(ui, EXTENSIONS_WIDTH, |ui| {
            ui.horizontal_wrapped(|ui| self.search_bar(ui));
        });
        ui.add_space(12.);

        let Some(results) = &mut self.results else {
            return;
        };

        results.poll();
        ScrollArea::vertical()
            .id_salt(("addon_results", &results.query))
            .show(ui, |ui| {
                centered(ui, EXTENSIONS_WIDTH, |ui| {
                    ui.spacing_mut().item_spacing.y = 8.;
                    results.show(ui, extensions, &mut self.download);
                });
            });
    }

    fn search_bar(&mut self, ui: &mut Ui) {
        let width = ui.available_width() - if self.active() { 150. } else { 90. };
        let edit = ui.add(
            TextEdit::singleline(&mut self.input)
                .hint_text("Search Firefox Add-ons")
                .char_limit(100)
                .margin(7.)
                .desired_width(width.max(40.)),
        );

        let query = self.input.trim();
        let pending = self
            .results
            .as_ref()
            .is_some_and(|results| results.query == query && results.search.is_some());
        let enabled = !query.is_empty() && !pending;
        let button = Button::new(ui.searchable_text(RichText::new("Search").color(Color32::WHITE)))
            .fill(PRIMARY)
            .min_size(vec2(68., 30.));
        let submit = ui.add_enabled(enabled, button).clicked()
            || edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));

        if self.active() && (query.is_empty() || ui.searchable_button("Clear").clicked()) {
            self.clear();
            edit.request_focus();
        } else if enabled && submit {
            let term = query.to_owned();
            self.results = Some(Results {
                query: query.to_owned(),
                items: catalog::zotero(query).into_iter().collect(),
                search: Some(Task::start(ui.ctx(), move || catalog::search(&term))),
                error: None,
            });
        }
    }
}

impl Results {
    fn poll(&mut self) {
        let Some(reply) = self.search.as_ref().and_then(Task::poll) else {
            return;
        };

        self.search = None;
        match reply {
            Ok(items) => self.items.extend(items),
            Err(err) => self.error = Some(format!("Could not search Firefox Add-ons. {err:#}")),
        }
    }

    fn show(&self, ui: &mut Ui, extensions: &Extensions, download: &mut Option<Download>) {
        let title = match download {
            Some(file) => format!("Downloading {}…", file.name),
            None => format!("Results for “{}”", self.query),
        };

        section(ui, &title, |ui| {
            for (i, addon) in self.items.iter().enumerate() {
                if i > 0 {
                    ui.separator();
                }

                setting(ui, &addon.name, &addon.details, 76., |ui| {
                    if download.as_ref().is_some_and(|file| file.id == addon.id) {
                        ui.spinner();

                        return;
                    }

                    let label = if extensions.has_action(&addon.id) {
                        "Reinstall"
                    } else {
                        "Install"
                    };
                    let button =
                        Button::new(ui.searchable_text(RichText::new(label).color(Color32::WHITE)))
                            .fill(Color32::from_rgb(28, 126, 70))
                            .min_size(vec2(76., 28.));
                    if ui.add_enabled(download.is_none(), button).clicked() {
                        let package = addon.package.clone();
                        *download = Some(Download {
                            id: addon.id.clone(),
                            name: addon.name.clone(),
                            task: Task::start(ui.ctx(), move || package.download()),
                        });
                    }
                });
            }

            if self.search.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.searchable_label("Searching Firefox Add-ons…");
                });
            } else if let Some(error) = &self.error {
                ui.searchable_label(RichText::new(error).color(ui.visuals().error_fg_color));
            } else if self.items.is_empty() {
                ui.searchable_label(RichText::new("No extensions found.").color(palette(ui).muted));
            }
        });
    }
}

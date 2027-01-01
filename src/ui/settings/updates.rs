use eframe::egui::Ui;

use super::{Browser, Page, SettingsText, heading, section};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const KEYWORDS: &str = "janua version check for updates release notes download and install restart";

impl Browser {
    pub(super) fn updates_page(&mut self, ui: &mut Ui, query: &str) -> bool {
        if !KEYWORDS.contains(query) {
            return false;
        }

        heading(ui, Page::Updates);
        section(ui, &format!("Janua {VERSION}"), |ui| {
            ui.spacing_mut().interact_size.y = 28.;
            ui.horizontal_wrapped(|ui| self.update_controls(ui));
        });

        true
    }

    #[cfg(target_os = "macos")]
    fn update_controls(&mut self, ui: &mut Ui) {
        if ui.searchable_button("View releases on GitHub").clicked() {
            let index = self.add_tab(false);
            let url = "https://github.com/David-OConnor/janua/releases";
            self.open(ui.ctx(), index, url.into(), None);
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn update_controls(&mut self, ui: &mut Ui) {
        use std::time::Duration;

        use eframe::egui::{ProgressBar, RichText, ViewportCommand};
        use software_manager::{Application, Error, UpdateStatus};

        use crate::ui::theme::palette;

        let updater = &mut self.settings.updater;
        updater.poll();

        if updater.busy() {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }

        let mut check = false;
        let mut download = false;
        let mut install = false;
        let mut notes = None;

        match updater.status() {
            UpdateStatus::Idle => {
                check = ui.searchable_button("Check for updates").clicked();
            }
            UpdateStatus::Checking(_) => {
                ui.spinner();
                ui.searchable_label("Checking for updates…");
            }
            UpdateStatus::UpToDate => {
                ui.searchable_label("This is the latest version.");
                check = ui.searchable_button("Check again").clicked();
            }
            UpdateStatus::Available(release) => {
                ui.searchable_label(format!("Version {} is available.", release.version));
                if ui.link(ui.searchable_text("Release notes")).clicked() {
                    notes = Some(release.page_url.clone());
                }

                download = ui
                    .searchable_button("Download and install")
                    .on_hover_text(format!(
                        "Download the update ({:.1} MB). You can restart to install it when ready.",
                        release.size as f64 / 1_000_000.
                    ))
                    .clicked();
            }
            UpdateStatus::Downloading {
                release, progress, ..
            } => {
                ui.add(
                    ProgressBar::new(progress.fraction())
                        .text(format!("Downloading {}…", release.version))
                        .desired_width(ui.available_width()),
                );
            }
            UpdateStatus::Ready(staged) => {
                ui.searchable_label(format!("Version {} is downloaded.", staged.release.version));
                install = ui
                    .searchable_button("Restart and install")
                    .on_hover_text("Save your work first. Restarting Janua closes all tabs.")
                    .clicked();
            }
            UpdateStatus::Installing => {
                ui.searchable_label("Installing…");
            }
            UpdateStatus::Failed(error @ Error::NoRelease) => {
                ui.searchable_label(RichText::new(error.to_string()).color(palette(ui).muted));
                check = ui.searchable_button("Check again").clicked();
            }
            UpdateStatus::Failed(error) => {
                ui.searchable_label(
                    RichText::new(error.to_string()).color(ui.visuals().error_fg_color),
                );
                check = ui.searchable_button("Try again").clicked();
            }
        }

        let ctx = ui.ctx().clone();
        let repaint = move || ctx.request_repaint();

        if check {
            updater.check(Application::Janua, VERSION, repaint);
        } else if download {
            updater.download(repaint);
        } else if install && updater.install_on_exit() {
            ui.ctx().send_viewport_cmd(ViewportCommand::Close);
        } else if let Some(url) = notes {
            let index = self.add_tab(false);
            self.open(ui.ctx(), index, url, None);
        }
    }
}

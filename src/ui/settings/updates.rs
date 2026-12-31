use std::time::Duration;

use eframe::egui::{ProgressBar, Ui, ViewportCommand};
use software_manager::{Application, Error, UpdateStatus};

use super::{Browser, MUTED, Page, heading, section};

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

    fn update_controls(&mut self, ui: &mut Ui) {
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
                check = ui.button("Check for updates").clicked();
            }
            UpdateStatus::Checking(_) => {
                ui.spinner();
                ui.label("Checking for updates…");
            }
            UpdateStatus::UpToDate => {
                ui.label("This is the latest version.");
                check = ui.button("Check again").clicked();
            }
            UpdateStatus::Available(release) => {
                ui.label(format!("Version {} is available.", release.version));
                if ui.link("Release notes").clicked() {
                    notes = Some(release.page_url.clone());
                }

                download = ui
                    .button("Download and install")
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
                ui.label(format!("Version {} is downloaded.", staged.release.version));
                install = ui
                    .button("Restart and install")
                    .on_hover_text("Save your work first. Restarting Janua closes all tabs.")
                    .clicked();
            }
            UpdateStatus::Installing => {
                ui.label("Installing…");
            }
            UpdateStatus::Failed(error @ Error::NoRelease) => {
                ui.colored_label(MUTED, error.to_string());
                check = ui.button("Check again").clicked();
            }
            UpdateStatus::Failed(error) => {
                ui.colored_label(ui.visuals().error_fg_color, error.to_string());
                check = ui.button("Try again").clicked();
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

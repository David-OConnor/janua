use eframe::egui::{Align, Button, Context, Id, Layout, Modal, RichText, ScrollArea, Ui};
use rfd::FileDialog;

use crate::{
    engine::extensions::{Group, Prompt, developer},
    ui::{Browser, theme::palette},
};

fn permissions(ui: &mut Ui, groups: &[Group]) {
    for group in groups {
        ui.strong(&group.heading);
        for line in &group.lines {
            ui.label(format!("  •  {line}"));
        }
    }
}

fn dialog(ctx: &Context, prompt: &Prompt, trusted: &mut bool) -> Option<bool> {
    let modal = Modal::new(Id::unique(("extension_prompt", prompt.request))).show(ctx, |ui| {
        ui.set_width((ctx.content_rect().width() - 64.).clamp(180., 440.));
        ui.spacing_mut().item_spacing.y = 8.;
        let height = (ctx.content_rect().height() - 150.).clamp(80., 460.);
        ScrollArea::vertical().max_height(height).show(ui, |ui| {
            ui.label(
                RichText::new(&prompt.title)
                    .strong()
                    .size(18.)
                    .color(palette(ui).ink),
            );
            if !prompt.version.is_empty() {
                ui.label(RichText::new(&prompt.version).color(palette(ui).muted));
            }
            if !prompt.intro.is_empty() {
                ui.separator();
                ui.label(&prompt.intro);
                permissions(ui, &prompt.groups);
            }
            if let Some(intro) = &prompt.kept_intro {
                ui.collapsing(intro, |ui| permissions(ui, &prompt.kept));
            }
            if !prompt.notice.is_empty() {
                ui.label(&prompt.notice);
            }
        });
        if prompt.unsigned {
            ui.checkbox(trusted, "I trust this extension");
        }
        ui.separator();

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().interact_size.y = 28.;
            if !prompt.accept.is_empty()
                && ui
                    .add_enabled(!prompt.unsigned || *trusted, Button::new(prompt.accept))
                    .clicked()
            {
                return Some(true);
            }

            ui.button(prompt.deny).clicked().then_some(false)
        })
        .inner
    });

    modal
        .inner
        .or_else(|| modal.should_close().then_some(false))
}

impl Browser {
    pub(in crate::ui) fn extension_dialogs(&mut self, ctx: &Context, frame: &eframe::Frame) {
        let removal_view = self.removal_view();
        let ext = &mut self.extensions;
        if std::mem::take(&mut ext.choose_manifest) {
            let file = FileDialog::new()
                .set_parent(frame)
                .set_title("Choose the extension’s manifest.json")
                .add_filter("Extension manifest", &["json"])
                .pick_file();
            if let Some(path) = file {
                match developer::review(&path, &self.preferences.data.developer_extensions) {
                    Ok(review) => {
                        ext.trusted = false;
                        ext.developer = Some(review);
                    }
                    Err(err) => self.error = Some(format!("{err:#}")),
                }
            }
        }

        if let Some((extension, prompt)) = &ext.developer {
            if let Some(accepted) = dialog(ctx, prompt, &mut ext.trusted) {
                let extension = extension.clone();
                ext.developer = None;
                ext.trusted = false;
                if accepted {
                    let mut prefs = self.preferences.data.clone();
                    prefs.developer_extensions.push(extension);
                    self.save_preferences(prefs);
                }
                ctx.request_repaint();
            }

            return;
        }

        let Some(engine) = &self.engine else {
            return;
        };

        if let Some(prompt) = ext.prompts.front() {
            let stale = prompt.confirm_view.is_some() && prompt.confirm_view != removal_view;
            let answer = if stale {
                Some(false)
            } else {
                dialog(ctx, prompt, &mut ext.trusted)
            };

            if let Some(accepted) = answer {
                engine.answer_extension(prompt, accepted);
                ext.prompts.pop_front();
                ext.trusted = false;
                ctx.request_repaint();
            }

            return;
        }

        if std::mem::take(&mut ext.choose_file) {
            let file = FileDialog::new()
                .set_parent(frame)
                .set_title("Install extension")
                .add_filter("Extensions", &["xpi", "zip"])
                .add_filter("All files", &["*"])
                .pick_file();
            if let Some(path) = file {
                if let Some(path) = path.to_str() {
                    engine.install_extension(path);
                } else {
                    self.error = Some("The extension path must be valid UTF-8.".into());
                }
            }
        }
    }
}

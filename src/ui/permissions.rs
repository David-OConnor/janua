use std::collections::VecDeque;

use eframe::egui::{
    Button, Color32, ComboBox, Context, Frame, Grid, Id, Modal, Popup, PopupCloseBehavior, Rect,
    RichText, ScrollArea, Ui, vec2,
};
use url::Url;

use super::icons::{self, Icon};
use crate::{
    engine::{
        Engine,
        permissions::{Device, Outcome, Prompt, Site},
    },
    ui::theme::palette,
};

#[derive(Default)]
pub(super) struct Permissions {
    pub site: Site,
    prompts: VecDeque<Prompt>,
}

fn matches_origin(origin: Option<&str>, address: &str) -> bool {
    let Some(origin) = origin else {
        return address.starts_with("file:");
    };

    Url::parse(address).is_ok_and(|url| {
        matches!(url.scheme(), "http" | "https") && url.origin().ascii_serialization() == origin
    })
}

fn frame(ctx: &Context) -> Frame {
    let colors = crate::ui::theme::for_theme(ctx.theme());

    Frame::popup(&ctx.global_style())
        .fill(colors.surface)
        .stroke((1., colors.line))
        .corner_radius(11.)
        .inner_margin(16)
}

impl Permissions {
    pub fn enqueue(&mut self, prompt: Prompt) {
        self.prompts.push_back(prompt);
    }

    pub fn cancel(&mut self, request: u64) {
        self.prompts.retain(|p| p.request != request);
    }

    pub fn pending(&self) -> bool {
        !self.prompts.is_empty()
    }

    pub fn capture_label(&self) -> Option<&'static str> {
        match (self.site.camera.in_use, self.site.microphone.in_use) {
            (true, true) => Some("Camera and microphone in use"),
            (true, false) => Some("Camera in use"),
            (false, true) => Some("Microphone in use"),
            _ => None,
        }
    }

    pub fn show(&mut self, ctx: &Context, engine: &Engine, address: &str) {
        let Some(prompt) = self.prompts.front_mut() else {
            return;
        };

        if !matches_origin(prompt.origin.as_deref(), address) {
            engine.cancel_permission(prompt.request);
            self.prompts.pop_front();
            ctx.request_repaint();

            return;
        }

        if !ctx.input(|i| i.focused) {
            return;
        }

        if !prompt.shown {
            if Popup::is_any_open(ctx) {
                return;
            }

            engine.permission_shown(prompt);
        }

        let modal = Modal::new(Id::unique(("media_permission", prompt.request)))
            .frame(frame(ctx))
            .show(ctx, |ui| question(ui, prompt, engine.is_private()));
        let answer = modal
            .inner
            .or_else(|| modal.should_close().then_some(Outcome::Dismissed));
        if let Some(answer) = answer {
            engine.answer_permission(prompt, answer);
            self.prompts.pop_front();
            ctx.request_repaint();
        }
    }

    pub fn site_button(&self, ui: &Ui, rect: Rect, engine: &Engine, view: u64, address: &str) {
        let button = icons::button(
            ui,
            rect,
            Icon::Globe,
            "Camera and microphone permissions",
            true,
        );
        if let Some(label) = self.capture_label() {
            ui.painter()
                .circle_filled(rect.right_top() + vec2(-5., 5.), 4., Color32::RED);
            button.clone().on_hover_text(label);
        }

        let Some(origin) = self.site.origin.as_deref() else {
            return;
        };

        Popup::from_toggle_button_response(&button)
            .id(button.id.with((view, origin)))
            .gap(6.)
            .frame(frame(ui.ctx()))
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                if !matches_origin(Some(origin), address) {
                    ui.close();

                    return;
                }

                ui.set_width(282.);
                ui.spacing_mut().item_spacing.y = 8.;
                ui.label(RichText::new(origin).size(16.).strong().color(palette(ui).ink));
                if let Some(label) = self.capture_label() {
                    ui.strong(label);
                }
                ui.separator();
                Grid::new("media_access").spacing(vec2(14., 8.)).show(ui, |ui| {
                    for (device, label, access) in [
                        (Device::Microphone, "Microphone", &self.site.microphone),
                        (Device::Camera, "Camera", &self.site.camera),
                    ] {
                        ui.strong(label);
                        ui.label(match access.decision {
                            Some(Outcome::AllowAlways) => "Allowed",
                            Some(Outcome::AllowOnce) => "Allowed once",
                            Some(Outcome::Block) => "Blocked",
                            _ => "No saved choice",
                        });
                        if ui.button("Reset").clicked() {
                            engine.reset_permission(view, &self.site, device);
                        }
                        ui.end_row();
                    }
                });
                ui.colored_label(
                    palette(ui).muted,
                    "Reset clears saved choices and temporary blocks. Reload the page to ask again.",
                );
            });
    }
}

fn question(ui: &mut Ui, prompt: &mut Prompt, private: bool) -> Option<Outcome> {
    let device = match prompt.device {
        Device::Camera => "camera",
        Device::Microphone => "microphone",
    };
    let site = prompt.origin.as_deref().unwrap_or("This local file");
    let bounds = ui.ctx().content_rect();
    ui.set_width((bounds.width() - 64.).clamp(200., 360.));
    ui.spacing_mut().item_spacing.y = 8.;

    ScrollArea::vertical()
        .max_height((bounds.height() - 64.).max(120.))
        .show(ui, |ui| {
            ui.label(
                RichText::new(site)
                    .strong()
                    .size(17.)
                    .color(palette(ui).ink),
            );
            if prompt.system_denied {
                ui.label(format!("Your system is blocking the {device}."));
                ui.label("Check your system privacy settings, then try again.");

                return ui.button("Close").clicked().then_some(Outcome::Dismissed);
            }

            ui.label(format!("Allow this page to use your {device}?"));
            if prompt.os_hint {
                ui.colored_label(
                    palette(ui).muted,
                    "Your system may also ask for permission.",
                );
            }
            if prompt.choices.len() > 1 {
                ComboBox::from_id_salt("device")
                    .width(ui.available_width())
                    .truncate()
                    .show_index(ui, &mut prompt.selected, prompt.choices.len(), |i| {
                        let label = &prompt.choices[i].label;
                        if label.is_empty() {
                            format!("Device {}", i + 1)
                        } else {
                            label.clone()
                        }
                    });
            }
            ui.separator();

            let allow = if private {
                "Allow for this private session"
            } else {
                "Always allow"
            };
            for (text, outcome) in [
                ("Allow this time", Outcome::AllowOnce),
                (allow, Outcome::AllowAlways),
                ("Block", Outcome::Block),
                ("Not now", Outcome::Dismissed),
            ] {
                if prompt.origin.is_none()
                    && matches!(outcome, Outcome::AllowAlways | Outcome::Block)
                {
                    continue;
                }

                if ui
                    .add_sized([ui.available_width(), 28.], Button::new(text))
                    .clicked()
                {
                    return Some(outcome);
                }
            }

            None
        })
        .inner
}

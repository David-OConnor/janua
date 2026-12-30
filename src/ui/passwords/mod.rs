mod manager;

use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::{Duration, Instant},
};

use anyhow::Result;
use arboard::Clipboard;
#[cfg(target_os = "linux")]
use arboard::SetExtLinux;
#[cfg(windows)]
use arboard::SetExtWindows;
use eframe::egui::{
    self, Button, Color32, Context, Frame, Key, RichText, ScrollArea, TextEdit, Ui, vec2,
};
use rfd::FileDialog;
use zeroize::Zeroizing;

use super::{
    chrome::{INK, LINE, MUTED},
    icons::{self, Icon},
};
use crate::passwords::Vault;
use manager::{Manager, Panel};

const BLUE: Color32 = Color32::from_rgb(36, 93, 177);
const LOCK_AFTER: Duration = Duration::from_secs(300);
const CLEAR_AFTER: Duration = Duration::from_secs(30);

pub(super) struct PasswordUi {
    path: PathBuf,
    key: Zeroizing<String>,
    repeat: Zeroizing<String>,
    error: Option<String>,
    opening: Option<Receiver<Result<Vault>>>,
    manager: Option<Manager>,
    activity: Instant,
}

struct Copied {
    clipboard: Clipboard,
    password: Zeroizing<String>,
    start: Instant,
}

impl Copied {
    fn new(password: Zeroizing<String>) -> Result<Self> {
        let mut clipboard = Clipboard::new()?;
        #[cfg(windows)]
        let writer = clipboard.set().exclude_from_monitoring();
        #[cfg(target_os = "linux")]
        let writer = clipboard.set().exclude_from_history();
        writer.text(password.as_str())?;

        Ok(Self {
            clipboard,
            password,
            start: Instant::now(),
        })
    }
}

impl Drop for Copied {
    fn drop(&mut self) {
        if let Ok(text) = self.clipboard.get_text()
            && Zeroizing::new(text) == self.password
        {
            let _ = self.clipboard.clear();
        }
    }
}

#[derive(Clone, Copy)]
enum Transfer {
    Backup,
    Restore,
}

impl PasswordUi {
    pub(super) fn new(path: PathBuf) -> Self {
        Self {
            path,
            key: Zeroizing::default(),
            repeat: Zeroizing::default(),
            error: None,
            opening: None,
            manager: None,
            activity: Instant::now(),
        }
    }

    pub(super) fn lock(&mut self) {
        self.manager = None;
        self.opening = None;
        self.key = Zeroizing::default();
        self.repeat = Zeroizing::default();
        self.error = None;
    }

    pub(super) fn tick(&mut self, ctx: &Context, visible: bool) {
        if let Some(rx) = &self.opening {
            let result = match rx.try_recv() {
                Ok(result) => result.and_then(Manager::new),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    Err(anyhow::anyhow!("Could not open passwords."))
                }
            };
            self.opening = None;

            match result {
                Ok(manager) => self.manager = Some(manager),
                Err(err) => self.error = Some(err.to_string()),
            }
        }

        if self.manager.is_none() && self.key.is_empty() && self.repeat.is_empty() {
            return;
        }

        if self.activity.elapsed() >= LOCK_AFTER || (!visible && self.manager.is_none()) {
            self.lock();
            return;
        }

        let focused = visible && ctx.input(|i| i.focused);
        if focused && ctx.input(|i| !i.events.is_empty()) {
            self.activity = Instant::now();
        }

        ctx.request_repaint_after(LOCK_AFTER.saturating_sub(self.activity.elapsed()));

        let Some(manager) = &mut self.manager else {
            return;
        };

        if !focused {
            manager.reveal = false;
        }

        if let Some(copy) = &manager.copied {
            let remaining = CLEAR_AFTER.saturating_sub(copy.start.elapsed());
            if remaining.is_zero() {
                manager.copied = None;
            } else {
                ctx.request_repaint_after(remaining);
            }
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui) -> Option<String> {
        ui.spacing_mut().item_spacing.y = 9.;
        ui.spacing_mut().button_padding = vec2(12., 6.);
        ui.spacing_mut().interact_size.y = 28.;
        ui.visuals_mut().override_text_color = Some(INK);
        ui.visuals_mut().text_edit_bg_color = Some(Color32::WHITE);
        ui.visuals_mut().hyperlink_color = BLUE;
        ui.visuals_mut().widgets.inactive.weak_bg_fill = Color32::WHITE;
        ui.visuals_mut().widgets.inactive.bg_stroke = (1., LINE).into();

        let Some(manager) = &mut self.manager else {
            self.unlock_page(ui);
            return None;
        };

        if manager.header(ui) {
            self.lock();
            return None;
        }

        manager.show(ui)
    }

    fn unlock_page(&mut self, ui: &mut Ui) {
        let create = !self.path.exists();
        let width = (ui.available_width() - 64.).clamp(210., 364.);
        let top = (ui.available_height() * 0.14).clamp(12., 110.);

        ScrollArea::vertical().show(ui, |ui| {
            ui.add_space(top);
            ui.vertical_centered(|ui| {
                Frame::new()
                    .fill(Color32::WHITE)
                    .stroke((1., LINE))
                    .corner_radius(12.)
                    .inner_margin(22)
                    .show(ui, |ui| {
                        ui.set_width(width);
                        let (icon, _) =
                            ui.allocate_exact_size(vec2(44., 44.), egui::Sense::hover());
                        ui.painter().circle_filled(
                            icon.center(),
                            22.,
                            Color32::from_rgb(228, 239, 253),
                        );
                        icons::draw(ui.painter(), icon.center(), Icon::Key, BLUE, 1.24);
                        ui.label(RichText::new("Passwords").size(22.).strong());
                        self.unlock_form(ui, create);
                    });
            });
        });
    }

    fn unlock_form(&mut self, ui: &mut Ui, create: bool) {
        if self.opening.is_some() {
            ui.spinner();
            ui.label("Opening passwords…");
            return;
        }

        let description = if create {
            "Create a primary password to protect logins on this device. If you forget it, Janua cannot recover them."
        } else {
            "Enter your primary password to unlock saved logins on this device."
        };
        ui.label(RichText::new(description).color(MUTED));
        ui.add_space(4.);

        let key = field(ui, "Primary password", &mut self.key, true);
        if key.changed() {
            self.activity = Instant::now();
        }

        let mut submit = enter(ui, &key);
        if create {
            let repeat = field(ui, "Confirm primary password", &mut self.repeat, true);
            if repeat.changed() {
                self.activity = Instant::now();
            }
            if submit {
                repeat.request_focus();
            }

            submit = enter(ui, &repeat);
            ui.label(
                RichText::new("Use at least 12 characters.")
                    .color(MUTED)
                    .size(12.),
            );
        }
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }

        let label = if create {
            "Create password vault"
        } else {
            "Unlock"
        };
        if primary(ui, label) || submit {
            if create && self.key != self.repeat {
                self.error = Some("The passwords don't match.".into());
                return;
            }

            self.open(ui.ctx(), create);
        }
        ui.label(
            RichText::new("Locks after 5 minutes of inactivity.")
                .color(MUTED)
                .size(12.),
        );
    }

    fn open(&mut self, ctx: &Context, create: bool) {
        let path = self.path.clone();
        let key = std::mem::take(&mut self.key);
        self.repeat = Zeroizing::default();
        self.activity = Instant::now();
        self.error = None;

        let (tx, rx) = mpsc::channel();
        self.opening = Some(rx);
        let ctx = ctx.clone();
        thread::spawn(move || {
            let result = if create {
                Vault::create(&path, &key)
            } else {
                Vault::unlock(&path, &key)
            };
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }

    pub(super) fn file_dialog(&mut self, frame: &eframe::Frame) {
        let Some(manager) = &mut self.manager else {
            return;
        };
        let Some(action) = manager.transfer.take() else {
            return;
        };

        let dialog = FileDialog::new()
            .set_parent(frame)
            .add_filter("Encrypted passwords", &["db"]);
        match action {
            Transfer::Backup => {
                if let Some(path) = dialog
                    .set_title("Back up encrypted passwords")
                    .set_file_name("janua-passwords.db")
                    .save_file()
                {
                    match manager.vault.backup(&path) {
                        Ok(()) => manager.notice("Encrypted backup saved."),
                        Err(err) => manager.error = Some(err.to_string()),
                    }
                }
            }
            Transfer::Restore => {
                if let Some(path) = dialog.set_title("Restore encrypted passwords").pick_file() {
                    manager.switch(Panel::Restore(path));
                }
            }
        }
    }
}

fn field(ui: &mut Ui, label: &str, value: &mut String, secret: bool) -> egui::Response {
    ui.label(RichText::new(label).strong());
    let edit = TextEdit::singleline(value)
        .id_salt(label)
        .desired_width(f32::INFINITY)
        .margin(egui::Margin::symmetric(9, 7))
        .password(secret);

    input(ui, edit)
}

fn input(ui: &mut Ui, edit: TextEdit<'_>) -> egui::Response {
    let mut output = edit.show(ui);
    output.state.clear_undoer();
    let hit = output.response.response;
    let color = if hit.has_focus() {
        BLUE
    } else {
        Color32::from_rgb(171, 186, 207)
    };
    ui.painter()
        .rect_stroke(hit.rect, 7., (1., color), egui::StrokeKind::Inside);

    hit
}

fn enter(ui: &Ui, response: &egui::Response) -> bool {
    response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
}

fn primary(ui: &mut Ui, label: &str) -> bool {
    let text = RichText::new(label).color(Color32::WHITE).strong();

    ui.add(Button::new(text).fill(BLUE).corner_radius(16.))
        .clicked()
}

fn button(ui: &mut Ui, label: &str) -> bool {
    ui.add(Button::new(label).stroke((1., BLUE)).corner_radius(16.))
        .clicked()
}

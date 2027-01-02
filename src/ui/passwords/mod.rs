mod manager;
mod site;

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use anyhow::Result;
use arboard::Clipboard;
#[cfg(target_os = "macos")]
use arboard::SetExtApple;
#[cfg(target_os = "linux")]
use arboard::SetExtLinux;
#[cfg(windows)]
use arboard::SetExtWindows;
use eframe::egui::{
    self, Button, Color32, Context, Frame, Key, RichText, ScrollArea, TextEdit, Ui, vec2,
};
use manager::{Action, Manager, Panel};
use rfd::FileDialog;
pub(super) use site::LoginForm;
use zeroize::Zeroizing;

use super::{
    icons::{self, Icon},
    settings::{SettingsText, task::Task},
};
use crate::{
    history::History,
    passwords::{Vault, check_new_key, primary_password_hint},
    profile::{AutoLock, PasswordSettings, Preferences, Store},
    ui::theme::{PRIMARY, palette},
};

const CLEAR_AFTER: Duration = Duration::from_secs(30);

pub(super) struct PasswordUi {
    path: PathBuf,
    private: bool,
    remember: bool,
    key: Zeroizing<String>,
    repeat: Zeroizing<String>,
    error: Option<String>,
    opening: Option<Task<Manager>>,
    manager: Option<Manager>,
    prompt: Option<site::Prompt>,
    protect_typing: bool,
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
        #[cfg(unix)]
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
    pub(super) fn new(
        ctx: &Context,
        path: PathBuf,
        private: bool,
        settings: PasswordSettings,
    ) -> Self {
        let remember = !private && settings.auto_lock == AutoLock::Never;
        let opening = (remember && path.is_file()).then(|| {
            let path = path.clone();
            Task::start(ctx, move || Manager::new(Vault::unlock_remembered(&path)?))
        });

        Self {
            path,
            private,
            remember,
            key: Zeroizing::default(),
            repeat: Zeroizing::default(),
            error: None,
            opening,
            manager: None,
            prompt: None,
            protect_typing: false,
        }
    }

    pub(super) fn lock(&mut self) {
        self.manager = None;
        self.prompt = None;
        self.clear_unlock_form();
    }

    fn clear_unlock_form(&mut self) {
        self.opening = None;
        self.key = Zeroizing::default();
        self.repeat = Zeroizing::default();
        self.error = None;
    }

    pub(super) fn tick(&mut self, ctx: &Context, visible: bool, settings: PasswordSettings) {
        let visible = visible || self.unlocking_site();
        self.remember = !self.private && settings.auto_lock == AutoLock::Never;

        if let Some(task) = &self.opening {
            let Some(result) = task.poll() else {
                return;
            };

            self.opening = None;
            match result {
                Ok(manager) => {
                    self.protect_typing = false;
                    self.manager = Some(manager);
                }
                Err(err) if matches!(err.downcast_ref(), Some(keyring_core::Error::NoEntry)) => {}
                Err(err) => self.error = Some(err.to_string()),
            }
        }

        let Some(manager) = &mut self.manager else {
            if !visible && (!self.key.is_empty() || !self.repeat.is_empty()) {
                self.clear_unlock_form();
            }

            return;
        };

        if !visible || !ctx.input(|i| i.raw.focused) {
            manager.reveal = false;
        }

        if settings.auto_lock == AutoLock::Idle {
            let timeout = Duration::from_secs(u64::from(settings.idle_minutes.max(1)) * 60);
            let remaining = timeout.saturating_sub(manager.activity.elapsed());
            if remaining.is_zero() {
                self.lock();

                return;
            }

            ctx.request_repaint_after(remaining);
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

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        prefs: &mut Store<Preferences>,
        history: &mut History,
    ) -> Option<String> {
        ui.spacing_mut().item_spacing.y = 9.;
        ui.spacing_mut().button_padding = vec2(12., 6.);
        ui.spacing_mut().interact_size.y = 28.;
        ui.visuals_mut().override_text_color = Some(palette(ui).ink);
        ui.visuals_mut().text_edit_bg_color = Some(palette(ui).surface);
        ui.visuals_mut().hyperlink_color = palette(ui).blue;
        ui.visuals_mut().widgets.inactive.weak_bg_fill = palette(ui).surface;
        ui.visuals_mut().widgets.inactive.bg_stroke = (1., palette(ui).line).into();

        let Some(manager) = &mut self.manager else {
            self.unlock_page(ui);

            return None;
        };

        if ui.input(|i| i.focused && !i.events.is_empty()) {
            manager.activity = Instant::now();
        }

        if !self.private
            && let Err(err) = manager.refresh_titles(history)
        {
            manager.error = Some(err.to_string());
        }

        match manager.show(ui, prefs, self.private)? {
            Action::Open(url) => Some(url),
            Action::Lock => {
                let failed = !self.private
                    && prefs.data.passwords.auto_lock == AutoLock::Never
                    && manager.vault.forget().is_err();
                self.lock();

                if failed {
                    let mut next = prefs.data.clone();
                    next.passwords.auto_lock = AutoLock::Session;
                    self.error = Some(if prefs.save(next).is_ok() {
                        "Automatic unlock is off. Could not remove the key from the system keyring."
                            .into()
                    } else {
                        "Locked for now. Janua may unlock automatically on restart.".into()
                    });
                }

                None
            }
        }
    }

    fn unlock_page(&mut self, ui: &mut Ui) {
        let create = !self.path.exists();
        let width = (ui.available_width() - 64.).clamp(210., 364.);
        let top = (ui.available_height() * 0.14).clamp(12., 110.);

        ScrollArea::vertical().show(ui, |ui| {
            ui.add_space(top);
            ui.vertical_centered(|ui| {
                Frame::new()
                    .fill(palette(ui).surface)
                    .stroke((1., palette(ui).line))
                    .corner_radius(12.)
                    .inner_margin(22)
                    .show(ui, |ui| {
                        ui.set_width(width);
                        let (icon, _) =
                            ui.allocate_exact_size(vec2(44., 44.), egui::Sense::hover());
                        ui.painter()
                            .circle_filled(icon.center(), 22., palette(ui).selected);
                        icons::draw(
                            ui.painter(),
                            icon.center(),
                            Icon::Key,
                            palette(ui).blue,
                            1.24,
                        );
                        ui.searchable_label(RichText::new("Passwords").size(22.).strong());
                        self.unlock_form(ui, create, false);
                    });
            });
        });
    }

    fn unlock_form(&mut self, ui: &mut Ui, create: bool, focus: bool) {
        if self.opening.is_some() {
            ui.spinner();
            ui.searchable_label("Opening passwords…");
            return;
        }

        let description = if create {
            "Create a primary password to protect logins on this device. If you forget it, Janua cannot recover them."
        } else if self.remember {
            "Enter your primary password to resume automatic unlock on this device."
        } else {
            "Enter your primary password to unlock saved logins on this device."
        };
        ui.searchable_label(RichText::new(description).color(palette(ui).muted));
        ui.add_space(4.);

        let key = field(ui, "Primary password", &mut self.key, true);
        if focus {
            key.request_focus();
        }

        if key.changed() {
            self.error = None;
        }

        let mut submit = enter(ui, &key);
        if create {
            let repeat = field(ui, "Confirm primary password", &mut self.repeat, true);
            if repeat.changed() {
                self.error = None;
            }

            if submit {
                repeat.request_focus();
            }

            submit = enter(ui, &repeat);
        }

        if let Some(error) = &self.error {
            ui.searchable_label(RichText::new(error).color(ui.visuals().error_fg_color));
        } else if create {
            ui.searchable_label(
                RichText::new(primary_password_hint())
                    .color(palette(ui).muted)
                    .size(12.),
            );
        }

        let label = if create {
            "Create password vault"
        } else {
            "Unlock"
        };
        if primary(ui, label) || submit {
            if create && let Err(err) = check_new_key(&self.key) {
                self.error = Some(err.to_string());
            } else if create && self.key != self.repeat {
                self.error = Some("The passwords don't match.".into());
            } else {
                self.open(ui.ctx(), create);
            }
        }
    }

    fn open(&mut self, ctx: &Context, create: bool) {
        let path = self.path.clone();
        let key = std::mem::take(&mut self.key);
        self.repeat = Zeroizing::default();
        self.error = None;

        let remember = self.remember;
        self.opening = Some(Task::start(ctx, move || {
            let vault = if create {
                Vault::create(&path, &key)?
            } else {
                Vault::unlock(&path, &key)?
            };
            let mut manager = Manager::new(vault)?;
            if remember && manager.vault.remember(&key).is_err() {
                manager.error =
                    Some("Unlocked for this session. Could not save the unlock key.".into());
            }

            Ok(manager)
        }));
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
    ui.searchable_label(RichText::new(label).strong());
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
        palette(ui).blue
    } else {
        palette(ui).line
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

    ui.add(
        Button::new(ui.searchable_text(text))
            .fill(PRIMARY)
            .corner_radius(16.),
    )
    .clicked()
}

fn button(ui: &mut Ui, label: &str) -> bool {
    ui.add(
        Button::new(ui.searchable_text(label))
            .stroke((1., palette(ui).blue))
            .corner_radius(16.),
    )
    .clicked()
}

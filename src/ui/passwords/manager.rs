use std::{cmp::Reverse, path::PathBuf, time::Instant};

use anyhow::{Result, ensure};
use chrono::{DateTime, Local};
use eframe::egui::{
    self, Align, Align2, Color32, ComboBox, CursorIcon, FontId, Frame, Layout, RichText,
    ScrollArea, Sense, TextEdit, Ui, UiBuilder, vec2,
};
use zeroize::Zeroizing;

use super::{BLUE, Copied, INK, Icon, LINE, MUTED, Transfer, button, field, icons, input, primary};
use crate::passwords::{Entry, Login, Vault, generate, primary_password_hint};

#[derive(Clone, Copy, Default, PartialEq)]
enum Sort {
    #[default]
    Name,
    ReverseName,
    Used,
    Modified,
    Created,
}

impl Sort {
    fn label(self) -> &'static str {
        match self {
            Self::Name => "Name (A–Z)",
            Self::ReverseName => "Name (Z–A)",
            Self::Used => "Last used",
            Self::Modified => "Last modified",
            Self::Created => "Date created",
        }
    }
}

pub(super) enum Panel {
    Details,
    Edit(Option<i64>),
    Remove,
    ChangeKey,
    Restore(PathBuf),
}

pub(super) struct Manager {
    pub(super) vault: Vault,
    pub(super) transfer: Option<Transfer>,
    pub(super) copied: Option<Copied>,
    pub(super) reveal: bool,
    pub(super) error: Option<String>,
    message: Option<(Instant, String)>,
    pub(super) logins: Vec<Login>,
    filtered: Vec<usize>,
    sort: Sort,
    query: String,
    selected: Option<usize>,
    entry: Entry,
    panel: Panel,
    narrow_details: bool,
    current: Zeroizing<String>,
    new_key: Zeroizing<String>,
    confirm: Zeroizing<String>,
}

impl Manager {
    pub(super) fn new(vault: Vault) -> Result<Self> {
        let mut manager = Self {
            vault,
            transfer: None,
            copied: None,
            reveal: false,
            error: None,
            message: None,
            logins: Vec::new(),
            filtered: Vec::new(),
            sort: Sort::Name,
            query: String::new(),
            selected: None,
            entry: Entry::default(),
            panel: Panel::Details,
            narrow_details: false,
            current: Zeroizing::default(),
            new_key: Zeroizing::default(),
            confirm: Zeroizing::default(),
        };
        manager.reload(None)?;

        Ok(manager)
    }

    pub(super) fn switch(&mut self, panel: Panel) {
        self.panel = panel;
        self.reveal = false;
        self.message = None;
        self.error = None;
        self.current = Zeroizing::default();
        self.new_key = Zeroizing::default();
        self.confirm = Zeroizing::default();
    }

    pub(super) fn notice(&mut self, text: impl Into<String>) {
        self.error = None;
        self.message = Some((Instant::now(), text.into()));
    }

    fn copy_password(&mut self) -> Result<()> {
        self.copied = None;
        self.copied = Some(Copied::new(self.entry.password.clone())?);
        self.notice("Password copied. Clipboard clears in 30 seconds.");

        Ok(())
    }

    fn reload(&mut self, select: Option<i64>) -> Result<()> {
        self.logins = self.vault.list()?;
        self.selected = None;
        self.entry = Entry::default();
        self.switch(Panel::Details);
        self.filter();
        let index = self
            .filtered
            .iter()
            .copied()
            .find(|&i| Some(self.logins[i].id) == select)
            .or_else(|| self.filtered.first().copied());

        self.select(index)
    }

    pub(super) fn mark_used(&mut self, id: i64) -> Result<()> {
        self.vault.mark_used(id)?;
        if let Some(login) = self.logins.iter_mut().find(|login| login.id == id) {
            login.last_used = Some(Local::now().timestamp());
        }

        if self.sort == Sort::Used {
            self.filter();
        }

        Ok(())
    }

    pub(super) fn refresh_site_login(&mut self, id: i64) -> Result<()> {
        if matches!(self.panel, Panel::Details) {
            self.query.clear();

            return self.reload(Some(id));
        }

        // Keep any open editor and its selection intact.
        let selected = self.selected.map(|i| self.logins[i].id);
        self.logins = self.vault.list()?;
        self.selected = self
            .logins
            .iter()
            .position(|login| Some(login.id) == selected);
        self.filter();

        Ok(())
    }

    fn select(&mut self, index: Option<usize>) -> Result<()> {
        let entry = match index {
            Some(i) => self.vault.entry(self.logins[i].id)?,
            None => Entry::default(),
        };
        self.entry = entry;
        self.selected = index;
        self.switch(Panel::Details);

        Ok(())
    }

    fn filter(&mut self) {
        let query = self.query.trim().to_lowercase();
        self.filtered = self
            .logins
            .iter()
            .enumerate()
            .filter_map(|(i, login)| {
                let matches = query.is_empty()
                    || [&login.name, &login.username, &login.origin]
                        .iter()
                        .any(|s| s.to_lowercase().contains(&query));

                matches.then_some(i)
            })
            .collect();

        let logins = &self.logins;
        match self.sort {
            Sort::Name | Sort::ReverseName => {
                self.filtered.sort_by_cached_key(|&i| {
                    (
                        logins[i].title().to_lowercase(),
                        logins[i].username.to_lowercase(),
                    )
                });
                if self.sort == Sort::ReverseName {
                    self.filtered.reverse();
                }
            }
            Sort::Used => self.filtered.sort_by_key(|&i| Reverse(logins[i].last_used)),
            Sort::Modified => self.filtered.sort_by_key(|&i| Reverse(logins[i].modified)),
            Sort::Created => self.filtered.sort_by_key(|&i| Reverse(logins[i].created)),
        }
    }

    pub(super) fn header(&mut self, ui: &mut Ui) -> bool {
        let mut lock = false;
        Frame::new()
            .inner_margin(egui::Margin::symmetric(16, 10))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Passwords").size(20.).strong());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        lock = button(ui, "Lock");
                        let browsing = matches!(self.panel, Panel::Details);
                        ui.add_enabled_ui(browsing, |ui| {
                            ui.menu_button("More", |ui| {
                                if ui.button("Change primary password").clicked() {
                                    self.switch(Panel::ChangeKey);
                                    ui.close();
                                }
                                if ui.button("Back up passwords…").clicked() {
                                    self.transfer = Some(Transfer::Backup);
                                    ui.close();
                                }
                                if ui.button("Restore from backup…").clicked() {
                                    self.transfer = Some(Transfer::Restore);
                                    ui.close();
                                }
                            });
                        });
                    });
                });
            });

        lock
    }

    pub(super) fn show(&mut self, ui: &mut Ui) -> Option<String> {
        let area = ui.available_rect_before_wrap();
        let narrow = area.width() < 620.;
        let list_only = narrow && !self.narrow_details && matches!(self.panel, Panel::Details);
        let split = area.left() + (area.width() * 0.34).clamp(264., 332.);
        ui.painter().hline(area.x_range(), area.top(), (1., LINE));

        if !narrow || list_only {
            let rect = if narrow { area } else { area.with_max_x(split) };
            ui.painter()
                .rect_filled(rect.shrink(1.), 0., Color32::WHITE);
            ui.painter().vline(rect.right(), rect.y_range(), (1., LINE));
            let mut list = ui.new_child(
                UiBuilder::new()
                    .id_salt("accounts")
                    .max_rect(rect.shrink(10.)),
            );
            if !matches!(self.panel, Panel::Details) {
                list.disable();
            }
            if let Err(err) = self.list(&mut list, list_only) {
                self.error = Some(err.to_string());
            }
        }
        if list_only {
            return None;
        }

        let rect = if narrow { area } else { area.with_min_x(split) };
        let inset = if rect.width() < 450. { 14. } else { 30. };
        let mut detail = ui.new_child(
            UiBuilder::new()
                .id_salt("password_detail")
                .max_rect(rect.shrink2(vec2(inset, 12.))),
        );
        let mut url = None;
        ScrollArea::vertical()
            .id_salt((self.selected, std::mem::discriminant(&self.panel)))
            .show(&mut detail, |ui| {
                ui.set_max_width(ui.available_width().min(600.));
                if narrow
                    && matches!(self.panel, Panel::Details)
                    && ui.link("‹  All passwords").clicked()
                {
                    self.narrow_details = false;
                    self.reveal = false;
                }

                let result = match self.panel {
                    Panel::Details => self.details(ui, &mut url),
                    Panel::Edit(id) => self.edit(ui, id),
                    Panel::Remove => self.remove(ui),
                    Panel::ChangeKey | Panel::Restore(_) => self.keys(ui),
                };
                if let Err(err) = result {
                    self.error = Some(err.to_string());
                }
                self.status(ui);
            });

        url
    }

    fn status(&self, ui: &mut Ui) {
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        } else if matches!(self.panel, Panel::ChangeKey) {
            ui.colored_label(MUTED, primary_password_hint());
        } else if let Some((when, message)) = &self.message {
            let duration = std::time::Duration::from_secs(4).saturating_sub(when.elapsed());
            if !duration.is_zero() {
                ui.ctx().request_repaint_after(duration);
                ui.colored_label(BLUE, message);
            }
        }
    }

    fn list(&mut self, ui: &mut Ui, list_only: bool) -> Result<()> {
        let mut changed = false;
        ui.horizontal(|ui| {
            let width = ui.available_width() - 40. - ui.spacing().item_spacing.x;
            let edit = TextEdit::singleline(&mut self.query)
                .hint_text("Search passwords")
                .desired_width(width)
                .margin(egui::Margin {
                    left: 30,
                    right: 9,
                    top: 8,
                    bottom: 8,
                });
            let search = input(ui, edit);
            icons::draw(
                ui.painter(),
                search.rect.left_center() + vec2(15., 0.),
                Icon::Search,
                MUTED,
                0.74,
            );
            changed = search.changed();

            if ui
                .add(
                    egui::Button::new(RichText::new("+").size(16.).color(BLUE))
                        .min_size(vec2(40., 29.))
                        .corner_radius(18.)
                        .stroke((1., BLUE)),
                )
                .on_hover_text("Add a password")
                .clicked()
            {
                self.entry = Entry::default();
                self.switch(Panel::Edit(None));
                self.narrow_details = true;
            }
        });

        let old_sort = self.sort;
        ui.horizontal(|ui| {
            ui.label(RichText::new("Sort by").color(MUTED).size(12.));
            ComboBox::from_id_salt("sort_logins")
                .selected_text(self.sort.label())
                .width(110.)
                .show_ui(ui, |ui| {
                    for sort in [
                        Sort::Name,
                        Sort::ReverseName,
                        Sort::Used,
                        Sort::Modified,
                        Sort::Created,
                    ] {
                        ui.selectable_value(&mut self.sort, sort, sort.label());
                    }
                });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let count = self.filtered.len();
                let label = if ui.available_width() < 97. {
                    "total"
                } else if count == 1 {
                    "password"
                } else {
                    "passwords"
                };
                ui.label(
                    RichText::new(format!("{count} {label}"))
                        .color(MUTED)
                        .size(12.),
                );
            });
        });
        if changed || old_sort != self.sort {
            self.filter();
            if self.selected.is_none_or(|i| !self.filtered.contains(&i)) {
                self.select(self.filtered.first().copied())?;
            }
        }

        ui.separator();
        if list_only {
            self.status(ui);
        }

        if self.filtered.is_empty() {
            ui.weak(if self.logins.is_empty() {
                "No saved passwords yet."
            } else {
                "No matching passwords."
            });
        }
        let mut clicked = None;
        ui.spacing_mut().item_spacing.y = 2.;
        let mut scroll = ScrollArea::vertical().auto_shrink([false, false]);
        if changed || old_sort != self.sort {
            scroll = scroll.vertical_scroll_offset(0.);
        }

        scroll.show_rows(ui, 52., self.filtered.len(), |ui, rows| {
            for &i in &self.filtered[rows] {
                let selected = self.selected == Some(i) && !matches!(self.panel, Panel::Edit(None));
                if row(ui, &self.logins[i], selected) {
                    clicked = Some(i);
                }
            }
        });
        if let Some(i) = clicked {
            self.select(Some(i))?;
            self.narrow_details = true;
        }

        Ok(())
    }

    fn details(&mut self, ui: &mut Ui, url: &mut Option<String>) -> Result<()> {
        let Some(index) = self.selected else {
            ui.add_space(24.);
            if self.logins.is_empty() {
                ui.heading("Save your first password");
                ui.label("Use + to add a website or application, or restore an encrypted backup from More.");
            } else {
                ui.heading("No matches");
                ui.label("Try another name, website or username.");
            }

            return Ok(());
        };

        let login = &self.logins[index];
        let id = login.id;
        ui.add_space(10.);
        let (edit, remove) = ui
            .horizontal_wrapped(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(24., 30.), Sense::hover());
                let icon = if login.origin.is_empty() {
                    Icon::Key
                } else {
                    Icon::Globe
                };
                icons::draw(ui.painter(), rect.center(), icon, BLUE, 1.18);
                ui.label(RichText::new(login.title()).strong().size(20.));
                align_action(ui, 330.);

                (button(ui, "Edit"), button(ui, "Remove"))
            })
            .inner;
        if edit {
            self.switch(Panel::Edit(Some(id)));
            return Ok(());
        }
        if remove {
            self.switch(Panel::Remove);
            return Ok(());
        }

        if !login.origin.is_empty() {
            caption(ui, "Website address");
            if ui.link(&login.origin).clicked() {
                *url = Some(login.origin.clone());
            }
        }

        caption(ui, "Username");
        let copied_name = ui
            .horizontal_wrapped(|ui| {
                if login.username.is_empty() {
                    ui.weak("(no username)");
                    return false;
                }

                ui.label(RichText::new(&login.username).size(15.));
                align_action(ui, 246.);

                button(ui, "Copy")
            })
            .inner;
        if copied_name {
            ui.ctx().copy_text(login.username.clone());
            self.notice("Username copied.");
        }

        caption(ui, "Password");
        let copy = ui
            .horizontal_wrapped(|ui| {
                let password = if self.reveal {
                    self.entry.password.as_str()
                } else {
                    "••••••••"
                };
                ui.add(
                    egui::Label::new(RichText::new(password).monospace().size(16.))
                        .selectable(false)
                        .wrap(),
                );
                align_action(ui, 210.);
                eye(ui, &mut self.reveal);

                button(ui, "Copy")
            })
            .inner;
        if copy {
            self.copy_password()?;
            self.mark_used(id)?;
        }

        if !self.entry.notes.is_empty() {
            caption(ui, "Notes");
            ui.label(self.entry.notes.as_str());
        }

        ui.add_space(22.);
        timeline(ui, &self.logins[index]);

        Ok(())
    }

    fn edit(&mut self, ui: &mut Ui, id: Option<i64>) -> Result<()> {
        ui.heading(if id.is_some() {
            "Edit password"
        } else {
            "Add a password"
        });
        ui.label(RichText::new("Enter a website, an application name, or both.").color(MUTED));

        field(ui, "Website address", &mut self.entry.origin, false);
        ui.label(
            RichText::new("Only the scheme, host and port are saved.")
                .color(MUTED)
                .size(12.),
        );
        field(ui, "Name", &mut self.entry.name, false);
        field(ui, "Username", &mut self.entry.username, false);
        password_field(ui, &mut self.entry.password, self.reveal);

        let copy = ui
            .horizontal_wrapped(|ui| {
                eye(ui, &mut self.reveal);
                if button(ui, "Generate password") {
                    self.entry.password = generate();
                    self.notice("Generated a 24-character password.");
                }

                !self.entry.password.is_empty() && button(ui, "Copy")
            })
            .inner;
        if copy {
            self.copy_password()?;
        }

        ui.strong("Notes");
        let notes = TextEdit::multiline(&mut *self.entry.notes)
            .desired_width(f32::INFINITY)
            .desired_rows(3)
            .margin(egui::Margin::symmetric(9, 7));
        input(ui, notes);

        let (save, cancel) = actions(ui, "Save");
        if save {
            let saved_id = self.vault.save(id, &self.entry)?;
            self.query.clear();
            self.reload(Some(saved_id))?;
            self.notice("Password saved.");
        } else if cancel {
            self.select(self.selected)?;
            self.narrow_details = id.is_some();
        }

        Ok(())
    }

    fn remove(&mut self, ui: &mut Ui) -> Result<()> {
        let login = &self.logins[self.selected.unwrap()];
        ui.heading("Remove this password?");
        ui.label(login.title());
        ui.label(&login.username);
        ui.label("This permanently removes the saved login from this device.");

        let (remove, cancel) = actions(ui, "Remove");
        if remove {
            self.vault.remove(login.id)?;
            self.reload(None)?;
            self.narrow_details = false;
            self.notice("Password removed.");
        } else if cancel {
            self.switch(Panel::Details);
        }

        Ok(())
    }

    fn keys(&mut self, ui: &mut Ui) -> Result<()> {
        let label = if let Panel::Restore(path) = &self.panel {
            ui.heading("Restore passwords");
            ui.label(path.display().to_string());
            ui.label("Add missing accounts. Existing accounts keep their current passwords.");
            field(ui, "Backup's primary password", &mut self.current, true);

            "Restore"
        } else {
            ui.heading("Change primary password");
            ui.label("Existing backups keep their original password.");
            let current = field(ui, "Current primary password", &mut self.current, true);
            let new = field(ui, "New primary password", &mut self.new_key, true);
            let confirm = field(ui, "Confirm new password", &mut self.confirm, true);

            if current.changed() || new.changed() || confirm.changed() {
                self.error = None;
            }

            "Change password"
        };
        let (save, cancel) = actions(ui, label);
        if cancel {
            self.switch(Panel::Details);
        } else if save {
            if let Panel::Restore(path) = &self.panel {
                let count = self.vault.restore(path, &self.current)?;
                self.query.clear();
                self.reload(None)?;
                self.notice(format!("Restored {count} saved logins."));
            } else {
                ensure!(self.new_key == self.confirm, "The passwords don't match.");
                self.vault.change_key(&self.current, &self.new_key)?;
                self.switch(Panel::Details);
                self.notice("Primary password changed.");
            }
        }

        Ok(())
    }
}

fn caption(ui: &mut Ui, label: &str) {
    ui.add_space(21.);
    ui.label(RichText::new(label).size(14.).color(INK));
}

fn align_action(ui: &mut Ui, offset: f32) {
    if ui.max_rect().width() >= 482. {
        ui.add_space((ui.max_rect().left() + offset - ui.cursor().left()).max(0.));
    }
}

fn password_field(ui: &mut Ui, value: &mut String, reveal: bool) {
    if !reveal {
        field(ui, "Password", value, true);
        return;
    }

    // Keep the password input's clipboard and IME behavior while showing its text.
    let mut layout = |ui: &Ui, buf: &dyn egui::TextBuffer, _: f32| {
        ui.painter()
            .layout_no_wrap(buf.as_str().to_owned(), FontId::monospace(14.), INK)
    };

    ui.strong("Password");
    let edit = TextEdit::singleline(value)
        .id_salt("Password")
        .desired_width(f32::INFINITY)
        .margin(egui::Margin::symmetric(9, 7))
        .password(true)
        .layouter(&mut layout);
    input(ui, edit);
}

pub(super) fn eye(ui: &mut Ui, revealed: &mut bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(28., 28.), Sense::hover());
    let hint = if *revealed {
        "Hide password"
    } else {
        "Show password"
    };
    if icons::button(ui, rect, Icon::Eye(*revealed), hint, true).clicked() {
        *revealed = !*revealed;
    }
}

fn actions(ui: &mut Ui, action: &str) -> (bool, bool) {
    ui.add_space(10.);

    ui.horizontal(|ui| (primary(ui, action), button(ui, "Cancel")))
        .inner
}

fn timeline(ui: &mut Ui, login: &Login) {
    let mut dates = vec![("Created", login.created)];
    if login.modified != login.created {
        dates.push(("Modified", login.modified));
    }
    if let Some(used) = login.last_used {
        dates.push(("Last used", used));
    }
    dates.sort_by_key(|&(_, time)| time);

    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 62.), Sense::hover());
    let y = rect.top() + 5.;
    let p = ui.painter();
    p.hline(rect.x_range(), y, (1.5, LINE));
    for (i, &(label, time)) in dates.iter().enumerate() {
        let Some(date) = DateTime::from_timestamp(time, 0) else {
            continue;
        };

        let x = rect.left() + rect.width() * (i as f32 + 0.5) / dates.len() as f32;
        let dot = egui::pos2(x, y);
        let text = date.with_timezone(&Local).format("%b %-d, %Y").to_string();
        p.circle(dot, 4.5, Color32::WHITE, (1.5, BLUE));
        p.text(
            dot + vec2(0., 14.),
            Align2::CENTER_TOP,
            text,
            FontId::proportional(12.),
            INK,
        );
        p.text(
            dot + vec2(0., 31.),
            Align2::CENTER_TOP,
            label,
            FontId::proportional(12.),
            MUTED,
        );
    }
}

fn row(ui: &mut Ui, login: &Login, selected: bool) -> bool {
    let (rect, hit) = ui.allocate_exact_size(vec2(ui.available_width(), 52.), Sense::click());
    if selected || hit.hovered() {
        let color = if selected {
            Color32::from_rgb(220, 234, 252)
        } else {
            Color32::from_rgb(240, 245, 251)
        };
        ui.painter().rect_filled(rect, 7., color);
    }
    let icon = if login.origin.is_empty() {
        Icon::Key
    } else {
        Icon::Globe
    };
    icons::draw(
        ui.painter(),
        rect.left_center() + vec2(17., 0.),
        icon,
        BLUE,
        0.9,
    );
    let text = ui.painter().with_clip_rect(rect.shrink(4.));
    let user = if login.username.is_empty() {
        "(no username)"
    } else {
        &login.username
    };
    for (label, offset, size, color) in [(login.title(), -9., 14., INK), (user, 9., 12., MUTED)] {
        text.text(
            rect.left_center() + vec2(35., offset),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(size),
            color,
        );
    }

    hit.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

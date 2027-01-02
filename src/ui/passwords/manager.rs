use std::{cmp::Reverse, collections::HashMap, path::PathBuf, time::Instant};

use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Local};
use eframe::egui::{
    self, Align, Align2, ComboBox, CursorIcon, FontId, Frame, Layout, RichText, ScrollArea, Sense,
    TextEdit, Ui, UiBuilder, vec2,
};
use zeroize::Zeroizing;

use super::{Copied, Icon, SettingsText, Transfer, button, enter, field, icons, input, primary};
use crate::{
    history::History,
    passwords::{Entry, Login, Vault, generate, primary_password_hint},
    profile::{AutoLock, PasswordSettings, Preferences, Store},
    ui::{chrome::caption_at_size, theme::palette},
};

const ROW_HEIGHT: f32 = 62.;

#[derive(Clone, Copy, PartialEq)]
enum SearchScope {
    Website,
    Username,
    Both,
}

impl SearchScope {
    fn label(self) -> &'static str {
        match self {
            Self::Website => "Website",
            Self::Username => "Username",
            Self::Both => "Both",
        }
    }

    fn matches(self, login: &Login, query: &str) -> bool {
        let contains = |text: &str| text.to_lowercase().contains(query);
        let website = || contains(login.title()) || contains(&login.origin);

        match self {
            Self::Website => website(),
            Self::Username => contains(&login.username),
            Self::Both => website() || contains(&login.username),
        }
    }
}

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

pub(super) enum Action {
    Lock,
    Open(String),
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
    pub(super) activity: Instant,
    pub(super) transfer: Option<Transfer>,
    pub(super) copied: Option<Copied>,
    pub(super) reveal: bool,
    pub(super) error: Option<String>,
    message: Option<(Instant, String)>,
    pub(super) logins: Vec<Login>,
    title_revision: Option<u64>,
    filtered: Vec<usize>,
    sort: Sort,
    scope: SearchScope,
    query: String,
    selected: Option<usize>,
    entry: Entry,
    panel: Panel,
    pending_auto_lock: Option<PasswordSettings>,
    narrow_details: bool,
    current: Zeroizing<String>,
    new_key: Zeroizing<String>,
    confirm: Zeroizing<String>,
}

impl Manager {
    pub(super) fn new(vault: Vault) -> Result<Self> {
        let mut manager = Self {
            vault,
            activity: Instant::now(),
            transfer: None,
            copied: None,
            reveal: false,
            error: None,
            message: None,
            logins: Vec::new(),
            title_revision: None,
            filtered: Vec::new(),
            sort: Sort::Name,
            scope: SearchScope::Website,
            query: String::new(),
            selected: None,
            entry: Entry::default(),
            panel: Panel::Details,
            pending_auto_lock: None,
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
        self.pending_auto_lock = None;
        self.reveal = false;
        self.message = None;
        self.error = None;
        self.current = Zeroizing::default();
        self.new_key = Zeroizing::default();
        self.confirm = Zeroizing::default();
    }

    fn browsing(&self) -> bool {
        matches!(self.panel, Panel::Details) && self.pending_auto_lock.is_none()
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
        self.title_revision = None;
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
        if self.browsing() {
            self.query.clear();

            return self.reload(Some(id));
        }

        // Keep any open editor and its selection intact.
        let selected = self.selected.map(|i| self.logins[i].id);
        self.logins = self.vault.list()?;
        self.title_revision = None;
        self.selected = self
            .logins
            .iter()
            .position(|login| Some(login.id) == selected);
        self.filter();

        Ok(())
    }

    pub(super) fn refresh_titles(&mut self, history: &mut History) -> Result<()> {
        if !self.browsing() || self.title_revision == Some(history.revision()) {
            return Ok(());
        }

        let mut titles = HashMap::new();
        let mut changed = false;
        for login in &mut self.logins {
            if login.name.is_empty() && !login.origin.is_empty() {
                let title = titles
                    .entry(&login.origin)
                    .or_insert_with(|| history.site_title(&login.origin).unwrap_or_default());
                if login.page_title != *title {
                    login.page_title.clone_from(title);
                    changed = true;
                }
            }
        }

        self.title_revision = Some(history.revision());
        if changed {
            self.filter();
            self.select_match()?;
        }

        Ok(())
    }

    fn select_match(&mut self) -> Result<()> {
        if self.selected.is_none_or(|i| !self.filtered.contains(&i)) {
            self.select(self.filtered.first().copied())?;
        }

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
                (query.is_empty() || self.scope.matches(login, &query)).then_some(i)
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

    fn toolbar(&mut self, ui: &mut Ui) -> bool {
        ui.horizontal_wrapped(|ui| {
            if ui.available_width() < 320. {
                ui.spacing_mut().button_padding.x = 6.;
            }

            let lock = button(ui, "Lock");
            if !self.browsing() {
                ui.disable();
            }

            if button(ui, "Change primary password") {
                self.switch(Panel::ChangeKey);
            }

            if ui.available_size_before_wrap().x < 312. {
                ui.end_row();
            }

            if button(ui, "Back up passwords…") {
                self.transfer = Some(Transfer::Backup);
            }
            if button(ui, "Restore from backup…") {
                self.transfer = Some(Transfer::Restore);
            }

            lock
        })
        .inner
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        prefs: &mut Store<Preferences>,
        private: bool,
    ) -> Option<Action> {
        Frame::new()
            .inner_margin(egui::Margin::symmetric(16, 10))
            .show(ui, |ui| {
                ui.searchable_label(RichText::new("Passwords").size(20.).strong());
            });

        let area = ui.available_rect_before_wrap();
        let narrow = area.width() < 620.;
        let list_only = narrow && !self.narrow_details && matches!(self.panel, Panel::Details);
        ui.painter()
            .hline(area.x_range(), area.top(), (1., palette(ui).line));

        let rect = if narrow {
            area
        } else {
            let split = area.left() + (area.width() * 0.34).clamp(264., 332.);
            let rect = area.with_max_x(split);
            ui.painter()
                .rect_filled(rect.shrink(1.), 0., palette(ui).surface);
            ui.painter()
                .vline(rect.right(), rect.y_range(), (1., palette(ui).line));
            let mut list = ui.new_child(
                UiBuilder::new()
                    .id_salt("accounts")
                    .max_rect(rect.shrink(10.)),
            );
            if !self.browsing() {
                list.disable();
            }
            if let Err(err) = self.list(&mut list) {
                self.error = Some(err.to_string());
            }

            area.with_min_x(split)
        };

        let inset = if rect.width() < 450. { 14. } else { 30. };
        let mut detail = ui.new_child(
            UiBuilder::new()
                .id_salt("password_detail")
                .max_rect(rect.shrink2(vec2(inset, 12.))),
        );
        let selected = self.selected.filter(|_| !list_only);

        ScrollArea::vertical()
            .id_salt((list_only, selected, std::mem::discriminant(&self.panel)))
            .show(&mut detail, |ui| {
                ui.set_max_width(ui.available_width().min(600.));
                if self.toolbar(ui) {
                    return Some(Action::Lock);
                }

                let details = matches!(self.panel, Panel::Details);
                if details {
                    ui.add_space(6.);
                    if let Err(err) = self.auto_lock(ui, prefs, private) {
                        self.error = Some(err.to_string());
                    }

                    self.status(ui);
                    if self.pending_auto_lock.is_some() {
                        ui.disable();
                    }
                }

                ui.separator();
                let mut action = None;
                let result = match self.panel {
                    Panel::Details if list_only => self.list(ui),
                    Panel::Details => {
                        if narrow && ui.link(ui.searchable_text("‹  All passwords")).clicked() {
                            self.narrow_details = false;
                            self.reveal = false;
                        }

                        self.details(ui, &mut action)
                    }
                    Panel::Edit(id) => self.edit(ui, id),
                    Panel::Remove => self.remove(ui),
                    Panel::ChangeKey | Panel::Restore(_) => self.keys(
                        ui,
                        !private && prefs.data.passwords.auto_lock == AutoLock::Never,
                    ),
                };
                if let Err(err) = result {
                    self.error = Some(err.to_string());
                }
                if !details {
                    self.status(ui);
                }

                action
            })
            .inner
    }

    fn status(&self, ui: &mut Ui) {
        if let Some(error) = &self.error {
            ui.searchable_label(RichText::new(error).color(ui.visuals().error_fg_color));
        } else if matches!(self.panel, Panel::ChangeKey) {
            ui.searchable_label(RichText::new(primary_password_hint()).color(palette(ui).muted));
        } else if let Some((when, message)) = &self.message {
            let duration = std::time::Duration::from_secs(4).saturating_sub(when.elapsed());
            if !duration.is_zero() {
                ui.ctx().request_repaint_after(duration);
                ui.searchable_label(RichText::new(message).color(palette(ui).blue));
            }
        }
    }

    fn search_bar(&mut self, ui: &mut Ui) -> bool {
        const SCOPE_WIDTH: f32 = 100.;
        const ADD_WIDTH: f32 = 40.;

        ui.spacing_mut().button_padding.x = 8.;
        let width =
            ui.available_width() - SCOPE_WIDTH - ADD_WIDTH - 2. * ui.spacing().item_spacing.x;
        let hint = if width < 144. {
            "Search"
        } else {
            "Search passwords"
        };
        let edit = TextEdit::singleline(&mut self.query)
            .hint_text(hint)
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
            palette(ui).muted,
            0.74,
        );

        let old_scope = self.scope;
        ComboBox::from_id_salt("search_logins_by")
            .selected_text(ui.searchable_text(self.scope.label()))
            .width(SCOPE_WIDTH)
            .show_ui(ui, |ui| {
                for scope in [
                    SearchScope::Website,
                    SearchScope::Username,
                    SearchScope::Both,
                ] {
                    ui.selectable_value(&mut self.scope, scope, scope.label());
                }
            });

        if ui
            .add(
                egui::Button::new(RichText::new("+").size(16.).color(palette(ui).blue))
                    .min_size(vec2(ADD_WIDTH, 29.))
                    .corner_radius(18.)
                    .stroke((1., palette(ui).blue)),
            )
            .on_hover_text("Add a password")
            .clicked()
        {
            self.entry = Entry::default();
            self.switch(Panel::Edit(None));
            self.narrow_details = true;
        }

        search.changed() || self.scope != old_scope
    }

    fn list(&mut self, ui: &mut Ui) -> Result<()> {
        let mut changed = ui.horizontal(|ui| self.search_bar(ui)).inner;
        let old_sort = self.sort;
        ui.horizontal(|ui| {
            ui.searchable_label(RichText::new("Sort by").color(palette(ui).muted).size(12.));
            ComboBox::from_id_salt("sort_logins")
                .selected_text(ui.searchable_text(self.sort.label()))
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

            changed |= self.sort != old_sort;
            if changed {
                self.filter();
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let count = self.filtered.len();
                let label = if ui.available_width() < 97. {
                    "total"
                } else if count == 1 {
                    "password"
                } else {
                    "passwords"
                };
                ui.searchable_label(
                    RichText::new(format!("{count} {label}"))
                        .color(palette(ui).muted)
                        .size(12.),
                );
            });
        });

        if changed {
            self.select_match()?;
        }

        ui.separator();
        if self.filtered.is_empty() {
            ui.searchable_weak(if self.logins.is_empty() {
                "No saved passwords yet."
            } else {
                "No matching passwords."
            });
        }

        let mut clicked = None;
        ui.spacing_mut().item_spacing.y = 2.;
        let mut scroll = ScrollArea::vertical().auto_shrink([false, false]);
        if changed {
            scroll = scroll.vertical_scroll_offset(0.);
        }

        scroll.show_rows(ui, ROW_HEIGHT, self.filtered.len(), |ui, rows| {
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

    fn details(&mut self, ui: &mut Ui, action: &mut Option<Action>) -> Result<()> {
        let Some(index) = self.selected else {
            ui.add_space(24.);
            if self.logins.is_empty() {
                ui.searchable_label(RichText::new("Save your first password").heading());
                ui.searchable_label(
                    "Use + to add a website or application, or restore an encrypted backup.",
                );
            } else {
                ui.searchable_label(RichText::new("No matches").heading());
                ui.searchable_label("Try another name, website or username.");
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
                icons::draw(ui.painter(), rect.center(), icon, palette(ui).blue, 1.18);
                ui.searchable_label(RichText::new(login.title()).strong().size(20.));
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
            if ui.link(ui.searchable_text(&login.origin)).clicked() {
                *action = Some(Action::Open(login.origin.clone()));
            }
        }

        caption(ui, "Username");
        let copied_name = ui
            .horizontal_wrapped(|ui| {
                if login.username.is_empty() {
                    ui.searchable_weak("(no username)");
                    return false;
                }

                ui.searchable_label(RichText::new(&login.username).size(15.));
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
            ui.searchable_label(self.entry.notes.as_str());
        }

        ui.add_space(22.);
        timeline(ui, &self.logins[index]);

        Ok(())
    }

    fn edit(&mut self, ui: &mut Ui, id: Option<i64>) -> Result<()> {
        let title = if id.is_some() {
            "Edit password"
        } else {
            "Add a password"
        };
        ui.searchable_label(RichText::new(title).heading());
        ui.searchable_label(
            RichText::new("Enter a website, an application name, or both.")
                .color(palette(ui).muted),
        );

        field(ui, "Website address", &mut self.entry.origin, false);
        ui.searchable_label(
            RichText::new("Only the scheme, host and port are saved.")
                .color(palette(ui).muted)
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

        ui.searchable_label(RichText::new("Notes").strong());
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
        ui.searchable_label(RichText::new("Remove this password?").heading());
        ui.searchable_label(login.title());
        if login.page_title.is_some() {
            ui.searchable_label(&login.origin);
        }
        ui.searchable_label(&login.username);
        ui.searchable_label("This permanently removes the saved login from this device.");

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

    fn auto_lock(
        &mut self,
        ui: &mut Ui,
        prefs: &mut Store<Preferences>,
        private: bool,
    ) -> Result<()> {
        let previous = self.pending_auto_lock.unwrap_or(prefs.data.passwords);
        let mut settings = previous;
        let spacing = ui.spacing().item_spacing.x;
        let mut options = |ui: &mut Ui| {
            ui.radio_value(
                &mut settings.auto_lock,
                AutoLock::Session,
                ui.searchable_text("When Janua closes"),
            );
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = spacing;
                ui.radio_value(
                    &mut settings.auto_lock,
                    AutoLock::Idle,
                    ui.searchable_text("After"),
                );
                ui.add_enabled(
                    settings.auto_lock == AutoLock::Idle,
                    egui::DragValue::new(&mut settings.idle_minutes).range(1..=u32::MAX),
                );
                ui.searchable_label(if settings.idle_minutes == 1 {
                    "minute of inactivity"
                } else {
                    "minutes of inactivity"
                });
            });

            if private {
                ui.disable();
            }

            ui.radio_value(
                &mut settings.auto_lock,
                AutoLock::Never,
                ui.searchable_text("Never on this device"),
            );
        };

        ui.searchable_label(RichText::new("Auto-lock passwords").heading());
        if ui.available_width() >= 550. {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 24.;
                options(ui);
            });
        } else {
            ui.vertical(options);
        }

        if previous != settings {
            self.switch(Panel::Details);
            self.pending_auto_lock = (settings != prefs.data.passwords).then_some(settings);
        }

        let remembered = prefs.data.passwords.auto_lock == AutoLock::Never;
        let mut submit = false;
        if private {
            ui.searchable_weak("Automatic unlock is unavailable in private windows.");
        } else if settings.auto_lock == AutoLock::Never {
            ui.searchable_label("Anyone using your computer account can access saved logins after Janua restarts. Lock removes the saved key until you unlock again.");
            if !remembered {
                let confirm = field(ui, "Confirm primary password", &mut self.current, true);
                if confirm.changed() {
                    self.error = None;
                }

                submit = enter(ui, &confirm);
            }
        } else if settings.auto_lock == AutoLock::Idle {
            ui.searchable_weak("Using Passwords or a website login prompt restarts the timer.");
        }

        if self.pending_auto_lock.is_none() {
            return Ok(());
        }

        let (save, cancel) = actions(ui, "Save");
        if cancel {
            self.switch(Panel::Details);
        } else if save || submit {
            self.save_auto_lock(prefs, settings)?;
        }

        Ok(())
    }

    fn save_auto_lock(
        &mut self,
        prefs: &mut Store<Preferences>,
        settings: PasswordSettings,
    ) -> Result<()> {
        let remembered = prefs.data.passwords.auto_lock == AutoLock::Never;
        let enable = settings.auto_lock == AutoLock::Never && !remembered;
        if enable {
            self.vault.remember(&self.current)?;
        }

        let mut next = prefs.data.clone();
        next.passwords = settings;
        if let Err(err) = prefs.save(next) {
            if enable {
                self.vault
                    .forget()
                    .context("Could not save settings or remove the new unlock key.")?;
            }

            return Err(err);
        }

        self.activity = Instant::now();
        self.switch(Panel::Details);
        if remembered && settings.auto_lock != AutoLock::Never {
            self.vault.forget().context(
                "Automatic unlock is off. Could not remove the key from the system keyring.",
            )?;
        }

        self.notice("Auto-lock updated.");

        Ok(())
    }

    fn keys(&mut self, ui: &mut Ui, remember: bool) -> Result<()> {
        let label = if let Panel::Restore(path) = &self.panel {
            ui.searchable_label(RichText::new("Restore passwords").heading());
            ui.searchable_label(path.display().to_string());
            ui.searchable_label(
                "Add missing accounts. Existing accounts keep their current passwords.",
            );
            field(ui, "Backup's primary password", &mut self.current, true);

            "Restore"
        } else {
            ui.searchable_label(RichText::new("Change primary password").heading());
            ui.searchable_label("Existing backups keep their original password.");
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
                let updated = !remember || self.vault.remember(&self.new_key).is_ok();
                self.switch(Panel::Details);
                if !updated {
                    let _ = self.vault.forget();

                    anyhow::bail!(
                        "Primary password changed. Could not update the saved unlock key."
                    );
                }

                self.notice("Primary password changed.");
            }
        }

        Ok(())
    }
}

fn caption(ui: &mut Ui, label: &str) {
    ui.add_space(21.);
    ui.searchable_label(RichText::new(label).size(14.).color(palette(ui).ink));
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
        ui.painter().layout_no_wrap(
            buf.as_str().to_owned(),
            FontId::monospace(14.),
            palette(ui).ink,
        )
    };

    ui.searchable_label(RichText::new("Password").strong());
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
    p.hline(rect.x_range(), y, (1.5, palette(ui).line));
    for (i, &(label, time)) in dates.iter().enumerate() {
        let Some(date) = DateTime::from_timestamp(time, 0) else {
            continue;
        };

        let x = rect.left() + rect.width() * (i as f32 + 0.5) / dates.len() as f32;
        let dot = egui::pos2(x, y);
        let text = date.with_timezone(&Local).format("%b %-d, %Y").to_string();
        p.circle(dot, 4.5, palette(ui).surface, (1.5, palette(ui).blue));
        p.text(
            dot + vec2(0., 14.),
            Align2::CENTER_TOP,
            text,
            FontId::proportional(12.),
            palette(ui).ink,
        );
        p.text(
            dot + vec2(0., 31.),
            Align2::CENTER_TOP,
            label,
            FontId::proportional(12.),
            palette(ui).muted,
        );
    }
}

fn row(ui: &mut Ui, login: &Login, selected: bool) -> bool {
    let (rect, hit) =
        ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::click());
    if selected || hit.hovered() {
        let color = if selected {
            palette(ui).selected
        } else {
            palette(ui).bar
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
        palette(ui).blue,
        0.9,
    );

    let text = rect
        .with_min_x(rect.left() + 35.)
        .with_max_x(rect.right() - 8.);
    let title = login.title();
    let host = login.host();
    let offset = if !host.is_empty() && host != title {
        caption_at_size(ui, text, host, palette(ui).muted, 12.);
        17.
    } else {
        9.
    };

    let user = if login.username.is_empty() {
        "(no username)"
    } else {
        &login.username
    };
    for (label, y, size, color) in [
        (title, -offset, 14., palette(ui).ink),
        (user, offset, 12., palette(ui).muted),
    ] {
        caption_at_size(ui, text.translate(vec2(0., y)), label, color, size);
    }

    hit.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

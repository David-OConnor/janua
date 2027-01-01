use std::{
    path::Path,
    time::{Duration, Instant},
};

use anyhow::Result;
use chrono::Local;
use eframe::egui::{
    Button, Color32, ComboBox, Context, DragAndDrop, Key, Popup, RichText, TextEdit, Ui,
};
use tempfile::TempPath;
use zeroize::Zeroizing;

use super::{
    Browser, Page, SettingsText, addons::catalog, heading, section, setting, switch, task::Task,
};
use crate::{
    profile::{Store, SyncSchedule},
    sync::{Account, Batch, Choices, Request, api, extensions},
    ui::theme::{PRIMARY, palette},
};

struct Timer {
    // None requests an immediate sync, including sign-in and merge retries.
    last_attempt: Option<Instant>,
    last_edit: Option<Instant>,
}

impl Timer {
    fn delay(&self, schedule: SyncSchedule, now: Instant) -> Option<Duration> {
        let Some(start) = self.last_attempt else {
            return Some(Duration::ZERO);
        };

        let regular = (schedule.interval_minutes > 0)
            .then(|| start + Duration::from_secs(u64::from(schedule.interval_minutes) * 60));
        let edited = self
            .last_edit
            .filter(|_| schedule.bookmark_delay_seconds > 0)
            .map(|edit| edit + Duration::from_secs(schedule.bookmark_delay_seconds.into()));

        regular
            .into_iter()
            .chain(edited)
            .min()
            .map(|due| due.saturating_duration_since(now))
    }

    fn started(&mut self, now: Instant) {
        self.last_attempt = Some(now);
        self.last_edit = None;
    }
}

enum Reply {
    SignedIn(api::Login),
    SignedOut,
    Synced(Box<(Request, Batch)>),
}

pub(in crate::ui) struct SyncUi {
    store: Store<Option<Account>>,
    choices: Choices,
    username: String,
    password: Zeroizing<String>,
    confirm: Zeroizing<String>,
    register: bool,
    expired: bool,
    worker: Option<Task<Reply>>,
    timer: Timer,
    synced_bookmarks: Option<u64>,
    last: Option<String>,
    error: Option<String>,
    download: Option<(String, Task<TempPath>)>,
    install_error: Option<String>,
}

impl SyncUi {
    pub(in crate::ui) fn new(profile: &Path, private: bool, schedule: SyncSchedule) -> Self {
        let (store, mut error) = Store::<Option<Account>>::open(profile.join("sync.json"), private);
        let mut choices = Choices::default();
        let mut username = String::new();
        if !private && let Some(account) = &store.data {
            choices = account.choices;
            username.clone_from(&account.login.username);
            if choices.extensions
                && let Some(target) = account.target()
                && let Err(err) = extensions::on_startup(profile, &account.seen, target)
            {
                error = Some(format!("Could not apply extension changes. {err:#}"));
            }
        }

        Self {
            store,
            choices,
            username,
            error,
            password: Zeroizing::default(),
            confirm: Zeroizing::default(),
            register: false,
            expired: false,
            worker: None,
            timer: Timer {
                last_attempt: (!schedule.on_startup).then(Instant::now),
                last_edit: None,
            },
            synced_bookmarks: None,
            last: None,
            download: None,
            install_error: None,
        }
    }

    pub(in crate::ui) fn menu_label(&self) -> &'static str {
        if self.error.is_some() || self.install_error.is_some() {
            "Sync needs attention"
        } else if self.store.data.is_some() {
            "Manage sync"
        } else {
            "Sign in to sync"
        }
    }

    pub(in crate::ui) fn bookmarks_changed(&mut self) {
        if self.choices.bookmarks {
            self.timer.last_edit = Some(Instant::now());
        }
    }

    fn sign_out(&mut self, ctx: &Context) {
        let Some(account) = &self.store.data else {
            return;
        };

        let token = account.login.token.clone();
        if let Err(err) = self.store.save(None) {
            self.error = Some(format!("Could not sign out. {err:#}"));
            return;
        }

        self.expired = false;
        self.last = None;
        self.synced_bookmarks = None;
        self.error = None;
        self.download = None;
        self.install_error = None;
        self.password = Zeroizing::default();
        self.worker = Some(Task::start(ctx, move || {
            api::sign_out(&token).map_err(|_| {
                anyhow::anyhow!("Signed out locally. Could not revoke this device on the server.")
            })?;

            Ok(Reply::SignedOut)
        }));
    }

    fn signed_in(&mut self, login: api::Login) -> Result<()> {
        self.username.clone_from(&login.username);
        let account = match self.store.data.clone() {
            Some(mut account) if account.login.username == login.username => {
                account.login = login;

                account
            }
            _ => Account::new(login, self.choices),
        };
        self.store.save(Some(account))?;
        self.expired = false;
        self.register = false;
        self.timer.last_attempt = None;

        Ok(())
    }

    fn options(&mut self, ui: &mut Ui) {
        let mut choices = self.choices;
        section(ui, "Sync on this computer", |ui| {
            switch(
                ui,
                "Bookmarks",
                "Merge the bookmarks bar and menu, including folders and separators.",
                &mut choices.bookmarks,
            );
            ui.separator();
            switch(
                ui,
                "Settings",
                "Search, startup, browsing, bookmarks bar and memory. The account’s settings apply when you first connect.",
                &mut choices.settings,
            );
            ui.separator();
            switch(
                ui,
                "Extensions",
                "Review new installs from Firefox Add-ons or Zotero. Changes to existing extensions apply on restart. Removing an extension also removes its local data.",
                &mut choices.extensions,
            );
        });

        if self.choices != choices {
            if let Some(mut account) = self.store.data.clone() {
                account.choices = choices;
                if let Err(err) = self.store.save(Some(account)) {
                    self.error = Some(err.to_string());
                    return;
                }
            }

            if !choices.extensions {
                self.download = None;
                self.install_error = None;
            }
            self.choices = choices;
            self.timer.last_attempt = None;
        }
    }

    fn sign_in_form(&mut self, ui: &mut Ui) {
        fn secret(ui: &mut Ui, label: &str, text: &mut String) -> eframe::egui::Response {
            ui.searchable_label(label);
            let mut field = TextEdit::singleline(text)
                .password(true)
                .id_salt(label)
                .char_limit(256)
                .desired_width(f32::INFINITY)
                .margin(7.)
                .show(ui);
            field.state.clear_undoer();

            field.response.response
        }

        let (action, toggle) = if self.register {
            ("Create account", "Back to sign in")
        } else {
            ("Sign in", "Create account")
        };
        section(ui, "Janua account", |ui| {
            if self.expired {
                ui.searchable_label(format!("Sign in again as {}", self.username));
            } else {
                ui.searchable_label("Username");
            }
            let mut advance = !self.expired
                && ui
                    .add(
                        TextEdit::singleline(&mut self.username)
                            .char_limit(64)
                            .desired_width(f32::INFINITY)
                            .margin(7.),
                    )
                    .lost_focus()
                && ui.input(|i| i.key_pressed(Key::Enter));
            let mut field = secret(ui, "Password", &mut self.password);
            if advance {
                field.request_focus();
            }
            if self.register {
                advance = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                field = secret(ui, "Confirm password", &mut self.confirm);
                if advance {
                    field.request_focus();
                }
                ui.searchable_weak("Use at least 8 characters. Keep your password safe. There is no password reset.");
            }

            ui.horizontal_wrapped(|ui| {
                let ready = !self.username.trim().is_empty()
                    && !self.password.is_empty()
                    && self.choices.any();
                let submit = ui
                    .add_enabled(
                        ready,
                        Button::new(
                            ui.searchable_text(RichText::new(action).color(Color32::WHITE)),
                        )
                        .fill(PRIMARY),
                    )
                    .clicked()
                    || field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if ready && submit {
                    if self.register && self.password != self.confirm {
                        self.error = Some("Passwords don’t match.".into());
                        return;
                    }

                    let register = self.register;
                    let credentials = api::Credentials {
                        username: self.username.trim().to_owned(),
                        password: std::mem::take(&mut self.password),
                    };
                    self.confirm = Zeroizing::default();
                    self.error = None;
                    self.worker = Some(Task::start(ui.ctx(), move || {
                        api::sign_in(credentials, register).map(Reply::SignedIn)
                    }));
                }

                if self.expired {
                    if ui.searchable_button("Sign out").clicked() {
                        self.sign_out(ui.ctx());
                    }
                } else if ui
                    .add(
                        Button::new(
                            ui.searchable_text(RichText::new(toggle).color(palette(ui).blue)),
                        )
                        .frame(false),
                    )
                    .clicked()
                {
                    self.register = !self.register;
                    self.confirm = Zeroizing::default();
                    self.error = None;
                }
            });
        });
    }

    fn status(&mut self, ui: &mut Ui) {
        let bookmarks = self
            .store
            .data
            .as_ref()
            .and_then(Account::bookmark_snapshot);

        section(ui, "Janua account", |ui| {
            ui.searchable_label(RichText::new(&self.username).strong());
            if !self.choices.any() {
                ui.searchable_weak("Sync paused. Choose what to sync below.");
            } else if let Some(last) = &self.last {
                ui.searchable_weak(format!("Last synced {last}"));
            }

            if self.choices.bookmarks
                && let Some((revision, count)) = bookmarks
            {
                ui.searchable_weak(format!("Bookmark revision {revision} · {count} items"));
            }

            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        self.choices.any(),
                        Button::new(ui.searchable_text("Sync now")),
                    )
                    .clicked()
                {
                    self.timer.last_attempt = None;
                    ui.ctx().request_repaint();
                }
                if ui
                    .searchable_button("Sign out")
                    .on_hover_text("Keep local data and disconnect this computer.")
                    .clicked()
                {
                    self.sign_out(ui.ctx());
                }
            });
        });

        let Some(account) = &self.store.data else {
            return;
        };

        if self.choices.extensions
            && let Some(target) = account.target()
        {
            if extensions::restart_needed(&account.seen, target) {
                ui.searchable_label("Restart Janua to apply extension changes.");
            }

            let pending: Vec<_> = target
                .iter()
                .filter(|(id, enabled)| **enabled && !account.seen.contains_key(*id))
                .map(|(id, _)| id.clone())
                .collect();
            if !pending.is_empty() {
                section(ui, "Extensions awaiting installation", |ui| {
                    for id in pending {
                        ui.searchable_label(id);
                    }
                    if let Some((id, _)) = &self.download {
                        ui.searchable_label(format!("Downloading {id}…"));
                    } else if ui.searchable_button("Retry installations").clicked() {
                        self.install_error = None;
                        self.store.data.as_mut().unwrap().offered.clear();
                        self.timer.last_attempt = None;
                    }
                });
            }
        }
    }
}

fn schedule_controls(ui: &mut Ui, schedule: &mut SyncSchedule, bookmarks: bool) {
    fn duration(ui: &mut Ui, id: &str, value: &mut u32, options: &[(u32, &str)]) {
        let label = options
            .iter()
            .find(|(n, _)| n == value)
            .map_or("Custom", |(_, label)| *label);

        ComboBox::from_id_salt(id)
            .width(130.)
            .selected_text(ui.searchable_text(label))
            .show_ui(ui, |ui| {
                for &(n, label) in options {
                    ui.selectable_value(value, n, label);
                }
            });
    }

    section(ui, "Automatic sync", |ui| {
        switch(ui, "Sync when Janua opens", "", &mut schedule.on_startup);
        ui.separator();
        setting(
            ui,
            "Sync interval",
            "How often this computer checks for changes.",
            130.,
            |ui| {
                duration(
                    ui,
                    "sync_interval",
                    &mut schedule.interval_minutes,
                    &[
                        (0, "Off"),
                        (1, "1 minute"),
                        (5, "5 minutes"),
                        (10, "10 minutes"),
                        (15, "15 minutes"),
                        (30, "30 minutes"),
                        (60, "1 hour"),
                        (120, "2 hours"),
                        (360, "6 hours"),
                        (1440, "24 hours"),
                    ],
                );
            },
        );
        ui.separator();
        ui.add_enabled_ui(bookmarks, |ui| {
            setting(
                ui,
                "After bookmark edits",
                "Each edit restarts this delay. A scheduled sync may run sooner.",
                130.,
                |ui| {
                    duration(
                        ui,
                        "bookmark_delay",
                        &mut schedule.bookmark_delay_seconds,
                        &[
                            (0, "Off"),
                            (15, "15 seconds"),
                            (30, "30 seconds"),
                            (60, "1 minute"),
                            (120, "2 minutes"),
                            (300, "5 minutes"),
                            (600, "10 minutes"),
                        ],
                    );
                },
            );
        });
    });
}

impl Browser {
    pub(in crate::ui) fn open_sync(&mut self) {
        self.save_new_tab_url();
        self.open_settings();
        if self.tabs[self.active].url == crate::engine::CLEAR_DATA {
            self.close_data_dialog(self.active);
        }
        self.settings.page = Page::Sync;
    }

    pub(super) fn sync_page(&mut self, ui: &mut Ui, query: &str) -> bool {
        if ![
            "sync account sign in login register computers bookmarks settings extensions",
            "automatic sync schedule startup sync when janua opens",
            "sync interval minutes after bookmark edits delay",
        ]
        .iter()
        .any(|terms| terms.contains(query))
        {
            return false;
        }

        heading(ui, Page::Sync);
        if self.private {
            ui.searchable_weak("Sync is off in private windows.");

            return true;
        }
        if !self.settings.query.trim().is_empty() {
            if ui.searchable_button(self.sync.menu_label()).clicked() {
                self.open_sync();
            }

            return true;
        }

        let sync = &mut self.sync;
        ui.spacing_mut().button_padding = eframe::egui::vec2(12., 6.);
        ui.searchable_label(
            RichText::new(
                "Saved passwords, history, open tabs and extension data stay on this computer.",
            )
            .color(palette(ui).muted),
        );
        let busy = sync.worker.is_some();
        if busy {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.searchable_label("Connecting to Janua Sync…");
            });
        }
        ui.add_enabled_ui(!busy && sync.store.writable, |ui| {
            if sync.store.data.is_none() || sync.expired {
                sync.sign_in_form(ui);
            } else {
                sync.status(ui);
            }

            for error in [&sync.error, &sync.install_error].into_iter().flatten() {
                ui.searchable_label(RichText::new(error).color(ui.visuals().error_fg_color));
            }
            sync.options(ui);
        });

        let mut schedule = self.preferences.data.sync_schedule;
        schedule_controls(ui, &mut schedule, sync.choices.bookmarks);
        if schedule != self.preferences.data.sync_schedule {
            let mut prefs = self.preferences.data.clone();
            prefs.sync_schedule = schedule;
            self.save_preferences(prefs);
            ui.ctx().request_repaint();
        }

        ui.searchable_weak(
            "Janua’s server encrypts stored data and can read it. Signing out keeps local data.",
        );

        true
    }

    fn finish_sync(&mut self, reply: Reply) -> Result<()> {
        self.sync.error = None;
        let (request, reply) = match reply {
            Reply::SignedIn(login) => return self.sync.signed_in(login),
            Reply::SignedOut => return Ok(()),
            Reply::Synced(result) => *result,
        };

        let bookmark_generation = request.bookmark_generation;
        let account = self.sync.store.data.as_ref().unwrap();
        if !request.unchanged(account, &reply) {
            let update =
                account.receive(request, reply, &mut self.bookmarks, &self.preferences.data)?;
            if let Some(bookmarks) = update.bookmarks {
                self.apply_synced_bookmarks(bookmarks)?;
            }
            if let Some((prefs, restore)) = update.preferences {
                let reset_url =
                    self.settings.new_tab_url.as_ref() == Some(&self.preferences.data.new_tab_url);
                self.write_preferences(self.with_tabs(prefs, restore))?;
                if reset_url {
                    self.settings.new_tab_url = None;
                }
            }

            self.sync.store.save(Some(update.account))?;
            if update.retry {
                self.sync.synced_bookmarks = None;
                self.sync.timer.last_attempt = None;

                return Ok(());
            }
        }

        self.sync.synced_bookmarks = bookmark_generation;
        self.sync.last = Some(Local::now().format("%b %d at %H:%M:%S").to_string());

        Ok(())
    }

    fn restore_extensions(&mut self, ctx: &Context) {
        if self.sync.last.is_none()
            || !self.sync.choices.extensions
            || self.settings.addons.downloading()
            || self.extensions.blocked()
            || self.sync.error.is_some()
        {
            return;
        }

        let Some(account) = &self.sync.store.data else {
            return;
        };

        let Some(target) = account.target() else {
            return;
        };

        if let Some((id, task)) = &self.sync.download {
            let Some(result) = task.poll() else { return };

            let id = id.clone();
            self.sync.download = None;
            if target.get(&id) != Some(&true) || account.seen.contains_key(&id) {
                return;
            }

            let install = result.and_then(|file| {
                // Remember the offer so Cancel also sticks across restarts.
                self.sync.store.save(self.sync.store.data.clone())?;

                self.engine(ctx).install_downloaded_extension(file)
            });
            if let Err(err) = install {
                self.sync.install_error = Some(format!("Could not install {id}. {err:#}"));
            }
            ctx.request_repaint();

            return;
        }

        for (id, &enabled) in target {
            if !enabled
                || account.seen.contains_key(id)
                || self.extensions.has_action(id)
                || self
                    .preferences
                    .data
                    .developer_extensions
                    .iter()
                    .any(|e| e.id.as_ref() == Some(id))
                || account.offered.contains(id)
            {
                continue;
            }

            let guid = id.clone();
            self.sync.download = Some((
                id.clone(),
                Task::start(ctx, move || catalog::download_by_id(&guid)),
            ));
            let id = id.clone();
            self.sync.store.data.as_mut().unwrap().offered.insert(id);
            break;
        }
    }

    pub(in crate::ui) fn poll_sync(&mut self, ctx: &Context) {
        if self.private {
            return;
        }

        if !self.tabs[self.active].is_local_settings()
            || self.settings.page != Page::Sync
            || !self.settings.query.trim().is_empty()
        {
            self.sync.password = Zeroizing::default();
            self.sync.confirm = Zeroizing::default();
        }

        // Editors, menus and drags refer to bookmark positions.
        if self.bookmark_ui.editing()
            || self.bookmark_ui.manager_popup
            || Popup::is_any_open(ctx)
            || DragAndDrop::has_any_payload(ctx)
        {
            return;
        }

        if let Some(task) = &self.sync.worker {
            let Some(result) = task.poll() else { return };

            self.sync.worker = None;
            if let Err(err) = result.and_then(|reply| self.finish_sync(reply)) {
                if err.is::<api::Expired>() {
                    self.sync.expired = true;
                }
                self.sync.error = Some(format!("{err:#}"));
            }
        }

        if self.sync.expired || !self.sync.choices.any() || self.sync.store.data.is_none() {
            return;
        }

        let now = Instant::now();
        let schedule = self.preferences.data.sync_schedule;
        if self.sync.timer.delay(schedule, now) == Some(Duration::ZERO) {
            self.sync.timer.started(now);
            let account = self.sync.store.data.as_ref().unwrap();
            match account.request(
                &self.profile,
                &mut self.bookmarks,
                &self.preferences,
                self.sync.synced_bookmarks,
            ) {
                Ok(request) => {
                    let token = account.login.token.clone();
                    self.sync.worker = Some(Task::start(ctx, move || {
                        let reply = api::sync(&token, &request.batch)?;

                        Ok(Reply::Synced(Box::new((request, reply))))
                    }));
                }
                Err(err) => self.sync.error = Some(format!("{err:#}")),
            }
        } else {
            self.restore_extensions(ctx);
        }

        if let Some(delay) = self.sync.timer.delay(schedule, now) {
            ctx.request_repaint_after(delay);
        }
    }
}

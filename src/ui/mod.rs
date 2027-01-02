// Labels for shortcuts bound to egui's Modifiers::COMMAND.
macro_rules! command_key {
    ($keys:literal) => {
        command_key!("", $keys)
    };
    ($prefix:literal, $keys:literal) => {
        if cfg!(target_os = "macos") {
            concat!($prefix, "Cmd+", $keys)
        } else {
            concat!($prefix, "Ctrl+", $keys)
        }
    };
}

mod autocomplete;
mod bookmarks;
mod chrome;
mod downloads;
mod dropdown;
mod extensions;
mod find;
mod history;
mod icons;
mod menu;
mod passwords;
mod permissions;
mod settings;
mod tabs;
mod theme;
mod window;

use std::{
    collections::VecDeque,
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use eframe::egui::{
    Context, CursorIcon, FocusDirection, Id, Key, Modifiers, PointerButton, Popup, Pos2,
    TextureHandle, Ui, ViewportCommand,
};

use crate::{
    bookmarks::Bookmarks,
    engine::{Action, CLEAR_DATA, Discarded, Engine, Event, FilePicker, Input},
    favicon::Favicon,
    history::History,
    navigation::{HISTORY, destination, same_site, saved_url},
    profile::{BookmarksBar, Preferences, Session, Store},
};

const SETTINGS: &str = "about:settings";

#[derive(PartialEq)]
enum TabTarget {
    Current,
    NewFromBookmark,
    NewFromLink,
}

impl TabTarget {
    fn for_click(hit: &eframe::egui::Response, new_tab: Self) -> Option<Self> {
        if hit.middle_clicked() || (hit.clicked() && hit.ctx.input(|i| i.modifiers.command)) {
            return Some(new_tab);
        }

        hit.clicked().then_some(Self::Current)
    }
}

#[derive(Default)]
struct Tab {
    // A local ID exists even before the Hub allocates a view.
    id: u64,
    view: Option<u64>,
    requested: bool,
    discarded: Option<Discarded>,
    navigation: Option<String>,
    url: String,
    title: String,
    loading: bool,
    back: bool,
    forward: bool,
    clear_from_history: bool,
    muted: bool,
    permissions: permissions::Permissions,
    crashed: bool,
    hover: String,
    tooltip: String,
    favicon: Option<Favicon>,
    pending_bookmark: Option<String>,
    login: Option<passwords::LoginForm>,
    find: find::FindBar,
    cursor: CursorIcon,
}

impl Tab {
    fn is_settings(&self) -> bool {
        self.is_local_settings() || self.url == CLEAR_DATA
    }

    fn is_local_settings(&self) -> bool {
        self.url == SETTINGS && self.view.is_none() && !self.requested
    }

    fn saved_address(&self) -> Option<String> {
        if self.clear_from_history {
            return Some(HISTORY.into());
        }

        if self.is_settings() {
            return Some(SETTINGS.into());
        }

        saved_url(&self.url).ok()
    }

    fn label(&self) -> &str {
        if self.is_settings() {
            return "Settings";
        }
        if self.url == HISTORY {
            return "History";
        }

        if self.url.is_empty() {
            return "New tab";
        }
        if !self.title.is_empty() && self.title != self.url {
            return &self.title;
        }

        self.url.split_once("://").map_or(&self.url, |(_, tail)| {
            tail.split('/').next().unwrap_or(tail)
        })
    }
}

struct ClosedTab {
    url: String,
    title: String,
    favicon: Option<Favicon>,
    closed_at: SystemTime,
}

pub struct Browser {
    profile: PathBuf,
    private: bool,
    engine: Option<Engine>,
    tabs: Vec<Tab>,
    // Pinned tabs precede regular tabs.
    pinned: usize,
    closed: VecDeque<ClosedTab>,
    closed_tabs_menu: Option<Pos2>,
    left_down: bool,
    active: usize,
    next_id: u64,
    shown: Option<u64>,
    fullscreen: Option<window::Fullscreen>,
    viewport: ([u32; 2], f32),
    focused: bool,
    input: Input,
    dropdown: dropdown::Dropdown,
    address: String,
    suggestions: autocomplete::Suggestions,
    history: History,
    focus_address: bool,
    focus_find: bool,
    reveal_tab: bool,
    sidebar_hovered: bool,
    tab_strip_state: (eframe::egui::Vec2, f32, u64),
    tabs_changed: bool,
    preferences: Store<Preferences>,
    settings: settings::SettingsUi,
    sync: settings::SyncUi,
    extensions: extensions::Extensions,
    passwords: passwords::PasswordUi,
    bookmarks: Store<Bookmarks>,
    bookmark_ui: bookmarks::BookmarkUi,
    error: Option<String>,
    icon: TextureHandle,
    window_title: String,
}

impl Browser {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        profile: PathBuf,
        icon: TextureHandle,
        url: Option<String>,
        inherit_from: Option<PathBuf>,
    ) -> Self {
        let ctx = &cc.egui_ctx;
        let private = inherit_from.is_some();
        let source = inherit_from.as_ref().unwrap_or(&profile);
        let (bookmarks, error) = Store::open(source.join("bookmarks.json"), private);
        let bookmark_ui = bookmarks::BookmarkUi::load(cc.storage, &bookmarks.data);
        let (mut preferences, prefs_error) =
            Store::<Preferences>::open(source.join("preferences.json"), private);
        if private {
            preferences.data = preferences.data.for_private_window();
        }

        ctx.set_theme(preferences.data.appearance.interface);
        let sync = settings::SyncUi::new(&profile, private, preferences.data.sync_schedule);
        let mut browser = Self {
            sync,
            passwords: passwords::PasswordUi::new(
                ctx,
                profile.join("passwords.db"),
                private,
                preferences.data.passwords,
            ),
            history: History::new(profile.join("history.db")),
            profile,
            private,
            engine: None,
            tabs: Vec::new(),
            pinned: 0,
            closed: VecDeque::new(),
            closed_tabs_menu: None,
            left_down: false,
            active: 0,
            next_id: 2,
            shown: None,
            fullscreen: None,
            viewport: ([0; 2], 0.),
            focused: false,
            input: Input::default(),
            dropdown: Default::default(),
            address: String::new(),
            suggestions: Default::default(),
            focus_address: true,
            focus_find: false,
            reveal_tab: false,
            sidebar_hovered: false,
            tab_strip_state: Default::default(),
            tabs_changed: false,
            preferences,
            settings: Default::default(),
            extensions: Default::default(),
            bookmarks,
            bookmark_ui,
            error: error.or(prefs_error),
            icon,
            window_title: String::new(),
        };

        let prefs = &browser.preferences.data;
        let keep_spare = prefs.memory.keep_spare_web_content_process;
        let session = prefs.session.as_ref();
        let mut selected = session.map_or(0, |session| session.active);
        let addresses: Vec<_> = prefs
            .pinned_tabs
            .iter()
            .chain(session.into_iter().flat_map(|s| &s.tabs))
            .cloned()
            .collect();
        browser.pinned = prefs.pinned_tabs.len();

        // Older sessions could have both Settings and a separate extension manager.
        let show_extensions = addresses
            .get(selected)
            .is_some_and(|url| url == extensions::MANAGER_URL);
        let mut settings_index = None;
        for address in addresses {
            let settings = matches!(address.as_str(), SETTINGS | extensions::MANAGER_URL);
            if settings && let Some(previous) = settings_index {
                let i = browser.tabs.len();
                if i < browser.pinned {
                    browser.pinned -= 1;
                }
                if selected == i {
                    selected = previous;
                } else if selected > i {
                    selected -= 1;
                }

                continue;
            }

            let i = browser.add_tab(false);
            browser.tabs[i].url = if settings {
                settings_index = Some(i);
                SETTINGS.into()
            } else {
                saved_url(&address).unwrap_or_default()
            };
        }

        if let Some(text) = url {
            if !text.trim().eq_ignore_ascii_case(SETTINGS)
                && !text.trim().eq_ignore_ascii_case(CLEAR_DATA)
            {
                browser.add_tab(true);
            }

            browser.navigate(ctx, &text);
        } else if browser.tabs.is_empty() {
            browser.new_tab();
        } else if show_extensions {
            browser.open_extensions();
        } else {
            browser.select(selected.min(browser.tabs.len() - 1));
        }

        if keep_spare
            || !browser.preferences.data.developer_extensions.is_empty()
            || browser
                .profile
                .join(crate::sync::extensions::REGISTRY)
                .is_file()
        {
            browser.engine(ctx);
        }

        // Other session tabs load on first selection.
        browser.wake(ctx, browser.active);
        for i in 0..browser.pinned {
            browser.wake(ctx, i);
        }

        browser
    }

    fn address_id() -> Id {
        Id::unique("address")
    }

    fn select(&mut self, index: usize) {
        self.extensions.focus_page();
        if self.active != index {
            self.passwords.dismiss_site();
        }

        self.tabs_changed |= self.active != index;
        self.active = index;
        self.tabs[index].hover.clear();
        self.tabs[index].tooltip.clear();
        self.tabs[index].cursor = CursorIcon::Default;
        self.address.clone_from(&self.tabs[index].url);
        self.suggestions = Default::default();
        self.focus_address = self.address.is_empty();
        self.reveal_tab = true;
    }

    fn new_tab(&mut self) {
        self.save_new_tab_url();
        let index = self.add_tab(false);
        self.tabs[index].url = saved_url(&self.preferences.data.new_tab_url).unwrap_or_default();
        self.select(index);
        self.focus_address = true;
    }

    fn add_tab(&mut self, activate: bool) -> usize {
        self.tabs_changed = true;
        let index = self.tabs.len();
        self.tabs.push(Tab {
            id: self.next_id,
            ..Default::default()
        });
        self.next_id += 1;

        if activate {
            self.select(index);
        }

        index
    }

    fn close(&mut self, ctx: &Context, index: usize) {
        if self.private && self.tabs.len() == 1 {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }

        self.tabs_changed = true;
        let tab = self.tabs.remove(index);

        if let Some(url) = tab.saved_address() {
            let title = if tab.clear_from_history {
                "History".into()
            } else if tab.is_settings() {
                "Settings".into()
            } else {
                tab.title
            };

            self.closed.push_front(ClosedTab {
                url,
                title,
                favicon: tab.favicon,
                closed_at: SystemTime::now(),
            });
            self.closed.truncate(20);
        }

        if index < self.pinned {
            self.pinned -= 1;
        }
        if let (Some(engine), Some(discarded)) = (&self.engine, tab.discarded) {
            engine.forget(discarded);
        }

        if let Some(view) = tab.view {
            self.close_view(view);
        }

        if self.tabs.is_empty() {
            self.new_tab();
        } else if index == self.active {
            self.select(index.min(self.tabs.len() - 1));
        } else if index < self.active {
            self.active -= 1;
        }
    }

    fn close_view(&mut self, view: u64) {
        if let Some(engine) = &mut self.engine {
            engine.close(view);
        }

        if self.shown == Some(view) {
            self.passwords.dismiss_site();
            self.shown = None;
        }
    }

    fn reopen(&mut self, ctx: &Context, index: usize) {
        let Some(tab) = self.closed.remove(index) else {
            return;
        };

        if tab.url != SETTINGS {
            self.add_tab(true);
        }

        self.navigate(ctx, &tab.url);
    }

    fn move_tab(&mut self, from: usize, to: usize) {
        let active_id = self.tabs[self.active].id;
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);

        self.active = self.tabs.iter().position(|t| t.id == active_id).unwrap();
        self.reveal_tab = true;
        self.tabs_changed = true;
    }

    fn toggle_pin(&mut self, index: usize) {
        if let (Some(engine), Some(view)) = (&mut self.engine, self.tabs[index].view) {
            engine.pin(view, index >= self.pinned);
        }

        if index < self.pinned {
            self.pinned -= 1;
            self.move_tab(index, self.pinned);
        } else {
            self.move_tab(index, self.pinned);
            self.pinned += 1;
        }
    }

    fn save_preferences(&mut self, prefs: Preferences) {
        if let Err(err) = self.write_preferences(prefs) {
            self.error = Some(format!("Could not save preferences. {err:#}"));
        }
    }

    fn write_preferences(&mut self, prefs: Preferences) -> anyhow::Result<()> {
        if prefs == self.preferences.data {
            return Ok(());
        }

        let old = &self.preferences.data;
        let update_engine = prefs.memory != old.memory
            || prefs.appearance.interface != old.appearance.interface
            || prefs.appearance.websites != old.appearance.websites
            || prefs.browsing.languages != old.browsing.languages
            || prefs.browsing.autoscroll != old.browsing.autoscroll;

        self.preferences.save(prefs)?;
        if update_engine && let Some(engine) = &mut self.engine {
            engine.set_settings(&self.preferences.data);
        }

        Ok(())
    }

    fn with_tabs(&self, prefs: Preferences, restore: bool) -> Preferences {
        let addresses = |tabs: &[Tab]| {
            tabs.iter()
                .map(|tab| tab.saved_address().unwrap_or_default())
                .collect()
        };

        Preferences {
            pinned_tabs: addresses(&self.tabs[..self.pinned]),
            session: restore.then(|| Session {
                tabs: addresses(&self.tabs[self.pinned..]),
                active: self.active,
            }),
            ..prefs
        }
    }

    fn save_tabs(&mut self, restore: bool) {
        self.tabs_changed = false;
        if self.private {
            return;
        }

        let prefs = self.with_tabs(self.preferences.data.clone(), restore);
        self.save_preferences(prefs);
    }

    fn toggle_bookmark_bar(&mut self) {
        let mut prefs = self.preferences.data.clone();
        prefs.bookmarks_bar = if self.show_bookmark_bar() {
            BookmarksBar::Never
        } else {
            BookmarksBar::Always
        };
        self.save_preferences(prefs);
    }

    fn show_bookmark_bar(&self) -> bool {
        let prefs = &self.preferences.data;

        match prefs.bookmarks_bar {
            BookmarksBar::Always => true,
            BookmarksBar::NewTab => {
                let url = &self.tabs[self.active].url;

                url.is_empty() || *url == prefs.new_tab_url
            }
            BookmarksBar::Never => false,
        }
    }

    fn open_settings(&mut self) {
        self.settings.query.clear();
        let index = self
            .tabs
            .iter()
            .position(Tab::is_settings)
            .unwrap_or_else(|| {
                let i = self.add_tab(false);
                self.tabs[i].url = SETTINGS.into();

                i
            });

        self.select(index);
    }

    fn navigate(&mut self, ctx: &Context, text: &str) {
        if text.trim().eq_ignore_ascii_case(CLEAR_DATA) {
            self.clear_data_settings(ctx);
            return;
        }

        if text.trim().eq_ignore_ascii_case(SETTINGS) {
            self.open_settings();
            return;
        }

        self.navigate_url(ctx, text, TabTarget::Current);
    }

    fn navigate_url(&mut self, ctx: &Context, text: &str, target: TabTarget) -> Option<usize> {
        let url = match destination(text, Some(&self.preferences.data.search)) {
            Ok(url) => url,
            Err(err) => {
                self.error = Some(err.to_string());
                self.focus_address |= target == TabTarget::Current;
                return None;
            }
        };

        self.error = None;
        let current = &self.tabs[self.active].url;
        let index = match target {
            TabTarget::NewFromBookmark => {
                self.add_tab(self.preferences.data.browsing.focus_bookmark_tabs)
            }
            TabTarget::NewFromLink => self.add_tab(self.preferences.data.browsing.focus_link_tabs),
            TabTarget::Current
                if self.active < self.pinned
                    && !current.is_empty()
                    && !same_site(current, &url) =>
            {
                self.add_tab(true)
            }
            TabTarget::Current => self.active,
        };

        self.record_bookmark_access(&url);
        self.open(ctx, index, url, None);

        Some(index)
    }

    fn engine(&mut self, ctx: &Context) -> &mut Engine {
        self.engine.get_or_insert_with(|| {
            let mut engine = Engine::start(
                ctx.clone(),
                (!self.private).then(|| self.profile.join("Web")),
                &self.preferences.data.developer_extensions,
            );
            engine.set_settings(&self.preferences.data);

            engine
        })
    }

    fn wake(&mut self, ctx: &Context, index: usize) {
        let tab = &mut self.tabs[index];
        if tab.view.is_some()
            || tab.requested
            || tab.crashed
            || (tab.url.is_empty() && !self.extensions.needs_tab())
            || tab.is_local_settings()
        {
            return;
        }

        let id = tab.id;
        tab.loading = !tab.url.is_empty();
        tab.requested = true;
        self.engine(ctx).create(id, ctx.pixels_per_point());
    }

    fn open(&mut self, ctx: &Context, index: usize, url: String, navigation: Option<String>) {
        if self.tabs[index].url == CLEAR_DATA && self.tabs[index].view.is_some() {
            self.close_data_dialog(index);
        }

        let tab = &mut self.tabs[index];
        if let (Some(engine), Some(discarded)) = (&self.engine, tab.discarded.take()) {
            engine.forget(discarded);
        }
        if tab.url != url {
            tab.favicon = None;
        }
        if url == CLEAR_DATA {
            tab.find = Default::default();
        }

        self.tabs_changed = true;
        tab.url = url;
        tab.pending_bookmark = None;
        tab.title.clear();
        tab.crashed = false;
        tab.loading = true;
        tab.hover.clear();
        tab.tooltip.clear();
        tab.navigation = navigation;
        if index == self.active {
            self.address.clone_from(&tab.url);
            self.suggestions = Default::default();
            self.focus_address = false;
            ctx.memory_mut(|m| m.surrender_focus(Self::address_id()));
        }

        if let (Some(engine), Some(view)) = (&self.engine, tab.view) {
            engine.load(view, &tab.url, tab.navigation.take().as_deref());
        } else {
            self.wake(ctx, index);
        }
    }

    fn act(&mut self, ctx: &Context, action: Action) {
        let tab = &self.tabs[self.active];
        if tab.url == CLEAR_DATA && matches!(action, Action::Back) && tab.back {
            self.close_data_dialog(self.active);
            return;
        }

        if tab.is_settings() {
            return;
        }

        if let (Some(engine), Some(view)) = (&self.engine, tab.view) {
            engine.act(view, action);
        } else if matches!(action, Action::Reload | Action::HardReload) && !tab.url.is_empty() {
            self.navigate(ctx, &tab.url.clone());
        }
    }

    fn by_view(&self, view: u64) -> Option<usize> {
        self.tabs.iter().position(|t| t.view == Some(view))
    }

    fn report_window(&self, ctx: &Context) {
        let Some(engine) = &self.engine else {
            return;
        };

        let mut views: Vec<_> = self.tabs.iter().map(|tab| tab.view).collect();
        if self.manager_visible() {
            views[self.active] = self.extensions.manager_view();
        }

        let (focused, fullscreen) =
            ctx.input(|i| (i.focused, i.viewport().fullscreen == Some(true)));
        engine.report_window(&views, self.active, self.viewport.0, focused, fullscreen);
    }

    fn close_data_dialog(&mut self, index: usize) {
        if let Some(view) = self.tabs[index].view {
            self.close_view(view);
        }

        let destination = if self.tabs[index].clear_from_history {
            HISTORY
        } else {
            SETTINGS
        };
        self.tabs[index] = Tab {
            id: self.tabs[index].id,
            url: destination.into(),
            ..Default::default()
        };
        if index == self.active {
            self.select(index);
        }
    }

    fn unloadable(&self, i: usize) -> bool {
        let tab = &self.tabs[i];

        tab.view.is_some()
            && !tab.loading
            && !tab.crashed
            && (tab.url.starts_with("https://")
                || tab.url.starts_with("http://")
                || tab.url.starts_with("file://"))
    }

    fn can_discard(&self, view: u64) -> Option<usize> {
        let i = self.by_view(view)?;
        let engine = self.engine.as_ref()?;
        let eligible = i != self.active
            && self.unloadable(i)
            && engine.can_unload(view, &self.tabs[i].url, i < self.pinned);

        eligible.then_some(i)
    }

    fn unload_tab(&mut self, view: u64) {
        let Some(index) = self.by_view(view).filter(|&i| self.unloadable(i)) else {
            self.engine.as_mut().unwrap().end_unload(view);
            return;
        };

        if index == self.active {
            let next = (0..self.tabs.len())
                .filter(|&i| i != index && self.tabs[i].discarded.is_none())
                .min_by_key(|&i| i.abs_diff(index))
                .unwrap_or_else(|| self.add_tab(false));
            self.select(next);
            self.engine.as_mut().unwrap().show(view, false);
        }

        self.engine.as_ref().unwrap().unload(view);
    }

    fn pick_files(&self, frame: &eframe::Frame, picker: FilePicker) -> Vec<PathBuf> {
        let tab = &self.tabs[self.active];
        if tab.view != Some(picker.view) || tab.crashed {
            return Vec::new();
        }

        let mut dialog = rfd::FileDialog::new()
            .set_parent(frame)
            .set_title("File Upload");
        if !picker.extensions.is_empty() {
            dialog = dialog
                .add_filter("Accepted files", &picker.extensions)
                .add_filter("All files", &["*"]);
        }

        if picker.multiple {
            dialog.pick_files().unwrap_or_default()
        } else {
            dialog.pick_file().into_iter().collect()
        }
    }

    fn handle(&mut self, ctx: &Context, frame: &eframe::Frame, event: Event) {
        match event {
            Event::Created { request, view }
                if Some(request) == self.extensions.manager_request =>
            {
                self.attach_manager(ctx, view);
            }
            Event::Created { request, view } => {
                let engine = self.engine.as_mut().unwrap();
                let Some(i) = self.tabs.iter().position(|t| t.id == request) else {
                    engine.close(view);
                    return;
                };

                self.tabs[i].view = Some(view);
                self.tabs[i].requested = false;
                engine.attach(view);
                engine.pin(view, i < self.pinned);
                self.report_window(ctx);

                let engine = self.engine.as_mut().unwrap();
                if i != self.active {
                    engine.show(view, false);
                }

                let tab = &mut self.tabs[i];
                if let Some(discarded) = tab.discarded.take() {
                    engine.restore(view, discarded);
                } else if !tab.url.is_empty() {
                    engine.load(view, &tab.url, tab.navigation.take().as_deref());
                }
            }
            Event::Open { url, navigation } => {
                let index = self.add_tab(self.preferences.data.browsing.focus_link_tabs);
                self.open(ctx, index, url, navigation);
            }
            Event::OpenPrivateWindow(url) => self.open_private_window(Some(&url)),
            Event::Adopt { view, opener } if self.by_view(view).is_none() => {
                let activate = opener.is_some()
                    && (opener == self.extensions.manager_view()
                        || self.preferences.data.browsing.focus_link_tabs
                            && opener == self.tabs[self.active].view);
                let index = self.add_tab(activate);
                self.tabs[index].view = Some(view);

                let engine = self.engine.as_mut().unwrap();
                engine.attach(view);

                if activate {
                    self.focus_address = false;
                } else {
                    engine.show(view, false);
                }
            }
            Event::Adopt { .. } => {}
            Event::Extension(event) => self.extension_event(ctx, event),
            Event::Permission(prompt) => {
                let view = prompt.view;
                if let Some(i) = self.by_view(view).filter(|&i| !self.tabs[i].crashed) {
                    self.tabs[i].permissions.enqueue(prompt);
                } else if let Some(permissions) = self.extensions.window_permissions(view) {
                    permissions.enqueue(prompt);
                } else {
                    self.engine
                        .as_ref()
                        .unwrap()
                        .cancel_permission(prompt.request);
                }
            }
            Event::Cancel(request) => {
                self.dropdown.cancel(request);
                for tab in &mut self.tabs {
                    tab.permissions.cancel(request);
                }
                self.extensions.cancel_request(request);
                self.engine.as_mut().unwrap().cancel_window_request(request);
            }
            Event::Form(form) => {
                if let Some(i) = self.by_view(form.view)
                    && !self.tabs[i].crashed
                {
                    self.passwords
                        .site_event(form, &mut self.tabs[i], i == self.active);
                }
            }
            Event::Notice(message) => self.error = Some(message),
            Event::DownloadStarted => Popup::open_id(ctx, downloads::popup_id()),
            Event::DownloadPath(request, file) => {
                let path = downloads::choose_path(frame, &file);
                self.engine
                    .as_ref()
                    .unwrap()
                    .answer_download_path(request, path.as_deref());
            }
            Event::FilePicker(request, picker) => {
                let files = self.pick_files(frame, picker);
                self.engine
                    .as_ref()
                    .unwrap()
                    .answer_file_picker(request, files);
            }
            Event::Close(view) | Event::Crash(view, true)
                if self.extensions.manager_view() == Some(view) =>
            {
                self.close_manager(ctx);
                self.extensions.manager_failed = true;
                self.error = Some("The extension manager stopped.".into());
            }
            Event::Close(view) => {
                self.remove_view(ctx, view);
            }
            Event::UnloadReady(view) => self.unload_tab(view),
            Event::Discard(view, generation) => {
                let eligible = self.can_discard(view).is_some();
                let engine = self.engine.as_mut().unwrap();
                if eligible {
                    engine.discard(view, generation);
                } else {
                    engine.decline_discard(view, generation);
                }
            }
            Event::Discarded(view, discarded) => {
                let Some(i) = self.can_discard(view) else {
                    let engine = self.engine.as_mut().unwrap();
                    engine.end_unload(view);
                    engine.forget(discarded);
                    return;
                };

                let tab = &mut self.tabs[i];
                tab.discarded = Some(discarded);
                tab.view = None;
                tab.permissions = Default::default();
                tab.login = None;
                tab.find = Default::default();
                self.tabs_changed = true;
                self.close_view(view);
            }
            Event::RestoreFailed(view) => {
                if let Some(i) = self.by_view(view) {
                    self.engine
                        .as_ref()
                        .unwrap()
                        .load(view, &self.tabs[i].url, None);
                }
            }
            Event::Activate(view) => {
                self.activate_view(ctx, view);
            }
            Event::Fullscreen(view) => self.request_fullscreen(ctx, frame, view),
            Event::ExitFullscreen(view) => self.exit_fullscreen(ctx, Some(view)),
            Event::Url(view, mut url) => {
                if let Some(i) = self.by_view(view) {
                    // Keep Home in the tab's back/forward list and show Janua's new tab page.
                    if url == "about:newtab" {
                        url.clear();
                    }

                    // Ladybird inserts #privacy into history before showing the dialog.
                    if self.tabs[i].url == CLEAR_DATA && url == "about:settings#privacy" {
                        return;
                    }

                    if i == self.active && !ctx.memory(|m| m.has_focus(Self::address_id())) {
                        self.address.clone_from(&url);
                    }

                    let tab = &mut self.tabs[i];
                    if tab.url != url {
                        tab.clear_from_history = tab.url == HISTORY && url == CLEAR_DATA;
                    }
                    if !same_site(&tab.url, &url) {
                        tab.favicon = None;
                        tab.pending_bookmark = None;
                    } else if !tab.loading && tab.url != url {
                        tab.pending_bookmark = None;
                    }

                    self.tabs_changed |= tab.url != url;
                    tab.url = url;
                } else if self.extensions.manager_view() == Some(view) {
                    if url != extensions::MANAGER_URL && url != "about:blank" {
                        self.close_manager(ctx);
                    }
                } else {
                    self.extensions.window_url(view, &url);
                }
            }
            Event::Title(view, title) => {
                if let Some(i) = self.by_view(view) {
                    self.tabs[i].title = title.chars().take(256).collect();
                }
            }
            Event::State {
                view,
                back,
                forward,
                muted,
                media,
            } => {
                if let Some(i) = self.by_view(view) {
                    // Closing the dialog goes back to Ladybird's settings page.
                    if self.tabs[i].url == CLEAR_DATA && forward {
                        self.close_data_dialog(i);
                        return;
                    }

                    self.tabs[i].back = back;
                    self.tabs[i].forward = forward;
                    self.tabs[i].muted = muted;
                    self.tabs[i].permissions.site = media;
                } else if let Some(permissions) = self.extensions.window_permissions(view) {
                    permissions.site = media;
                }
            }
            Event::Visit {
                view,
                url,
                title,
                new_visit,
            } => {
                if self.private {
                    return;
                }

                self.remember_page_title(&url, &title);

                let icon = self
                    .by_view(view)
                    .map(|i| &self.tabs[i])
                    .filter(|tab| tab.url == url)
                    .and_then(|tab| tab.favicon.as_ref());
                if let Err(err) = self.history.record(&url, &title, new_visit, icon) {
                    self.error = Some(format!("Could not save browsing history. {err}"));
                }
            }
            Event::LoadHistory(page, query) => {
                let entries = self
                    .history
                    .entries(&query.query, query.offset, query.limit + 1)
                    .unwrap_or_else(|err| {
                        self.error = Some(format!("Could not load browsing history. {err}"));
                        Vec::new()
                    });
                self.engine
                    .as_ref()
                    .unwrap()
                    .send_history(page, &query, &entries);
            }
            Event::RemoveHistory { url, site } => {
                if let Err(err) = self.history.remove(&url, site) {
                    self.error = Some(format!("Could not remove browsing history. {err}"));
                }

                // The page that requested removal refreshes itself.
                self.refresh_history(self.tabs[self.active].view);
            }
            Event::HistoryCleared(since_ns) => {
                if !self.private
                    && let Err(err) = self.history.clear(since_ns)
                {
                    self.error = Some(format!("Could not clear browsing history. {err}"));
                }

                let since = UNIX_EPOCH + Duration::from_nanos(since_ns.max(0) as u64);
                self.closed.retain(|tab| tab.closed_at < since);
                self.refresh_history(None);
            }
            Event::Dropdown(menu) => self.dropdown.open(self.engine.as_ref().unwrap(), menu),
            Event::Loading(view, loading) => {
                if loading && self.dropdown.for_view(view) {
                    self.dropdown.dismiss(self.engine.as_ref().unwrap());
                }

                if let Some(i) = self.by_view(view) {
                    if loading && i == self.active {
                        self.exit_fullscreen(ctx, None);
                    }

                    let tab = &mut self.tabs[i];
                    tab.loading = loading;
                    if loading {
                        tab.tooltip.clear();
                    } else if tab.find.open && !tab.find.query.is_empty() {
                        tab.search(self.engine.as_ref());
                    }
                } else if loading && let Some(panel) = self.extensions.panel_mut(view) {
                    panel.tooltip.clear();
                }
            }
            Event::UnhandledFind(view) => {
                if self.page_for_find_shortcut(ctx) == Some(view) && !self.blocked(ctx) {
                    self.open_find(ctx);
                }
            }
            Event::Find(view, index, total) => {
                if let Some(i) = self.by_view(view)
                    && !self.tabs[i].find.query.is_empty()
                {
                    self.tabs[i].find.result = total.map(|count| (index, count));
                }
            }
            Event::SelectedText(request, text) => self.find_selection(ctx, request, text),
            Event::Cursor(view, cursor) => {
                if let Some(i) = self.by_view(view) {
                    self.tabs[i].cursor = cursor;
                } else if let Some(panel) = self.extensions.panel_mut(view) {
                    panel.cursor = cursor;
                }
            }
            Event::Favicon(view, favicon) => {
                if let Some(i) = self.by_view(view) {
                    self.tabs[i].favicon = favicon.and_then(Favicon::from_tab);
                    if self.private {
                        return;
                    }

                    self.remember_favicon(i);
                    let tab = &self.tabs[i];
                    if let Some(icon) = &tab.favicon
                        && let Err(err) = self.history.set_icon(&tab.url, icon)
                    {
                        self.error = Some(format!("Could not save history icon. {err}"));
                    }
                }
            }
            Event::Hover(view, url) => {
                if let Some(i) = self.by_view(view) {
                    self.tabs[i].hover = url;
                }
            }
            Event::Tooltip(view, mut text) => {
                // Match Ladybird's limit on page-provided tooltip text.
                if let Some((end, _)) = text.char_indices().nth(2048) {
                    text.truncate(end);
                    text.push('…');
                }

                if let Some(i) = self.by_view(view) {
                    self.tabs[i].tooltip = text;
                } else if let Some(panel) = self.extensions.panel_mut(view) {
                    panel.tooltip = text;
                }
            }
            Event::Crash(view, crashed) => {
                if let Some(i) = self.by_view(view) {
                    if crashed && self.tabs[i].url == CLEAR_DATA {
                        self.close_data_dialog(i);
                        self.error = Some("The browsing data dialog stopped.".into());
                        return;
                    }

                    self.tabs[i].crashed = crashed;
                    if crashed {
                        self.tabs[i].tooltip.clear();
                        self.tabs[i].permissions = Default::default();
                        self.tabs[i].login = None;
                        self.tabs[i].find = Default::default();
                    }
                } else if crashed && self.remove_view(ctx, view).is_some() {
                    self.error = Some("The extension popup stopped.".into());
                }
            }
        }
    }

    fn dialog_open(&self) -> bool {
        self.bookmark_ui.browser_dialog()
            || self.closed_tabs_menu.is_some()
            || self.extensions.blocked()
    }

    fn blocked_by_chrome(&self, ctx: &Context) -> bool {
        self.tabs[self.active].permissions.pending()
            || self.dialog_open()
            || Popup::is_any_open(ctx)
    }

    fn blocked(&self, ctx: &Context) -> bool {
        self.dropdown.is_open() || self.blocked_by_chrome(ctx)
    }

    fn shortcuts(&mut self, ctx: &Context) {
        if self.fullscreen.is_some()
            && !self.dropdown.is_open()
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.exit_fullscreen(ctx, None);
            return;
        }

        if self.blocked(ctx) {
            self.left_down = false;
            return;
        }

        let mouse = ctx.input_mut(|i| tabs::mouse_shortcut(i, &mut self.left_down));
        let take = |m, key| ctx.input_mut(|i| i.consume_key(m, key));
        let ctrl = |key| take(Modifiers::COMMAND, key);

        if find::shortcut_pressed(ctx) {
            // Leave the key for the focused page. Ladybird returns it if unused.
            if self.page_for_find_shortcut(ctx).is_none() {
                ctrl(Key::F);
                self.focus_find = true;
            }
        } else if ctrl(history::SHORTCUT.0) {
            self.view_history(ctx);
        } else if ctrl(Key::J) {
            Popup::open_id(ctx, downloads::popup_id());
        } else if take(Modifiers::SHIFT, Key::F3)
            || take(Modifiers::COMMAND | Modifiers::SHIFT, Key::G)
        {
            self.find_again(ctx, Action::FindPrevious);
        } else if take(Modifiers::NONE, Key::F3) || ctrl(Key::G) {
            self.find_again(ctx, Action::FindNext);
        } else if self.tabs[self.active].find.open
            && !self.passwords.has_site_prompt()
            && take(Modifiers::NONE, Key::Escape)
        {
            if !ctx.memory(|m| m.had_focus_last_frame(Self::address_id())) {
                self.close_find(ctx);
            }
        } else if ctrl(Key::Comma) {
            self.open_settings();
        } else if history::clear_data_shortcut(ctx) {
            self.clear_data_settings(ctx);
        } else if ctrl(Key::L) || take(Modifiers::NONE, Key::F6) {
            self.focus_address = true;
        } else if take(Modifiers::COMMAND | Modifiers::SHIFT, Key::N) {
            self.open_private_window(None);
        } else if take(Modifiers::COMMAND | Modifiers::SHIFT, Key::T) {
            self.reopen(ctx, 0);
        } else if ctrl(Key::T) {
            self.new_tab();
        } else if ctrl(Key::W) || matches!(mouse, Some((PointerButton::Extra1, _))) {
            if self.active >= self.pinned {
                self.close(ctx, self.active);
            }
        } else if let Some((PointerButton::Extra2, pos)) = mouse {
            if !self.closed.is_empty() {
                self.closed_tabs_menu = Some(pos);
            }
        } else if take(Modifiers::COMMAND | Modifiers::SHIFT, Key::B) {
            self.toggle_bookmark_bar();
        } else if take(Modifiers::COMMAND | Modifiers::SHIFT, Key::O) {
            self.bookmark_ui.open_manager(ctx);
        } else if ctrl(Key::D) {
            self.bookmark(ctx);
        } else if ctrl(Key::F5)
            || (cfg!(target_os = "macos") && take(Modifiers::COMMAND | Modifiers::SHIFT, Key::R))
        {
            self.act(ctx, Action::HardReload);
        } else if ctrl(Key::R) || take(Modifiers::NONE, Key::F5) {
            self.act(ctx, Action::Reload);
        } else if take(Modifiers::ALT, Key::ArrowLeft)
            || (cfg!(target_os = "macos") && ctrl(Key::OpenBracket))
        {
            self.act(ctx, Action::Back);
        } else if take(Modifiers::ALT, Key::ArrowRight)
            || (cfg!(target_os = "macos") && ctrl(Key::CloseBracket))
        {
            self.act(ctx, Action::Forward);
        } else if take(Modifiers::ALT, Key::Home) {
            self.home(ctx);
        } else if take(Modifiers::CTRL | Modifiers::SHIFT, Key::Tab) {
            self.select((self.active + self.tabs.len() - 1) % self.tabs.len());
        } else if take(Modifiers::CTRL, Key::Tab) {
            self.select((self.active + 1) % self.tabs.len());
        } else if ctrl(Key::Equals) || ctrl(Key::Plus) {
            self.act(ctx, Action::ZoomIn);
        } else if ctrl(Key::Minus) {
            self.act(ctx, Action::ZoomOut);
        } else if ctrl(Key::Num0) {
            self.act(ctx, Action::ResetZoom);
        } else if !ctx.egui_wants_keyboard_input()
            && !self.passwords.has_site_prompt()
            && let (Some(engine), Some(view)) = (&self.engine, self.tabs[self.active].view)
        {
            self.extensions.shortcut(ctx, engine, view);
        }

        let address = Self::address_id();
        let tab = &self.tabs[self.active];
        let page_editing = self.focused
            && tab
                .view
                .zip(self.engine.as_ref())
                .is_some_and(|(view, engine)| engine.editing(view));
        if self.fullscreen.is_none()
            && !self.suggestions.is_open()
            && !self.passwords.has_site_prompt()
            && !self.extensions.sidebar_keyboard()
            && !page_editing
            && ctx.memory(|m| m.focused().is_none_or(|id| id == address))
            && autocomplete::take_plain_tab(ctx)
        {
            self.address.clear();
            self.focus_address = true;
            ctx.memory_mut(|m| m.request_focus(address));
        }
    }
}

impl eframe::App for Browser {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        if !self.private && self.bookmarks.writable {
            self.bookmark_ui.save(storage, &self.bookmarks.data);
        }
    }

    fn persist_egui_memory(&self) -> bool {
        false
    }

    fn logic(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        self.poll_extension_download(ctx);
        self.poll_sync(ctx);

        let interface = self.preferences.data.appearance.interface;
        if ctx.options(|o| o.theme_preference) != interface {
            ctx.set_theme(interface);
            ctx.request_repaint();
        }

        if let Some(engine) = &mut self.engine {
            engine.update_theme(ctx);
        }

        self.passwords.tick(
            ctx,
            self.tabs[self.active].is_local_settings() && self.settings.passwords_visible(),
            self.preferences.data.passwords,
        );

        for _ in 0..256 {
            let Some(engine) = &mut self.engine else {
                return;
            };

            match engine.poll(ctx) {
                Ok(Some(event)) => self.handle(ctx, frame, event),
                Ok(None) => return,
                Err(err) => {
                    self.error = Some(format!("{err:#}"));
                    self.passwords.dismiss_site();
                    self.engine = None;
                    self.dropdown = Default::default();
                    self.extensions = Default::default();
                    self.shown = None;
                    for tab in &mut self.tabs {
                        tab.crashed |= tab.view.is_some() || tab.requested;
                        tab.discarded = None;
                        tab.view = None;
                        tab.permissions = Default::default();
                        tab.login = None;
                        tab.find = Default::default();
                        tab.requested = false;
                        tab.loading = false;
                    }
                    if let Some(i) = self.tabs.iter().position(|tab| tab.url == CLEAR_DATA) {
                        self.close_data_dialog(i);
                    }

                    return;
                }
            }
        }
        ctx.request_repaint();
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let first_pass = ctx.current_pass_index() == 0;
        if first_pass {
            self.shortcuts(&ctx);

            // Handle menu requests after the click that would take focus away.
            if std::mem::take(&mut self.focus_find) {
                self.open_find(&ctx);
            }
        }

        self.update_fullscreen(&ctx);

        ui.spacing_mut().item_spacing.y = 0.;
        let blocked = self.blocked(&ctx) || self.suggestions.is_open();
        let editing = self.editing_chrome(&ctx);

        let tab = &self.tabs[self.active];
        let web_page = tab.view.is_some() && !tab.url.is_empty() && !tab.crashed;
        if (self.dropdown.is_open() || (web_page && !blocked && !ctx.egui_wants_keyboard_input()))
            && ctx.input(|i| i.key_pressed(Key::Tab))
        {
            // Cancel egui's queued focus move without consuming Ladybird's Tab or Shift+Tab.
            ctx.memory_mut(|m| m.move_focus(FocusDirection::None));
        }

        let (body, page, resizing) = if self.fullscreen.is_some() {
            (None, ui.max_rect(), false)
        } else {
            let (title_bar, body) = self.chrome(ui);
            let resizing = window::title_bar(ui, frame, title_bar);
            let mut body = ui.new_child(eframe::egui::UiBuilder::new().max_rect(body));
            self.find_bar(&mut body);
            let page = self.extensions.page_rect(body.available_rect_before_wrap());

            (Some(body), page, resizing)
        };

        self.wake(&ctx, self.active);
        let tab = &self.tabs[self.active];
        let focus_changed = ctx.input(|i| {
            i.events
                .iter()
                .any(|e| matches!(e, eframe::egui::Event::WindowFocused(_)))
        });
        let report = self.tabs_changed || self.shown != tab.view || focus_changed;
        let previous_size = self.viewport.0;

        let mut content = ui.new_child(eframe::egui::UiBuilder::new().max_rect(page));
        content.set_clip_rect(page);
        let mut forward = first_pass && !blocked && !resizing && !self.sidebar_hovered;
        if let Some(engine) = &self.engine
            && tab.view.is_some()
            && !tab.crashed
            && !blocked
        {
            forward &= !self
                .passwords
                .site_prompt(&content, engine, &mut self.tabs[self.active]);
        } else {
            self.passwords.dismiss_site();
        }

        let page_keys = !editing && self.passwords.page_keyboard(&ctx);
        if let Some(body) = body {
            self.extension_sidebar(&body, page, forward, page_keys);
        }

        self.page(&mut content, forward, page_keys);
        if report || previous_size != self.viewport.0 {
            self.report_window(&ctx);
        }

        if let Some(fullscreen) = &self.fullscreen {
            fullscreen.show_hint(&content);
        }

        if !self.manager_visible() {
            self.close_manager(&ctx);
        }
        self.extension_popup(ui, page_keys);
        self.extension_windows(&ctx);
        if let Some(engine) = &self.engine {
            self.dropdown.finish(engine);
        }

        self.extension_context_menu(ui, page);
        self.recently_closed_menu(ui);
        self.bookmark_dialogs(ui);
        self.bookmark_file_dialog(frame);
        self.passwords.file_dialog(frame);
        self.extension_dialogs(&ctx, frame);

        if let Some(engine) = &self.engine
            && !self.dialog_open()
            && !self.dropdown.is_open()
        {
            let tab = &mut self.tabs[self.active];
            tab.permissions.show(&ctx, engine, &tab.url);
        }

        if self.tabs_changed {
            self.save_tabs(self.preferences.data.session.is_some());
        }

        let name = if self.private {
            "Janua Private"
        } else {
            "Janua"
        };
        let title = format!("{} — {name}", self.tabs[self.active].label());
        if title != self.window_title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.window_title = title;
        }
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.passwords.lock();
        if self.private
            && let Some(engine) = self.engine.take()
        {
            engine.shutdown();
        }

        self.save_new_tab_url();
        if self.tabs_changed {
            self.save_tabs(self.preferences.data.session.is_some());
        }
    }
}

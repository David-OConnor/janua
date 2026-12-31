mod bookmarks;
mod chrome;
mod downloads;
mod extensions;
mod find;
mod icons;
mod menu;
mod passwords;
mod settings;
mod window;

use std::{
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use eframe::egui::{
    Context, CursorIcon, Id, Key, Modifiers, Popup, TextureHandle, Ui, ViewportCommand,
};

use crate::{
    bookmarks::Bookmarks,
    engine::{Action, CLEAR_DATA, Discarded, Engine, Event, Input},
    favicon::Favicon,
    navigation::{destination, same_site, saved_url},
    profile::{BookmarksBar, Preferences, Session, Store},
};

const SETTINGS: &str = "about:settings";
const EXTENSIONS: &str = "about:extensions";

#[derive(PartialEq)]
enum TabTarget {
    Current,
    NewFromBookmark,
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
        if self.url == EXTENSIONS {
            return Some(EXTENSIONS.into());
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

        if !self.title.is_empty() && self.title != self.url {
            return &self.title;
        }
        if self.url.is_empty() {
            return "New tab";
        }

        self.url.split_once("://").map_or(&self.url, |(_, tail)| {
            tail.split('/').next().unwrap_or(tail)
        })
    }
}

pub struct Browser {
    profile: PathBuf,
    private: bool,
    engine: Option<Engine>,
    tabs: Vec<Tab>,
    // The first `pinned` tabs stay on the left.
    pinned: usize,
    closed: Vec<(String, SystemTime)>,
    active: usize,
    next_id: u64,
    shown: Option<u64>,
    viewport: ([u32; 2], f32),
    focused: bool,
    input: Input,
    address: String,
    focus_address: bool,
    focus_find: bool,
    reveal_tab: bool,
    tab_strip_state: (f32, u64),
    tabs_changed: bool,
    preferences: Store<Preferences>,
    settings: settings::SettingsUi,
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
        ctx: &Context,
        profile: PathBuf,
        icon: TextureHandle,
        url: Option<String>,
        private: bool,
    ) -> Self {
        let (bookmarks, error) = Store::open(profile.join("bookmarks.json"));
        let (preferences, prefs_error) = Store::open(profile.join("preferences.json"));
        let mut browser = Self {
            passwords: passwords::PasswordUi::new(profile.join("passwords.db")),
            profile,
            private,
            engine: None,
            tabs: Vec::new(),
            pinned: 0,
            closed: Vec::new(),
            active: 0,
            next_id: 2,
            shown: None,
            viewport: ([0; 2], 0.),
            focused: false,
            input: Input::default(),
            address: String::new(),
            focus_address: true,
            focus_find: false,
            reveal_tab: false,
            tab_strip_state: (0., 0),
            tabs_changed: false,
            preferences,
            settings: Default::default(),
            extensions: Default::default(),
            bookmarks,
            bookmark_ui: Default::default(),
            error: error.or(prefs_error),
            icon,
            window_title: String::new(),
        };

        let prefs = &browser.preferences.data;
        let keep_spare = prefs.memory.keep_spare_web_content_process;
        let session = prefs.session.as_ref();
        let selected = session.map_or(0, |session| session.active);
        let addresses: Vec<_> = prefs
            .pinned_tabs
            .iter()
            .chain(session.into_iter().flat_map(|s| &s.tabs))
            .cloned()
            .collect();
        browser.pinned = prefs.pinned_tabs.len();
        for address in addresses {
            let i = browser.add_tab(false);
            browser.tabs[i].url = if matches!(address.as_str(), SETTINGS | EXTENSIONS) {
                address
            } else {
                saved_url(&address).unwrap_or_default()
            };
        }

        if let Some(text) = url {
            if !text.trim().eq_ignore_ascii_case(SETTINGS)
                && !text.trim().eq_ignore_ascii_case(CLEAR_DATA)
                && !text.trim().eq_ignore_ascii_case(EXTENSIONS)
            {
                browser.add_tab(true);
            }

            browser.navigate(ctx, &text);
        } else if browser.tabs.is_empty() {
            browser.new_tab();
        } else {
            browser.select(selected.min(browser.tabs.len() - 1));
        }

        if keep_spare
            || !browser.preferences.data.developer_extensions.is_empty()
            || browser
                .profile
                .join("Web/data/Extensions/InstalledExtensions.json")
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

    fn close(&mut self, index: usize) {
        self.tabs_changed = true;
        let tab = self.tabs.remove(index);

        if let Some(url) = tab.saved_address() {
            if self.closed.len() == 20 {
                self.closed.remove(0);
            }
            self.closed.push((url, SystemTime::now()));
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

    fn reopen(&mut self, ctx: &Context) {
        if let Some((url, _)) = self.closed.pop() {
            if !matches!(url.as_str(), SETTINGS | EXTENSIONS) {
                self.add_tab(true);
            }

            self.navigate(ctx, &url);
        }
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
        if let (Some(engine), Some(view)) = (&self.engine, self.tabs[index].view) {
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
        if prefs == self.preferences.data {
            return;
        }

        let old = &self.preferences.data;
        let update_engine = prefs.memory != old.memory
            || prefs.browsing.languages != old.browsing.languages
            || prefs.browsing.autoscroll != old.browsing.autoscroll;

        if let Err(err) = self.preferences.save(prefs) {
            self.error = Some(format!("Could not save preferences. {err:#}"));
        } else if update_engine && let Some(engine) = &mut self.engine {
            engine.set_settings(&self.preferences.data);
        }
    }

    fn save_tabs(&mut self, restore: bool) {
        let addresses = |tabs: &[Tab]| {
            tabs.iter()
                .map(|tab| tab.saved_address().unwrap_or_default())
                .collect()
        };

        let prefs = Preferences {
            pinned_tabs: addresses(&self.tabs[..self.pinned]),
            session: restore.then(|| Session {
                tabs: addresses(&self.tabs[self.pinned..]),
                active: self.active,
            }),
            ..self.preferences.data.clone()
        };
        self.tabs_changed = false;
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

    fn open_passwords(&mut self) {
        self.open_settings();
        if self.tabs[self.active].url == CLEAR_DATA {
            self.close_data_dialog(self.active);
        }
        self.settings.show_passwords();
    }

    fn open_extensions(&mut self, ctx: &Context) {
        self.save_new_tab_url();
        if let Some(index) = self.tabs.iter().position(|tab| tab.url == EXTENSIONS) {
            self.select(index);
            if self.tabs[index].crashed {
                self.open(ctx, index, EXTENSIONS.into(), None);
            }

            return;
        }

        let index = self.add_tab(true);
        self.open(ctx, index, EXTENSIONS.into(), None);
    }

    fn navigate(&mut self, ctx: &Context, text: &str) {
        if text.trim().eq_ignore_ascii_case(EXTENSIONS) {
            self.open_extensions(ctx);
            return;
        }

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
        let index = if target == TabTarget::NewFromBookmark {
            self.add_tab(self.preferences.data.browsing.focus_bookmark_tabs)
        } else if self.active < self.pinned && !current.is_empty() && !same_site(current, &url) {
            self.add_tab(true)
        } else {
            self.active
        };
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
        } else if matches!(action, Action::Reload) && !tab.url.is_empty() {
            self.navigate(ctx, &tab.url.clone());
        }
    }

    fn by_view(&self, view: u64) -> Option<usize> {
        self.tabs.iter().position(|t| t.view == Some(view))
    }

    fn close_data_dialog(&mut self, index: usize) {
        if let Some(view) = self.tabs[index].view {
            self.close_view(view);
        }

        self.tabs[index] = Tab {
            id: self.tabs[index].id,
            url: SETTINGS.into(),
            ..Default::default()
        };
        if index == self.active {
            self.select(index);
        }
    }

    fn can_discard(&self, view: u64) -> Option<usize> {
        let i = self.by_view(view)?;
        let tab = &self.tabs[i];
        let eligible = self
            .preferences
            .data
            .memory
            .discard_hidden_tabs_after_minutes
            != 0
            && i != self.active
            && i >= self.pinned
            && !tab.loading
            && !tab.crashed
            && (tab.url.starts_with("https://") || tab.url.starts_with("http://"));

        eligible.then_some(i)
    }

    fn handle(&mut self, ctx: &Context, frame: &eframe::Frame, event: Event) {
        match event {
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
                let views: Vec<_> = self.tabs.iter().map(|tab| tab.view).collect();
                engine.report_window(
                    &views,
                    self.active,
                    self.viewport.0,
                    ctx.input(|i| i.focused),
                );

                if i != self.active {
                    engine.show(view, false);
                }

                let tab = &mut self.tabs[i];
                if let Some(discarded) = tab.discarded.take() {
                    engine.restore(view, discarded);
                } else if tab.url == CLEAR_DATA {
                    engine.open_data_dialog(view);
                } else if !tab.url.is_empty() {
                    engine.load(view, &tab.url, tab.navigation.take().as_deref());
                }
            }
            Event::Open { url, navigation } => {
                let index = self.add_tab(self.preferences.data.browsing.focus_link_tabs);
                self.open(ctx, index, url, navigation);
            }
            Event::OpenPrivateWindow(url) => {
                if let Err(err) = window::open_private(&url) {
                    self.error = Some(format!("Could not open private window. {err:#}"));
                }
            }
            Event::Adopt { view, opener } if self.by_view(view).is_none() => {
                let activate = self.preferences.data.browsing.focus_link_tabs
                    && opener.is_some()
                    && opener == self.tabs[self.active].view;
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
            Event::Close(view) => {
                self.remove_view(view);
            }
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
                    self.engine.as_ref().unwrap().forget(discarded);
                    return;
                };

                let tab = &mut self.tabs[i];
                tab.discarded = Some(discarded);
                tab.view = None;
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
            Event::Url(view, url) => {
                if let Some(i) = self.by_view(view) {
                    // Ladybird inserts #privacy into history before showing the dialog.
                    if self.tabs[i].url == CLEAR_DATA && url == "about:settings#privacy" {
                        return;
                    }

                    if i == self.active && !ctx.memory(|m| m.has_focus(Self::address_id())) {
                        self.address.clone_from(&url);
                    }

                    let tab = &mut self.tabs[i];
                    if !same_site(&tab.url, &url) {
                        tab.favicon = None;
                        tab.pending_bookmark = None;
                    } else if !tab.loading && tab.url != url {
                        tab.pending_bookmark = None;
                    }

                    self.tabs_changed |= tab.url != url;
                    tab.url = url;
                } else {
                    self.extensions.window_url(view, &url);
                }
            }
            Event::Title(view, title) => {
                if let Some(i) = self.by_view(view) {
                    self.tabs[i].title = title.chars().take(256).collect();
                }
            }
            Event::History(view, back, forward) => {
                if let Some(i) = self.by_view(view) {
                    // Closing the dialog goes back to Ladybird's settings page.
                    if self.tabs[i].url == CLEAR_DATA && forward {
                        self.close_data_dialog(i);
                        return;
                    }

                    self.tabs[i].back = back;
                    self.tabs[i].forward = forward;
                }
            }
            Event::HistoryCleared(since_ns) => {
                let since = UNIX_EPOCH + Duration::from_nanos(since_ns.max(0) as u64);
                self.closed.retain(|(_, closed)| *closed < since);
            }
            Event::TimeRange(menu) => {
                let tab = &self.tabs[self.active];
                if tab.url == CLEAR_DATA
                    && tab.view == Some(menu.view)
                    && self.settings.time_range.is_none()
                {
                    self.settings.time_range = Some(menu);
                } else {
                    self.engine.as_ref().unwrap().choose_time_range(&menu, None);
                }
            }
            Event::Loading(view, loading) => {
                if let Some(i) = self.by_view(view) {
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
                    self.remember_favicon(i);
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
                        self.tabs[i].login = None;
                        self.tabs[i].find = Default::default();
                    }
                } else if crashed && self.remove_view(view).is_some() {
                    self.error = Some("The extension popup stopped.".into());
                }
            }
        }
    }

    fn blocked(&self, ctx: &Context) -> bool {
        self.bookmark_ui.is_open()
            || self.extensions.blocked()
            || self.settings.time_range.is_some()
            || Popup::is_any_open(ctx)
    }

    fn shortcuts(&mut self, ctx: &Context) {
        if self.blocked(ctx) {
            return;
        }

        let take = |m, key| ctx.input_mut(|i| i.consume_key(m, key));
        let ctrl = |key| take(Modifiers::COMMAND, key);

        if ctrl(Key::F) {
            self.focus_find = true;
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
        } else if take(Modifiers::COMMAND | Modifiers::SHIFT, Key::Delete) {
            self.clear_data_settings(ctx);
        } else if ctrl(Key::L) || take(Modifiers::NONE, Key::F6) {
            self.focus_address = true;
        } else if take(Modifiers::COMMAND | Modifiers::SHIFT, Key::T) {
            self.reopen(ctx);
        } else if ctrl(Key::T) {
            self.new_tab();
        } else if ctrl(Key::W) {
            if self.active >= self.pinned {
                self.close(self.active);
            }
        } else if take(Modifiers::COMMAND | Modifiers::SHIFT, Key::B) {
            self.toggle_bookmark_bar();
        } else if take(Modifiers::COMMAND | Modifiers::SHIFT, Key::O) {
            self.bookmark_ui.manage = true;
        } else if ctrl(Key::D) {
            self.bookmark();
        } else if ctrl(Key::R) || take(Modifiers::NONE, Key::F5) {
            self.act(ctx, Action::Reload);
        } else if take(Modifiers::ALT, Key::ArrowLeft) {
            self.act(ctx, Action::Back);
        } else if take(Modifiers::ALT, Key::ArrowRight) {
            self.act(ctx, Action::Forward);
        } else if take(Modifiers::COMMAND | Modifiers::SHIFT, Key::Tab) {
            self.select((self.active + self.tabs.len() - 1) % self.tabs.len());
        } else if ctrl(Key::Tab) {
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
    }
}

impl eframe::App for Browser {
    fn persist_egui_memory(&self) -> bool {
        false
    }

    fn logic(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        self.passwords.tick(
            ctx,
            self.tabs[self.active].is_local_settings() && self.settings.passwords_visible(),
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
                    self.settings.time_range = None;
                    self.extensions = Default::default();
                    self.shown = None;
                    for tab in &mut self.tabs {
                        tab.crashed |= tab.view.is_some() || tab.requested;
                        tab.discarded = None;
                        tab.view = None;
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

        ui.spacing_mut().item_spacing.y = 0.;
        let blocked = self.blocked(&ctx);
        let editing = self.editing_chrome(&ctx);
        let title_bar = self.chrome(ui);
        let resizing = window::title_bar(ui, frame, title_bar);
        self.find_bar(ui);

        self.wake(&ctx, self.active);
        let tab = &self.tabs[self.active];
        let focus_changed = ctx.input(|i| {
            i.events
                .iter()
                .any(|e| matches!(e, eframe::egui::Event::WindowFocused(_)))
        });
        if let Some(engine) = &self.engine
            && (self.tabs_changed || self.shown != tab.view || focus_changed)
        {
            let views: Vec<_> = self.tabs.iter().map(|tab| tab.view).collect();
            engine.report_window(
                &views,
                self.active,
                self.viewport.0,
                ctx.input(|i| i.focused),
            );
        }

        let page = self.extensions.page_rect(ui.available_rect_before_wrap());
        let mut content = ui.new_child(eframe::egui::UiBuilder::new().max_rect(page));
        content.set_clip_rect(page);
        let mut forward = first_pass && !blocked && !resizing;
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
        self.extension_sidebar(ui, page, forward, page_keys);
        self.page(&mut content, forward, page_keys);
        self.extension_popup(ui, page_keys);
        self.extension_windows(&ctx);
        self.extension_context_menu(ui, page);
        self.time_range_menu(ui);
        self.bookmark_dialogs(ui);
        self.bookmark_file_dialog(frame);
        self.passwords.file_dialog(frame);
        self.extension_dialogs(&ctx, frame);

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

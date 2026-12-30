mod chrome;
mod icons;

use std::path::PathBuf;

use eframe::egui::{Context, CursorIcon, Id, Key, Modifiers, TextureHandle, Ui, ViewportCommand};

use crate::{
    bookmarks::{Bookmark, Bookmarks},
    engine::{Action, Engine, Event, Input},
    navigation::destination,
};

#[derive(Default)]
struct Tab {
    // A local ID exists even before the Hub allocates a view.
    id: u64,
    view: Option<u64>,
    requested: bool,
    navigation: Option<String>,
    url: String,
    title: String,
    loading: bool,
    back: bool,
    forward: bool,
    crashed: bool,
    hover: String,
    favicon: Option<TextureHandle>,
    cursor: CursorIcon,
}

impl Tab {
    fn label(&self) -> &str {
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
    engine: Option<Engine>,
    tabs: Vec<Tab>,
    active: usize,
    next_id: u64,
    shown: Option<u64>,
    viewport: ([u32; 2], f32),
    focused: bool,
    input: Input,
    address: String,
    focus_address: bool,
    reveal_tab: bool,
    bookmarks: Bookmarks,
    edit: Option<(usize, Bookmark)>,
    error: Option<String>,
    icon: TextureHandle,
    window_title: String,
}

impl Browser {
    pub fn new(ctx: &Context, profile: PathBuf, icon: TextureHandle, url: Option<String>) -> Self {
        let (bookmarks, error) = Bookmarks::open(profile.join("bookmarks.json"));
        let mut browser = Self {
            profile,
            engine: None,
            tabs: vec![Tab {
                id: 2,
                ..Default::default()
            }],
            active: 0,
            next_id: 3,
            shown: None,
            viewport: ([0; 2], 0.),
            focused: false,
            input: Input::default(),
            address: String::new(),
            focus_address: true,
            reveal_tab: false,
            bookmarks,
            edit: None,
            error,
            icon,
            window_title: String::new(),
        };

        if let Some(text) = url {
            browser.navigate(ctx, &text);
        }

        browser
    }

    fn address_id() -> Id {
        Id::unique("address")
    }

    fn select(&mut self, index: usize) {
        self.active = index;
        self.tabs[index].hover.clear();
        self.tabs[index].cursor = CursorIcon::Default;
        self.address.clone_from(&self.tabs[index].url);
        self.focus_address = self.address.is_empty();
        self.reveal_tab = true;
    }

    fn new_tab(&mut self, activate: bool) -> usize {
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
        let tab = self.tabs.remove(index);
        if let (Some(engine), Some(view)) = (&mut self.engine, tab.view) {
            engine.close(view);
            if self.shown == Some(view) {
                self.shown = None;
            }
        }

        if self.tabs.is_empty() {
            self.new_tab(true);
        } else if index == self.active {
            self.select(index.min(self.tabs.len() - 1));
        } else if index < self.active {
            self.active -= 1;
        }
    }

    fn navigate(&mut self, ctx: &Context, text: &str) {
        match destination(text) {
            Ok(url) => {
                self.error = None;
                self.open(ctx, self.active, url, None);
            }
            Err(err) => {
                self.error = Some(err.to_string());
                self.focus_address = true;
            }
        }
    }

    fn open(&mut self, ctx: &Context, index: usize, url: String, navigation: Option<String>) {
        let engine = self
            .engine
            .get_or_insert_with(|| Engine::start(ctx.clone(), self.profile.join("Web")));
        let tab = &mut self.tabs[index];
        tab.url = url;
        tab.title.clear();
        tab.crashed = false;
        tab.loading = true;
        tab.hover.clear();
        tab.navigation = navigation;
        if index == self.active {
            self.address.clone_from(&tab.url);
            self.focus_address = false;
            ctx.memory_mut(|m| m.surrender_focus(Self::address_id()));
        }

        if let Some(view) = tab.view {
            engine.load(view, &tab.url, tab.navigation.take().as_deref());
        } else if !tab.requested {
            tab.requested = true;
            engine.create(tab.id, ctx.pixels_per_point());
        }
    }

    fn act(&mut self, ctx: &Context, action: Action) {
        let tab = &self.tabs[self.active];
        if let (Some(engine), Some(view)) = (&self.engine, tab.view) {
            engine.act(view, action);
        } else if matches!(action, Action::Reload) && !tab.url.is_empty() {
            self.navigate(ctx, &tab.url.clone());
        }
    }

    fn change_bookmark(&mut self, index: Option<usize>, entry: Option<Bookmark>) {
        if let Err(err) = self.bookmarks.change(index, entry) {
            self.error = Some(format!("Could not save bookmarks. {err:#}"));
        }
    }

    fn bookmark(&mut self) {
        let tab = &self.tabs[self.active];
        if tab.url.is_empty() {
            return;
        }

        if let Some(index) = self.bookmarks.find(&tab.url) {
            self.change_bookmark(Some(index), None);
        } else if destination(&tab.url).is_ok_and(|url| url == tab.url) {
            let entry = Bookmark {
                title: tab.label().chars().take(120).collect(),
                url: tab.url.clone(),
            };
            self.change_bookmark(None, Some(entry));
        } else {
            self.error = Some("This address cannot be saved.".into());
        }
    }

    fn by_view(&self, view: u64) -> Option<usize> {
        self.tabs.iter().position(|t| t.view == Some(view))
    }

    fn handle(&mut self, ctx: &Context, event: Event) {
        match event {
            Event::Created { request, view } => {
                let engine = self.engine.as_mut().unwrap();
                let Some(tab) = self.tabs.iter_mut().find(|t| t.id == request) else {
                    engine.close(view);
                    return;
                };

                tab.view = Some(view);
                tab.requested = false;
                engine.attach(view);
                engine.load(view, &tab.url, tab.navigation.take().as_deref());
            }
            Event::Open {
                url,
                activate,
                navigation,
            } => {
                if navigation.is_some() || url.starts_with("http://") || url.starts_with("https://")
                {
                    let index = self.new_tab(activate);
                    self.open(ctx, index, url, navigation);
                }
            }
            Event::Adopt(view) if self.by_view(view).is_none() => {
                let index = self.new_tab(true);
                self.focus_address = false;
                self.tabs[index].view = Some(view);
                self.engine.as_mut().unwrap().attach(view);
            }
            Event::Adopt(_) => {}
            Event::Notice(message) => self.error = Some(message),
            Event::Close(view) => {
                if let Some(i) = self.by_view(view) {
                    self.close(i);
                }
            }
            Event::Activate(view) => {
                if let Some(i) = self.by_view(view) {
                    self.select(i);
                }
            }
            Event::Url(view, url) => {
                if let Some(i) = self.by_view(view) {
                    if i == self.active && !ctx.memory(|m| m.has_focus(Self::address_id())) {
                        self.address.clone_from(&url);
                    }
                    self.tabs[i].url = url;
                }
            }
            Event::Title(view, title) => {
                if let Some(i) = self.by_view(view) {
                    self.tabs[i].title = title.chars().take(256).collect();
                }
            }
            Event::History(view, back, forward) => {
                if let Some(i) = self.by_view(view) {
                    self.tabs[i].back = back;
                    self.tabs[i].forward = forward;
                }
            }
            Event::Loading(view, loading) => {
                if let Some(i) = self.by_view(view) {
                    self.tabs[i].loading = loading;
                }
            }
            Event::Cursor(view, cursor) => {
                if let Some(i) = self.by_view(view) {
                    self.tabs[i].cursor = cursor;
                }
            }
            Event::Favicon(view, favicon) => {
                if let Some(i) = self.by_view(view) {
                    self.tabs[i].favicon = favicon;
                }
            }
            Event::Hover(view, url) => {
                if let Some(i) = self.by_view(view) {
                    self.tabs[i].hover = url;
                }
            }
            Event::Crash(view, crashed) => {
                if let Some(i) = self.by_view(view) {
                    self.tabs[i].crashed = crashed;
                }
            }
        }
    }

    fn shortcuts(&mut self, ctx: &Context) {
        if self.edit.is_some() || eframe::egui::Popup::is_any_open(ctx) {
            return;
        }

        let take = |m, key| ctx.input_mut(|i| i.consume_key(m, key));
        let ctrl = |key| take(Modifiers::COMMAND, key);
        if ctrl(Key::L) || take(Modifiers::NONE, Key::F6) {
            self.focus_address = true;
        } else if ctrl(Key::T) {
            self.new_tab(true);
        } else if ctrl(Key::W) {
            self.close(self.active);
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
        }
    }
}

impl eframe::App for Browser {
    fn logic(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        for _ in 0..256 {
            let Some(engine) = &mut self.engine else {
                return;
            };

            match engine.poll(ctx) {
                Ok(Some(event)) => self.handle(ctx, event),
                Ok(None) => return,
                Err(err) => {
                    self.error = Some(format!("{err:#}"));
                    self.engine = None;
                    self.shown = None;
                    for tab in &mut self.tabs {
                        tab.view = None;
                        tab.requested = false;
                        tab.loading = false;
                        tab.crashed = !tab.url.is_empty();
                    }
                    return;
                }
            }
        }
        ctx.request_repaint();
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let first_pass = ctx.current_pass_index() == 0;
        if first_pass {
            self.shortcuts(&ctx);
        }

        ui.spacing_mut().item_spacing.y = 0.;
        let blocked = self.edit.is_some() || eframe::egui::Popup::is_any_open(&ctx);
        let editing = ctx.memory(|m| m.has_focus(Self::address_id()));
        self.chrome(ui);
        self.page(ui, first_pass && !blocked, !editing);

        let title = format!("{} — Janua", self.tabs[self.active].label());
        if title != self.window_title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.window_title = title;
        }
    }
}

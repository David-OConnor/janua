use std::collections::VecDeque;

use eframe::egui::{
    self, Align, Atom, Button, Frame, Id, Key, Layout, Modifiers, Popup, PopupCloseBehavior,
    PopupKind, Rect, ScrollArea, Ui, menu::SubMenuButton, vec2,
};

use crate::{
    engine::{
        Action, Engine, PasteMode,
        extensions::menus::{ContextMenu, LinkAction, Menu},
    },
    navigation::dictionary_url,
    ui::{
        Browser, ClosedTab,
        icons::{self, Icon},
        menu::menu_style,
        theme::palette,
    },
};

enum TabAction {
    Close,
    Reopen(usize),
    Refresh,
    Scroll(Key),
    Search(String),
    Dictionary(String),
}

pub(super) struct TabMenu<'a> {
    pinned: bool,
    closed: &'a VecDeque<ClosedTab>,
    action: Option<TabAction>,
}

pub(in crate::ui) struct OpenMenu {
    pub data: ContextMenu,
    chrome: Option<Id>,
    shown: bool,
    search_engine: Option<String>,
    action: Option<TabAction>,
}

impl OpenMenu {
    pub fn page(data: ContextMenu, search_engine: Option<String>) -> Self {
        Self {
            data,
            chrome: None,
            shown: false,
            search_engine,
            action: None,
        }
    }

    pub fn refresh(&mut self, menu: Menu) {
        let menus = &mut self.data.menus;
        if let Some(previous) = menus.iter_mut().find(|m| m.id == menu.id) {
            *previous = menu;
        } else {
            menus.push(menu);
        }
    }

    fn draw(&mut self, ui: &mut Ui, engine: &mut Engine) {
        self.shown = true;

        if let Some(url) = &self.data.link_url {
            link_items(ui, engine, &self.data, url);
        }

        if self.data.editable || self.data.can_copy {
            edit_items(ui, engine, &self.data);
        }

        if let Some(text) = &self.data.lookup_text {
            let lookup = |ui: &mut Ui, label: &str, provider: Option<&str>| {
                ui.add_enabled(provider.is_some(), Button::new(label))
                    .on_disabled_hover_text("Choose a search engine in Settings.")
                    .on_hover_ui(|ui| {
                        if let Some(name) = provider {
                            ui.strong(name);
                        }
                        ui.add(egui::Label::new(text).truncate());
                    })
                    .clicked()
            };

            if lookup(ui, "Search", self.search_engine.as_deref()) {
                self.action = Some(TabAction::Search(text.clone()));
                ui.close();
            }

            if lookup(ui, "Dictionary", Some("Merriam-Webster")) {
                self.action = Some(TabAction::Dictionary(text.clone()));
                ui.close();
            }
        }

        for menu in &self.data.menus {
            if menu.items.is_empty() {
                continue;
            }

            ui.push_id(&menu.id, |ui| {
                ui.add_space(5.);
                let header = Frame::new()
                    .fill(palette(ui).bar)
                    .inner_margin(egui::Margin::symmetric(9, 4))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(&menu.name)
                                .strong()
                                .color(palette(ui).ink),
                        );
                    });
                let rect = header.response.rect;
                ui.painter()
                    .hline(rect.x_range(), rect.top(), (2., palette(ui).muted));

                items(ui, engine, self.data.view, menu, None);
            });
        }
    }
}

fn page_menu<'a>(ui: &Ui, id: Id, pos: egui::Pos2, open: &'a mut bool) -> Popup<'a> {
    Popup::new(id, ui.ctx().clone(), pos, ui.layer_id())
        .kind(PopupKind::Menu)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .layout(Layout::top_down_justified(Align::Min))
        .style(menu_style)
        .open_bool(open)
}

fn scroll_menu(ui: &mut Ui, width: f32, height: f32, contents: impl FnOnce(&mut Ui)) {
    let margins = Frame::popup(ui.style()).total_margin().sum();
    ui.set_width(width);
    ui.set_max_height((height - margins.y).max(0.));
    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);

    ScrollArea::vertical().show(ui, contents);
}

impl ClosedTab {
    fn menu_button(&self, ui: &mut Ui) -> egui::Response {
        let title = if self.title.trim().is_empty() {
            &self.url
        } else {
            &self.title
        };

        let size = vec2(16., 16.);
        let icon = match self.favicon.as_ref().and_then(|f| f.texture(ui.ctx())) {
            Some(texture) => egui::Image::new((texture.id(), size)).into(),
            None => Atom::paint(size, |ui, args| {
                icons::draw(
                    ui.painter(),
                    args.rect.center(),
                    Icon::Globe,
                    args.fallback_text_color,
                    0.8,
                );
            }),
        };

        ui.add(Button::new((icon, title.as_str())).truncate())
            .on_hover_text(&self.url)
    }
}

fn closed_tab_list(
    ui: &mut Ui,
    closed: &VecDeque<ClosedTab>,
    width: f32,
    height: f32,
) -> Option<usize> {
    let mut selected = None;
    scroll_menu(ui, width, height, |ui| {
        for (index, tab) in closed.iter().enumerate() {
            if tab.menu_button(ui).clicked() {
                selected = Some(index);
                ui.close();
            }
        }
    });

    selected
}

impl TabMenu<'_> {
    fn recently_closed_tabs(&mut self, ui: &mut Ui) {
        let screen = ui.ctx().content_rect();
        let row = ui.available_rect_before_wrap();
        let margin = Frame::popup(ui.style()).total_margin();
        let gap = margin.right + egui::menu::MenuConfig::default().submenu_gap;
        let left = row.left() - screen.left() - gap;
        let right = screen.right() - row.right() - gap;
        let width = (left.max(right) - margin.sum().x).clamp(90., 300.);

        // egui only flips a submenu to the left if it fits vertically, too.
        let height = if right >= width + margin.sum().x {
            screen.height()
        } else {
            let above = row.top() + ui.spacing().interact_size.y - screen.top();
            let below = screen.bottom() - row.top();

            above.max(below)
        };

        let button = Button::new("Recently closed tabs")
            .shortcut_text(("M1+M5", SubMenuButton::arrow_atom(None)));

        SubMenuButton::from_button(button).ui(ui, |ui| {
            if let Some(index) = closed_tab_list(ui, self.closed, width, height) {
                self.action = Some(TabAction::Reopen(index));
            }
        });
    }

    fn draw(&mut self, ui: &mut Ui) {
        if ui
            .add_enabled(
                !self.pinned,
                Button::new("Close tab").shortcut_text(command_key!("W or M1+M4")),
            )
            .clicked()
        {
            self.action = Some(TabAction::Close);
        }

        ui.add_enabled_ui(!self.closed.is_empty(), |ui| {
            self.recently_closed_tabs(ui);
        });

        if ui
            .add(Button::new("Refresh page").shortcut_text(command_key!("R")))
            .clicked()
        {
            self.action = Some(TabAction::Refresh);
        }

        for (label, key) in [("Scroll to top", Key::Home), ("Scroll to bottom", Key::End)] {
            if ui
                .add(Button::new(label).shortcut_text(key.name()))
                .clicked()
            {
                self.action = Some(TabAction::Scroll(key));
            }
        }

        if self.action.is_some() {
            ui.close();
        }
    }
}

fn edit_items(ui: &mut Ui, engine: &mut Engine, menu: &ContextMenu) {
    let item =
        |ui: &mut Ui, label, shortcut| ui.add(Button::new(label).shortcut_text(shortcut)).clicked();

    if menu.editable
        && (item(ui, "Cut", command_key!("X"))
            || ui.input(|i| i.events.contains(&egui::Event::Cut)))
    {
        engine.act(menu.view, Action::Cut);
        ui.close();
    }

    if item(ui, "Copy", command_key!("C")) || ui.input(|i| i.events.contains(&egui::Event::Copy)) {
        engine.act(menu.view, Action::Copy);
        ui.close();
    }

    if !menu.editable {
        return;
    }

    if item(ui, "Paste", command_key!("V"))
        || ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Paste(_))))
    {
        engine.paste(menu.view, PasteMode::Formatted);
        ui.close();
    }

    if item(ui, "Paste and Match Style", command_key!("Shift+V"))
        || ui.input_mut(|i| i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::V))
    {
        engine.paste(menu.view, PasteMode::PlainText);
        ui.close();
    }

    if item(ui, "Select All", command_key!("A"))
        || ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::A))
    {
        engine.act(menu.view, Action::SelectAll);
        ui.close();
    }
}

fn link_items(ui: &mut Ui, engine: &Engine, menu: &ContextMenu, url: &str) {
    let action = |ui: &mut Ui, title: &str, action| {
        if ui.button(title).clicked() {
            engine.link_action(menu, action);
            ui.close();
        }
    };

    action(ui, "Open Link in New Tab", LinkAction::NewTab);
    if !engine.is_private() {
        action(ui, "Open Link in New Window", LinkAction::NewWindow);
    }
    action(ui, "Open Link in Private Window", LinkAction::PrivateWindow);
    ui.separator();

    let (label, text) = if let Some(email) = url.strip_prefix("mailto:") {
        ("Copy Email Address", email)
    } else if let Some(number) = url.strip_prefix("tel:") {
        ("Copy Phone Number", number)
    } else {
        ("Copy Link", url)
    };
    if ui.button(label).clicked() {
        ui.ctx().copy_text(text.to_owned());
        ui.close();
    }

    action(ui, "Download Linked File", LinkAction::Download);
    action(ui, "Save Link As…", LinkAction::SaveAs);
}

fn items(ui: &mut Ui, engine: &Engine, view: u64, menu: &Menu, parent: Option<u64>) {
    for item in menu.items.iter().filter(|item| item.parent == parent) {
        if item.kind == "separator" {
            ui.separator();
            continue;
        }

        ui.add_enabled_ui(item.enabled, |ui| {
            if menu.items.iter().any(|child| child.parent == Some(item.id)) {
                ui.menu_button(&item.title, |ui| {
                    items(ui, engine, view, menu, Some(item.id))
                });
                return;
            }

            let hit = match item.kind.as_str() {
                "checkbox" => {
                    let mut checked = item.checked;
                    ui.checkbox(&mut checked, &item.title)
                }
                "radio" => ui.radio(item.checked, &item.title),
                _ => ui.button(&item.title),
            };
            if hit.clicked() {
                engine.click_extension_item(view, item.id, ui.input(|i| i.modifiers));
                ui.close();
            }
        });
    }
}

pub(in crate::ui) fn chrome_items(
    ui: &mut Ui,
    menu: &mut Option<OpenMenu>,
    engine: &mut Engine,
    view: u64,
    button: Option<&str>,
) {
    let id = ui.scope_id().with((view, button));
    if menu.as_ref().is_none_or(|m| m.chrome != Some(id)) {
        if let Some(previous) = menu.take() {
            engine.hide_extension_menu(previous.data.view, previous.data.request);
        }

        *menu = Some(OpenMenu {
            data: ContextMenu {
                view,
                request: engine.extension_menu_items(view, button),
                position: egui::Vec2::ZERO,
                page_actions: false,
                editable: false,
                can_copy: false,
                lookup_text: None,
                link_url: None,
                menus: vec![],
            },
            chrome: Some(id),
            shown: false,
            search_engine: None,
            action: None,
        });
    }

    menu.as_mut().unwrap().draw(ui, engine);
}

impl OpenMenu {
    pub(super) fn show_page(
        &mut self,
        ui: &Ui,
        engine: &mut Engine,
        page: Rect,
        tab: Option<&mut TabMenu<'_>>,
    ) {
        let tab = tab.filter(|_| self.data.page_actions);

        if self.chrome.is_some()
            || (tab.is_none()
                && !self.data.editable
                && !self.data.can_copy
                && self.data.lookup_text.is_none()
                && self.data.link_url.is_none()
                && self.data.menus.iter().all(|m| m.items.is_empty()))
        {
            return;
        }

        let mut open = true;
        let anchor = page.min + self.data.position / ui.ctx().pixels_per_point();
        let id = Id::unique(("web_menu", self.data.view, self.data.request));
        let width = if self.data.editable { 270. } else { 240. };

        page_menu(ui, id, anchor, &mut open).show(|ui| {
            scroll_menu(ui, width, ui.ctx().content_rect().height(), |ui| {
                if let Some(tab) = tab {
                    tab.draw(ui);
                }

                self.draw(ui, engine);
            });
        });
        self.shown = open;
    }
}

impl Browser {
    pub(in crate::ui) fn recently_closed_menu(&mut self, ui: &Ui) {
        let Some(pos) = self.closed_tabs_menu else {
            return;
        };

        let ctx = ui.ctx();
        let mut open = !self.closed.is_empty();
        let menu = page_menu(ui, Id::unique("closed_tabs"), pos, &mut open);
        let selected = menu
            .show(|ui| closed_tab_list(ui, &self.closed, 300., ctx.content_rect().height()))
            .and_then(|r| r.inner);

        if !open {
            self.closed_tabs_menu = None;
        }
        if let Some(index) = selected {
            self.reopen(ctx, index);
        }
    }

    pub(in crate::ui) fn extension_context_menu(&mut self, ui: &Ui, page: Rect) {
        let (Some(menu), Some(engine)) = (&mut self.extensions.menu, &mut self.engine) else {
            return;
        };

        let view = menu.data.view;
        let mut tab = TabMenu {
            pinned: self.active < self.pinned,
            closed: &self.closed,
            action: None,
        };

        if Some(view) == self.tabs[self.active].view {
            menu.show_page(ui, engine, page, Some(&mut tab));
        }

        if std::mem::take(&mut menu.shown) {
            return;
        }

        engine.hide_extension_menu(view, menu.data.request);
        let action = menu.action.take().or(tab.action);
        self.extensions.menu = None;

        let url = match action {
            Some(TabAction::Close) => return self.close(ui.ctx(), self.active),
            Some(TabAction::Reopen(index)) => return self.reopen(ui.ctx(), index),
            Some(TabAction::Refresh) => return self.act(ui.ctx(), Action::Reload),
            Some(TabAction::Scroll(key)) => return self.input.press_key(engine, view, key),
            Some(TabAction::Search(text)) => self.preferences.data.search.query_url(&text),
            Some(TabAction::Dictionary(text)) => dictionary_url(&text),
            None => return,
        };

        match url {
            Ok(url) => {
                let index = self.add_tab(true);
                self.open(ui.ctx(), index, url, None);
            }
            Err(err) => self.error = Some(err.to_string()),
        }
    }
}

pub(super) mod menus;
mod panels;
mod prompts;
mod toolbar;
mod windows;

use std::collections::VecDeque;

use eframe::egui::{Context, Key, Modifiers};
use panels::{Panel, Popover};
use windows::PopupWindow;

use super::{Browser, permissions::Permissions};
use crate::{
    engine::{
        Engine,
        extensions::{Action, Event, Prompt, WindowRequest},
    },
    profile::DeveloperExtension,
};

// The Hub only exposes installed-extension controls through this privileged page.
pub(super) const MANAGER_URL: &str = "about:extensions";

#[derive(Default)]
pub(super) struct Extensions {
    pub(super) manager_request: Option<u64>,
    pub(super) manager_failed: bool,
    manager: Option<Panel>,
    pub(super) menu: Option<menus::OpenMenu>,
    actions: Vec<Action>,
    shortcuts: Vec<String>,
    prompts: VecDeque<Prompt>,
    trusted: bool,
    choose_file: bool,
    pub(super) choose_manifest: bool,
    developer: Option<(DeveloperExtension, Prompt)>,
    popup: Option<Popover>,
    windows: Vec<PopupWindow>,
    anchor: eframe::egui::Pos2,
    sidebars: Vec<Panel>,
    visible_sidebar: Option<u64>,
    sidebar_keyboard: bool,
}

impl Extensions {
    pub(super) fn cancel_request(&mut self, request: u64) {
        if self.prompts.front().is_some_and(|p| p.request == request) {
            self.trusted = false;
        }

        self.prompts.retain(|p| p.request != request);
        for window in &mut self.windows {
            window.permissions.cancel(request);
        }
    }

    pub(super) fn window_permissions(&mut self, view: u64) -> Option<&mut Permissions> {
        self.windows
            .iter_mut()
            .find(|w| w.panel.view == view)
            .map(|w| &mut w.permissions)
    }

    pub(super) fn manager_view(&self) -> Option<u64> {
        self.manager.as_ref().map(|panel| panel.view)
    }

    pub(super) fn has_action(&self, id: &str) -> bool {
        self.actions.iter().any(|action| action.id == id)
    }

    // Even the local new tab page needs an owner view for toolbar actions.
    pub(super) fn needs_tab(&self) -> bool {
        !self.actions.is_empty() || !self.shortcuts.is_empty()
    }

    pub(super) fn blocked(&self) -> bool {
        self.popup.is_some()
            || !self.prompts.is_empty()
            || self.choose_file
            || self.choose_manifest
            || self.developer.is_some()
            || self.menu.is_some()
    }

    pub(super) fn sidebar_keyboard(&self) -> bool {
        self.visible_sidebar.is_some() && self.sidebar_keyboard
    }

    pub(super) fn focus_page(&mut self) {
        self.sidebar_keyboard = false;
    }

    pub(super) fn panel_mut(&mut self, view: u64) -> Option<&mut Panel> {
        self.sidebars
            .iter_mut()
            .chain(&mut self.manager)
            .chain(self.popup.iter_mut().map(|p| &mut p.panel))
            .chain(self.windows.iter_mut().map(|w| &mut w.panel))
            .find(|p| p.view == view)
    }

    pub(super) fn shortcut(&self, ctx: &Context, engine: &Engine, view: u64) {
        'shortcuts: for shortcut in &self.shortcuts {
            let mut parts = shortcut.rsplit('+');
            let Some(key) = parts.next().and_then(Key::from_name) else {
                continue;
            };

            let mut modifiers = Modifiers::NONE;
            for part in parts {
                modifiers |= match part {
                    "Alt" => Modifiers::ALT,
                    "Ctrl" => Modifiers::COMMAND,
                    "MacCtrl" => Modifiers::CTRL,
                    "Shift" => Modifiers::SHIFT,
                    _ => continue 'shortcuts,
                };
            }
            if ctx.input_mut(|i| {
                i.events.iter().any(|event| matches!(event,
                    eframe::egui::Event::Key {key: k, pressed: true, repeat: false, modifiers: m, ..}
                    if *k == key && m.matches_exact(modifiers)
                )) && i.consume_key(modifiers, key)
            }) {
                engine.extension_command(view, shortcut);
                break;
            }
        }
    }
}

impl Browser {
    fn removal_view(&self) -> Option<u64> {
        let tab = &self.tabs[self.active];
        if tab.url == super::HISTORY && !tab.loading && !tab.crashed {
            return tab.view;
        }

        self.extensions
            .manager_view()
            .filter(|_| self.manager_visible())
    }

    pub(super) fn extension_event(&mut self, ctx: &Context, event: Event) {
        let owner = self.tabs[self.active].view;
        let removal_view = self.removal_view();
        let engine = self.engine.as_mut().unwrap();
        let ext = &mut self.extensions;
        match event {
            Event::ChooseFile => ext.choose_file = true,
            Event::Prompt(prompt) => {
                if prompt.confirm_view.is_some() && prompt.confirm_view != removal_view {
                    engine.answer_extension(&prompt, false);
                    return;
                }

                ext.prompts.push_back(prompt);
            }
            Event::Actions(actions) => ext.actions = actions,
            Event::Shortcuts(keys) => ext.shortcuts = keys,
            Event::ContextMenu(menu) => {
                if let Some(previous) = ext.menu.take() {
                    engine.hide_extension_menu(previous.data.view, previous.data.request);
                }

                let search_engine = self.preferences.data.search.engine.clone();
                ext.menu = Some(menus::OpenMenu::page(menu, search_engine));
            }
            Event::MenuWord(view, request, word) => {
                if let Some(menu) = &mut ext.menu
                    && menu.data.view == view
                    && menu.data.request == request
                {
                    menu.data.lookup_text = Some(word);
                }
            }
            Event::MenuItems(request, menus) => {
                if let Some(menu) = &mut ext.menu
                    && menu.data.request == request
                {
                    menu.data.menus = menus;
                }
            }
            Event::RefreshMenu(view, request, update) => {
                if let Some(menu) = &mut ext.menu
                    && menu.data.view == view
                    && menu.data.request == request
                {
                    menu.refresh(update);
                }
            }
            Event::OpenPopup {
                view,
                owner: tab,
                id,
                size,
            } => {
                if Some(tab) != owner {
                    engine.dismiss_popup(view);
                    return;
                }

                ext.dismiss_popup(engine);
                engine.attach(view);
                engine.show(view, true);
                ext.popup = Some(Popover::new(view, tab, id, size));
            }
            Event::ResizePopup(view, size) => {
                if let Some(popup) = &mut ext.popup
                    && popup.panel.view == view
                {
                    popup.size = size;
                }
            }
            Event::ShowPopup(view) => {
                if let Some(popup) = &mut ext.popup
                    && popup.panel.view == view
                {
                    popup.ready = true;
                }
            }
            Event::ClosePopup(view) => {
                if ext
                    .popup
                    .as_ref()
                    .is_some_and(|popup| popup.panel.view == view)
                {
                    ext.dismiss_popup(engine);
                }
            }
            Event::OpenSidebar(view, id) => {
                engine.attach(view);
                engine.show(view, true);
                ext.sidebars.push(Panel::new(view, id));
                ext.visible_sidebar = Some(view);
                ext.sidebar_keyboard = false;
                engine.sidebar_opened(view);
            }
            Event::ShowSidebar(view, visible) => {
                engine.show(view, visible);
                if visible {
                    ext.visible_sidebar = Some(view);
                } else if ext.visible_sidebar == Some(view) {
                    engine.focus(view, false);
                    ext.visible_sidebar = None;
                }
                ext.sidebar_keyboard = false;
            }
            Event::CloseSidebar(view) => ext.close_sidebar(engine, view),
            Event::OpenWindow {
                key,
                view,
                name,
                origin,
                size,
                focused,
            } => ext
                .windows
                .push(PopupWindow::new(key, view, name, origin, size, focused)),
            Event::Window(request, action) => {
                let result = self.extension_window(ctx, action);
                self.report_window(ctx);
                self.engine
                    .as_ref()
                    .unwrap()
                    .answer_window(request, result.map(|()| None));
            }
        }
    }

    fn extension_window(
        &mut self,
        ctx: &Context,
        action: WindowRequest,
    ) -> Result<(), &'static str> {
        const GONE: &str = "The tab is gone";

        match action {
            WindowRequest::Activate(view) => self.activate_view(ctx, view).ok_or(GONE)?,
            WindowRequest::Pin(view, pinned) => {
                let i = self.by_view(view).ok_or(GONE)?;
                if (i < self.pinned) != pinned {
                    self.toggle_pin(i);
                }
            }
            WindowRequest::Close(view) => self.remove_view(ctx, view).ok_or(GONE)?,
            WindowRequest::RemoveWindow(key) => {
                self.remove_popup(|window| window.key == key)
                    .ok_or("No such popup window")?;
            }
            WindowRequest::Move(moves) => {
                for (view, to) in moves {
                    let from = self.by_view(view).ok_or(GONE)?;
                    let to = to.min(self.tabs.len() - 1);
                    if (from < self.pinned) != (to < self.pinned) {
                        return Err("Cannot move across pinned tabs");
                    }

                    self.move_tab(from, to);
                }
            }
        }

        Ok(())
    }
}

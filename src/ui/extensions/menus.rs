use eframe::egui::{self, Id, Popup, PopupKind, Rect, Ui};

use crate::{
    engine::{
        Engine,
        extensions::menus::{ContextMenu, Menu},
    },
    ui::{Browser, menu::menu_style},
};

pub(in crate::ui) struct OpenMenu {
    pub data: ContextMenu,
    chrome: Option<Id>,
    shown: bool,
}

impl OpenMenu {
    pub fn page(data: ContextMenu) -> Self {
        Self {
            data,
            chrome: None,
            shown: false,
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

    fn draw(&mut self, ui: &mut Ui, engine: &Engine) {
        self.shown = true;
        for menu in &self.data.menus {
            if menu.items.is_empty() {
                continue;
            }

            if self.chrome.is_some() {
                ui.separator();
            }
            ui.push_id(&menu.id, |ui| {
                ui.weak(&menu.name);
                items(ui, engine, self.data.view, menu, None);
            });
        }
    }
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
                menus: vec![],
            },
            chrome: Some(id),
            shown: false,
        });
    }

    menu.as_mut().unwrap().draw(ui, engine);
}

impl Browser {
    pub(in crate::ui) fn extension_context_menu(&mut self, ui: &Ui, page: Rect) {
        let (Some(menu), Some(engine)) = (&mut self.extensions.menu, &self.engine) else {
            return;
        };

        let mut open = std::mem::take(&mut menu.shown);
        if menu.chrome.is_none()
            && Some(menu.data.view) == self.tabs[self.active].view
            && menu.data.menus.iter().any(|m| !m.items.is_empty())
        {
            open = true;
            let anchor = page.min + menu.data.position / ui.ctx().pixels_per_point();
            Popup::new(
                Id::unique(("web_menu", menu.data.view, menu.data.request)),
                ui.ctx().clone(),
                anchor,
                ui.layer_id(),
            )
            .kind(PopupKind::Menu)
            .style(menu_style)
            .open_bool(&mut open)
            .show(|ui| {
                ui.set_width(240.);
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                menu.draw(ui, engine);
            });
            menu.shown = false;
        }

        if !open {
            engine.hide_extension_menu(menu.data.view, menu.data.request);
            self.extensions.menu = None;
        }
    }
}

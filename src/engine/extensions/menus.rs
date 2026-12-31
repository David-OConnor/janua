use anyhow::Result;
use eframe::egui::{Modifiers, Vec2, vec2};

use super::{Engine, Reader, SERVER, Wire, header, server};
use crate::engine::input;

pub struct ContextMenu {
    pub view: u64,
    pub request: u64,
    pub position: Vec2,
    pub page_actions: bool,
    pub editable: bool,
    pub can_copy: bool,
    pub lookup_text: Option<String>,
    pub link_url: Option<String>,
    pub menus: Vec<Menu>,
}

#[repr(u8)]
pub enum LinkAction {
    NewTab = 1,
    NewWindow = 2,
    PrivateWindow = 3,
    Download = 4,
    SaveAs = 5,
}

pub struct Menu {
    pub id: String,
    pub name: String,
    pub items: Vec<Item>,
}

pub struct Item {
    pub id: u64,
    pub parent: Option<u64>,
    pub kind: String,
    pub title: String,
    pub enabled: bool,
    pub checked: bool,
}

impl Menu {
    pub(in crate::engine) fn read(r: &mut Reader) -> Result<Self> {
        let id = r.text()?;
        let name = r.text()?;
        let mut items = Vec::new();
        for _ in 0..r.u32()? {
            items.push(Item {
                id: r.u64()?,
                parent: if r.u8()? != 0 { Some(r.u64()?) } else { None },
                kind: r.text()?,
                title: r.text()?,
                enabled: r.u8()? != 0,
                checked: r.u8()? != 0,
            });
        }

        Ok(Self { id, name, items })
    }

    pub(in crate::engine) fn list(r: &mut Reader) -> Result<Vec<Self>> {
        (0..r.u32()?).map(|_| Self::read(r)).collect()
    }
}

impl ContextMenu {
    pub(in crate::engine) fn read(view: u64, request: u64, mut r: Reader) -> Result<Self> {
        let page = r.u8()? == 0; // ContextMenuKind::Page
        let position = vec2(r.u32()? as i32 as f32, r.u32()? as i32 as f32);
        let editable = r.u8()? != 0;
        let has_selection = r.u8()? != 0;
        let selected = (r.u8()? != 0).then(|| r.text()).transpose()?;

        let lookup = if r.u8()? != 0 {
            let text = r.text()?;
            if r.u8()? != 0 {
                r.skip_text()?;
                r.take(4)?;
                if r.u8()? != 0 {
                    r.take(4)?;
                }
                r.take(3)?;
            }
            if r.u8()? != 0 {
                r.take(8)?;
            }

            Some(text)
        } else {
            None
        };

        r.take(8)?; // Dictionary lookup position
        if r.u8()? != 0 {
            r.skip_utf16()?;
        }
        for _ in 0..r.u32()? {
            r.skip_utf16()?;
        }

        r.take(2)?;
        let link_url = if r.u8()? != 0 { Some(r.url()?) } else { None };
        if r.u8()? != 0 {
            r.skip_url()?; // Resource URL
        }
        r.u8()?; // Image can be copied
        if r.u8()? != 0 {
            if r.u8()? != 0 {
                r.skip_url()?; // Media URL
            }
            r.take(9)?; // Media flags
            if r.u8()? != 0 {
                r.take(8)?;
            }
        }
        if r.u8()? != 0 {
            r.skip_text()?;
        }

        let hide_defaults = r.u8()? != 0;
        let menus = Menu::list(&mut r)?;
        let lookup_text = selected
            .filter(|s| !s.trim().is_empty())
            .or(lookup)
            .filter(|s| !hide_defaults && s.contains(char::is_alphanumeric));

        Ok(Self {
            view,
            request,
            position,
            page_actions: page && !editable && !has_selection && !hide_defaults,
            editable: page && editable && !hide_defaults,
            can_copy: has_selection && !hide_defaults,
            lookup_text,
            link_url: if hide_defaults { None } else { link_url },
            menus,
        })
    }
}

impl Engine {
    pub fn link_action(&self, menu: &ContextMenu, action: LinkAction) {
        self.view(server::CONTEXT_MENU_NAVIGATION_ACTION, menu.view, |b| {
            b.put(menu.request);
            b.put(0u8); // Link
            b.put(action as u8);
        });
    }

    pub fn extension_menu_items(&mut self, view: u64, button: Option<&str>) -> u64 {
        let request = self.request_id();
        let id = if button.is_some() {
            server::EXTENSION_BUTTON_MENU_ITEMS
        } else {
            server::TAB_MENU_ITEMS
        };
        let mut data = header(SERVER, id, request);
        data.put(view);
        data.put(request);
        if let Some(id) = button {
            data.put(id);
        }
        self.send(data);

        request
    }

    pub fn click_extension_item(&self, view: u64, item: u64, modifiers: Modifiers) {
        self.view(server::CLICK_EXTENSION_MENU_ITEM, view, |b| {
            b.put(item);
            b.put(input::modifiers(modifiers));
        });
    }

    pub fn hide_extension_menu(&self, view: u64, request: u64) {
        self.view(server::HIDE_EXTENSION_MENU, view, |b| b.put(request));
    }
}

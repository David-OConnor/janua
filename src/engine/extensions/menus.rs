use anyhow::{Result, ensure};
use eframe::egui::{Modifiers, Vec2, vec2};

use super::{Engine, Reader, SERVER, Wire, header, server};
use crate::engine::input;

pub struct ContextMenu {
    pub view: u64,
    pub request: u64,
    pub position: Vec2,
    pub menus: Vec<Menu>,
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

fn skip_url(r: &mut Reader) -> Result<()> {
    if r.u8()? != 0 {
        r.skip_text()?;
        ensure!(r.u8()? == 0, "Blob URL in context menu");
    }

    Ok(())
}

impl ContextMenu {
    pub(in crate::engine) fn read(view: u64, request: u64, mut r: Reader) -> Result<Self> {
        r.u8()?; // Page, link, image or media
        let position = vec2(r.u32()? as i32 as f32, r.u32()? as i32 as f32);
        r.take(2)?; // Editable, selection
        if r.u8()? != 0 {
            r.skip_text()?;
        }

        if r.u8()? != 0 {
            r.skip_text()?; // Dictionary lookup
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
        }
        r.take(8)?;
        if r.u8()? != 0 {
            r.utf16()?;
        }
        for _ in 0..r.u32()? {
            r.utf16()?;
        }

        r.take(2)?;
        skip_url(&mut r)?;
        skip_url(&mut r)?;
        r.u8()?;
        if r.u8()? != 0 {
            skip_url(&mut r)?;
            r.take(9)?; // Media flags
            if r.u8()? != 0 {
                r.take(8)?;
            }
        }
        if r.u8()? != 0 {
            r.skip_text()?;
        }
        r.u8()?; // Hide default items
        let menus = Menu::list(&mut r)?;

        Ok(Self {
            view,
            request,
            position,
            menus,
        })
    }
}

impl Engine {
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

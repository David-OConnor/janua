use anyhow::{Result, bail, ensure};
use eframe::egui::{Rect, pos2, vec2};

use super::{
    Engine,
    messages::client,
    wire::{CLIENT, Reader, Wire, header},
};

pub struct SelectMenu {
    pub request: u64,
    pub view: u64,
    pub rect: Rect,
    pub items: Vec<SelectItem>,
    pub selected: Option<usize>,
}

pub enum SelectItem {
    Option {
        id: u32,
        label: String,
        disabled: bool,
        grouped: bool,
    },
    Group(String),
    Separator,
}

impl SelectMenu {
    pub(super) fn read(request: u64, mut r: Reader<'_>) -> Result<Self> {
        let view = r.u64()?;
        let min = pos2(r.u32()? as i32 as f32, r.u32()? as i32 as f32);
        let size = vec2(r.u32()? as f32, r.u32()? as f32);
        r.take(4)?; // Font size
        let mut menu = Self {
            request,
            view,
            rect: Rect::from_min_size(min, size),
            items: Vec::new(),
            selected: None,
        };

        for _ in 0..r.u32()? {
            match r.u8()? {
                0 => menu.read_option(&mut r, false)?,
                1 => {
                    menu.items.push(SelectItem::Group(r.utf16()?));
                    for _ in 0..r.u32()? {
                        menu.read_option(&mut r, true)?;
                    }
                }
                2 => menu.items.push(SelectItem::Separator),
                _ => bail!("Unknown select item"),
            }
        }
        ensure!(!menu.items.is_empty(), "Empty select menu");

        Ok(menu)
    }

    fn read_option(&mut self, r: &mut Reader<'_>, grouped: bool) -> Result<()> {
        let id = r.u32()?;
        let label = r.utf16()?;
        r.skip_utf16()?; // Value
        if r.u8()? != 0 {
            self.selected = Some(self.items.len());
        }

        self.items.push(SelectItem::Option {
            id,
            label,
            disabled: r.u8()? != 0,
            grouped,
        });

        Ok(())
    }
}

impl Engine {
    pub fn answer_dropdown(&self, request: u64, choice: Option<u32>) {
        let mut reply = header(CLIENT, client::REQUEST_SELECT_DROPDOWN + 1, request);
        reply.put(choice.is_some());
        if let Some(id) = choice {
            reply.put(id);
        }
        self.send(reply);
    }
}

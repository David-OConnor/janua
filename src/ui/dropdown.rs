use eframe::egui::{
    Align, Button, FocusDirection, Frame, Id, Key, Label, Layout, Modifiers, Popup,
    PopupCloseBehavior, Rect, RectAlign, RichText, ScrollArea, Ui, vec2,
};

use super::{menu::menu_style, theme::palette};
use crate::engine::{Engine, SelectItem, SelectMenu};

const ROW: f32 = 26.;

#[derive(Default)]
pub(super) struct Dropdown {
    menu: Option<SelectMenu>,
    shown: bool,
}

impl Dropdown {
    pub fn is_open(&self) -> bool {
        self.menu.is_some()
    }

    pub fn for_view(&self, view: u64) -> bool {
        self.menu.as_ref().is_some_and(|m| m.view == view)
    }

    pub fn open(&mut self, engine: &Engine, menu: SelectMenu) {
        if self.is_open() {
            engine.answer_dropdown(menu.request, None);
            return;
        }

        self.menu = Some(menu);
    }

    pub fn cancel(&mut self, request: u64) {
        if self.menu.as_ref().is_some_and(|m| m.request == request) {
            self.menu = None;
        }
    }

    pub fn dismiss(&mut self, engine: &Engine) {
        if let Some(menu) = self.menu.take() {
            engine.answer_dropdown(menu.request, None);
        }
    }

    // A hidden or closed view must not leave a pending request.
    pub fn finish(&mut self, engine: &Engine) {
        if !std::mem::take(&mut self.shown) {
            self.dismiss(engine);
        }
    }

    pub fn show(&mut self, ui: &Ui, engine: &Engine, view: u64, page: Rect) {
        let Some(menu) = self.menu.as_mut().filter(|m| m.view == view) else {
            return;
        };

        let ctx = ui.ctx();
        let bounds = page.intersect(ctx.content_rect());
        let anchor = (menu.rect / ctx.pixels_per_point()).translate(page.min.to_vec2());
        if !bounds.is_positive() || !anchor.intersects(bounds) || !ui.input(|i| i.focused) {
            return;
        }

        let margin = Frame::popup(ui.style()).total_margin().sum();
        let width = anchor.width().max(190.).min(bounds.width());
        let left = anchor.left().min(bounds.right() - width).max(bounds.left());
        let anchor = anchor.translate(vec2(left - anchor.left(), 0.));

        let above = anchor.top() - bounds.top();
        let below = bounds.bottom() - anchor.bottom();
        let rows = ((above.max(below) - margin.y) / ROW)
            .floor()
            .max(1.)
            .min(menu.items.len() as f32);
        let align = if rows * ROW + margin.y <= below || below >= above {
            RectAlign::BOTTOM_START
        } else {
            RectAlign::TOP_START
        };

        let mut open = true;
        let mut choice = None;
        Popup::new(Id::unique("web_select"), ctx.clone(), anchor, ui.layer_id())
            .align(align)
            .align_alternatives(&[])
            .width(width)
            .layout(Layout::top_down_justified(Align::Min))
            .style(menu_style)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .open_bool(&mut open)
            .show(|ui| {
                ui.set_width((width - margin.x).max(1.));
                choice = menu.list(ui, rows);
            });

        if !open || choice.is_some() {
            engine.answer_dropdown(menu.request, choice);
            self.menu = None;
        } else {
            self.shown = true;
        }
    }
}

impl SelectItem {
    fn choice(&self) -> Option<u32> {
        match self {
            Self::Option {
                id,
                disabled: false,
                ..
            } => Some(*id),
            _ => None,
        }
    }

    fn row(&self, ui: &mut Ui, selected: bool) -> Option<u32> {
        let size = vec2(ui.available_width(), ROW);
        match self {
            Self::Option {
                id,
                label,
                disabled,
                grouped,
            } => {
                let text = if *grouped {
                    format!("    {label}")
                } else {
                    label.clone()
                };
                let button = Button::selectable(selected, text).truncate().min_size(size);
                if ui
                    .add_enabled(!disabled, button)
                    .on_hover_text(label)
                    .clicked()
                {
                    return Some(*id);
                }
            }
            Self::Group(label) => {
                let label = Label::new(RichText::new(label).strong())
                    .truncate()
                    .halign(Align::Min);
                ui.add_sized(size, label);
            }
            Self::Separator => {
                let (_, rect) = ui.allocate_space(size);
                ui.painter()
                    .hline(rect.x_range(), rect.center().y, (1., palette(ui).line));
            }
        }

        None
    }
}

impl SelectMenu {
    fn navigate(&mut self, ui: &Ui) -> bool {
        let pressed = |key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        let enabled = |&i: &usize| self.items[i].choice().is_some();

        let count = self.items.len();
        let next = if pressed(Key::ArrowDown) {
            (self.selected.map_or(0, |i| i + 1)..count).find(enabled)
        } else if pressed(Key::ArrowUp) {
            (0..self.selected.unwrap_or(count)).rev().find(enabled)
        } else if pressed(Key::Home) {
            (0..count).find(enabled)
        } else if pressed(Key::End) {
            (0..count).rev().find(enabled)
        } else {
            return false;
        };

        ui.memory_mut(|m| m.move_focus(FocusDirection::None));
        self.selected = next.or(self.selected);

        true
    }

    fn list(&mut self, ui: &mut Ui, rows: f32) -> Option<u32> {
        if ui.input(|i| i.key_pressed(Key::Tab)) {
            ui.memory_mut(|m| m.move_focus(FocusDirection::None));
            ui.close();

            return None;
        }

        let reveal = self.navigate(ui);
        if ui.input(|i| i.key_pressed(Key::Enter) || i.key_pressed(Key::Space))
            && let Some(id) = self.selected.and_then(|i| self.items[i].choice())
        {
            return Some(id);
        }

        ui.spacing_mut().item_spacing.y = 0.;
        let mut scroll = ScrollArea::vertical()
            .min_scrolled_height(rows * ROW)
            .max_height(rows * ROW)
            .animated(false);
        if ui.is_sizing_pass() {
            let first = self.selected.unwrap_or(0) as f32 - (rows / 2.).floor();
            scroll = scroll
                .vertical_scroll_offset(first.clamp(0., self.items.len() as f32 - rows) * ROW);
        }

        scroll
            .show_rows(ui, ROW, self.items.len(), |ui, range| {
                if reveal && let Some(i) = self.selected {
                    let y = ui.max_rect().top() + (i as f32 - range.start as f32) * ROW;
                    ui.scroll_to_rect(
                        Rect::from_x_y_ranges(ui.max_rect().x_range(), y..=y + ROW),
                        None,
                    );
                }

                range
                    .into_iter()
                    .find_map(|i| self.items[i].row(ui, self.selected == Some(i)))
            })
            .inner
    }
}

use std::ops::Range;

use eframe::egui::{
    self, Align, Color32, DragAndDrop, Event, InputState, Layout, PointerButton, Pos2, Rect,
    ScrollArea, Sense, Ui, UiBuilder, pos2, vec2,
};

use super::{
    Browser,
    chrome::caption,
    icons::{self, Icon},
    theme::palette,
};
use crate::profile::TabWidth;

const GOLD: Color32 = Color32::from_rgb(255, 190, 76);
const TAB_HEIGHT: f32 = 34.;
const TAB_SPACING: f32 = 4.;
const PINNED_WIDTH: f32 = 38.;
const CLOSE_WIDTH: f32 = 29.;

pub(super) fn mouse_shortcut(
    input: &mut InputState,
    left_down: &mut bool,
) -> Option<(PointerButton, Pos2)> {
    use PointerButton::{Extra1, Extra2, Primary};

    // Both presses can arrive in one frame. Their order matters.
    let mut shortcut = None;
    for event in &input.events {
        match event {
            Event::PointerButton {
                button: Primary,
                pressed,
                ..
            } => *left_down = *pressed,
            Event::PointerButton {
                button: button @ (Extra1 | Extra2),
                pressed: true,
                pos,
                ..
            } if *left_down => shortcut = Some((*button, *pos)),
            Event::WindowFocused(false) => *left_down = false,
            _ => {}
        }
    }

    let (button, pos) = shortcut?;

    // Cancel the pending click on any browser control under the pointer.
    input.pointer = Default::default();
    input.events.retain(|event| {
        !matches!(event, Event::PointerButton { button: b, .. } if *b == Primary || *b == button)
    });

    // Release any earlier press outside the page so it won't activate a link.
    input.events.push(Event::PointerButton {
        pos: pos2(-1., -1.),
        button: Primary,
        pressed: false,
        modifiers: input.modifiers,
    });

    Some((button, pos))
}

pub(super) struct TabGrab {
    offset: f32,
}

#[derive(Clone, Copy)]
struct TabDrag {
    from: usize,
    to: usize,
    position: f32,
    released: bool,
}

impl TabDrag {
    // Preview the order without moving tabs until release.
    fn slot(self, i: usize) -> usize {
        if i == self.from {
            self.to
        } else if self.from < i && i <= self.to {
            i - 1
        } else if self.to <= i && i < self.from {
            i + 1
        } else {
            i
        }
    }
}

pub(super) fn tab_button(ui: &Ui, rect: Rect, icon: Icon, label: &str, enabled: bool) -> bool {
    let (sense, color) = if enabled {
        (Sense::click(), Color32::from_rgb(238, 243, 249))
    } else {
        (Sense::hover(), palette(ui).muted)
    };
    let hit = ui.interact(rect, ui.scope_id().with(label), sense);
    if enabled && hit.hovered() {
        ui.painter()
            .rect_filled(rect, 5, Color32::from_white_alpha(25));
    }
    icons::draw(ui.painter(), rect.center(), icon, color, 1.);

    hit.on_hover_text(label).clicked()
}

fn horizontal_strip(
    ui: &mut Ui,
    name: &str,
    rect: Rect,
    range: Range<usize>,
    width: f32,
    draw: impl FnOnce(&mut Ui, Range<usize>, f32, Rect) -> Option<Rect>,
) {
    // Windows can restore a minimized window before enforcing its minimum size.
    if rect.width() <= 0. {
        return;
    }

    let count = range.len() as f32;
    let overflow = count > 1. && (width + TAB_SPACING) * count - TAB_SPACING > rect.width();
    let inset = if overflow {
        vec2((rect.width() / 6.).min(28.), 0.)
    } else {
        egui::Vec2::ZERO
    };

    let inner = rect.shrink2(inset);
    let width = width.min(inner.width());
    let stride = width + TAB_SPACING;
    let content_width = stride * count - TAB_SPACING + 2. * inset.x;

    // Accept wheel input across the whole strip, including the arrows.
    let mut row = ui.new_child(
        UiBuilder::new()
            .id_salt(name)
            .max_rect(rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    row.set_clip_rect(rect);
    row.style_mut().always_scroll_the_only_direction = true;
    row.spacing_mut().item_spacing.x = 0.;
    row.spacing_mut().scroll.bar_width = 4.;
    row.spacing_mut().scroll.bar_inner_margin = 0.;
    row.spacing_mut().scroll.fade.strength = 0.;
    row.spacing_mut().scroll.kinetic.rubber_band = false;

    ScrollArea::horizontal()
        .min_scrolled_width(0.)
        .auto_shrink([false, false])
        .animated(ui.ctx().dragged_id().is_none())
        .show_viewport(&mut row, |tabs, visible| {
            if overflow {
                let left = rect.with_max_x(inner.left());
                let right = rect.with_min_x(inner.right());
                let before = visible.left().clamp(0., stride);
                let after = (content_width - visible.right()).clamp(0., stride);

                for (button, icon, label, delta) in [
                    (left, Icon::Left, "Scroll tabs left", before),
                    (right, Icon::Right, "Scroll tabs right", -after),
                ] {
                    let button = button.shrink2(vec2(2., 4.));
                    if tab_button(tabs, button, icon, label, delta.abs() > 0.5) {
                        tabs.scroll_with_delta(vec2(delta, 0.));
                    }
                }
            }

            tabs.shrink_clip_rect(inner);
            let size = vec2(content_width, tabs.available_height());
            let (row, _) = tabs.allocate_exact_size(size, Sense::hover());
            let row = row.shrink2(inset).with_min_y(rect.top() + 5.);

            if let Some(tab) = draw(tabs, range, width, row) {
                tabs.scroll_to_rect(tab.expand2(inset), None);
            }
        });
}

fn vertical_strip(
    ui: &mut Ui,
    name: &str,
    rect: Rect,
    range: Range<usize>,
    draw: impl FnOnce(&mut Ui, Range<usize>, f32, Rect) -> Option<Rect>,
) {
    let mut column = ui.new_child(UiBuilder::new().id_salt(name).max_rect(rect));
    column.set_clip_rect(rect);
    column.spacing_mut().scroll.kinetic.rubber_band = false;
    column.spacing_mut().scroll.fade.strength = 0.;
    column.spacing_mut().item_spacing.y = 0.;

    ScrollArea::vertical()
        .min_scrolled_height(0.)
        .auto_shrink([false, false])
        .animated(ui.ctx().dragged_id().is_none())
        .show(&mut column, |tabs| {
            let height = (TAB_HEIGHT + TAB_SPACING) * range.len() as f32 - TAB_SPACING;
            let (_, row) = tabs.allocate_space(vec2(tabs.available_width(), height));
            if let Some(tab) = draw(tabs, range, TAB_HEIGHT, row) {
                tabs.scroll_to_rect(tab, None);
            }
        });
}

fn scroll_while_dragging(ui: &Ui, axis: usize, pos: f32, row: Rect) {
    let clip = ui.clip_rect();
    let edge = 24.;
    let direction = if pos < clip.min[axis] + edge && row.min[axis] < clip.min[axis] {
        1.
    } else if pos > clip.max[axis] - edge && row.max[axis] > clip.max[axis] {
        -1.
    } else {
        return;
    };

    let dt = ui.input(|i| i.stable_dt.min(0.05));
    let mut delta = egui::Vec2::ZERO;
    delta[axis] = direction * 550. * dt;
    ui.scroll_with_delta(delta);
}

impl Browser {
    fn tab_drag(
        &self,
        ui: &Ui,
        range: &Range<usize>,
        row: Rect,
        extent: f32,
        axis: usize,
    ) -> Option<TabDrag> {
        let ctx = ui.ctx();
        let id = ctx.dragged_id().or_else(|| ctx.drag_stopped_id())?;
        let from = range
            .clone()
            .find(|&i| ui.scope_id().with(self.tabs[i].id) == id)?;
        let hit = ctx.read_response(id)?;
        let released = hit.drag_stopped_by(PointerButton::Primary);
        if !released && !hit.dragged_by(PointerButton::Primary) {
            return None;
        }

        let pointer = hit.interact_pointer_pos()?;
        let offset = if let Some(grab) = DragAndDrop::payload::<TabGrab>(ctx) {
            grab.offset
        } else {
            let origin = ui.input(|i| i.pointer.press_origin())?;
            let over_close = from >= self.pinned
                && hit.rect.width() > 2. * CLOSE_WIDTH
                && origin.x >= hit.rect.right() - CLOSE_WIDTH;
            if over_close || (pointer[axis] - origin[axis]).abs() < 4. {
                return None;
            }

            let offset = origin[axis] - hit.rect.min[axis];
            DragAndDrop::set_payload(ctx, TabGrab { offset });

            offset
        };

        if !released {
            scroll_while_dragging(ui, axis, pointer[axis], row);
        }

        let visible = row.intersect(ui.clip_rect());
        let position = (pointer[axis] - offset).clamp(
            visible.min[axis],
            (visible.max[axis] - extent).max(visible.min[axis]),
        );
        let stride = extent + TAB_SPACING;
        let slot = ((position - row.min[axis]) / stride).round() as usize;
        let to = range.start + slot.min(range.len() - 1);

        Some(TabDrag {
            from,
            to,
            position,
            released,
        })
    }

    pub(super) fn tab_strip(&mut self, ui: &mut Ui, area: Rect, vertical: bool) -> f32 {
        let pinned_count = self.pinned;
        let count = self.tabs.len() - pinned_count;
        let axis = usize::from(vertical);
        let minimum = match self.preferences.data.appearance.minimum_tab_width {
            TabWidth::Small => 112.,
            TabWidth::Medium => 152.,
            TabWidth::Large => 192.,
        };
        let mut select = None;
        let mut close = None;
        let mut pin = None;
        let mut reorder = None;

        let mut draw_tabs = |ui: &mut Ui, range: Range<usize>, extent: f32, row: Rect| {
            let mut reveal = None;
            let stride = extent + TAB_SPACING;
            let drag = self.tab_drag(ui, &range, row, extent, axis);
            reorder = drag.or(reorder);

            let source = drag.map(|d| d.from);
            let moving = drag.filter(|d| !d.released);
            let duration = if moving.is_some() { 0.1 } else { 0. };

            // Paint the moving tab last so it passes over its neighbors.
            let start = range.start;
            for i in range.filter(|&i| Some(i) != source).chain(source) {
                let tab = &self.tabs[i];
                let pinned = i < self.pinned;
                let slot = drag.map_or(i, |d| d.slot(i)) - start;
                let animation = ui.scope_id().with(("slot", i));
                let position = ui
                    .ctx()
                    .animate_value_with_time(animation, slot as f32, duration);
                let mut rect = row;
                rect.min[axis] = match moving {
                    Some(d) if i == d.from => d.position,
                    _ => row.min[axis] + position * stride,
                };
                rect.max[axis] = rect.min[axis] + extent;
                let compact = rect.width() <= 2. * CLOSE_WIDTH;
                let hit = ui.interact(rect, ui.scope_id().with(tab.id), Sense::click_and_drag());

                let active = source.unwrap_or(self.active) == i;
                let over_close = !pinned
                    && !compact
                    && drag.is_none()
                    && hit
                        .hover_pos()
                        .is_some_and(|p| p.x >= rect.right() - CLOSE_WIDTH);
                self.paint_tab(ui, &hit, i, vertical, active, over_close);

                let can_unload = self.unloadable(i);
                hit.context_menu(|ui| {
                    if ui
                        .button(if pinned { "Unpin tab" } else { "Pin tab" })
                        .clicked()
                    {
                        pin = Some(i);
                        ui.close();
                    }
                    if ui.button("Close tab").clicked() {
                        close = Some(i);
                        ui.close();
                    }

                    let mute = if tab.muted { "Unmute tab" } else { "Mute tab" };
                    let loaded = tab.view.is_some() && !tab.crashed && !tab.is_settings();
                    let mute = ui.add_enabled(loaded, egui::Button::new(mute)).clicked();
                    let unload = ui
                        .add_enabled(can_unload, egui::Button::new("Unload tab"))
                        .clicked();
                    if let (Some(engine), Some(view)) = (&mut self.engine, tab.view) {
                        if mute {
                            engine.toggle_mute(view);
                            ui.close();
                        } else if unload {
                            engine.check_unload(view, pinned);
                            ui.close();
                        }

                        super::extensions::menus::chrome_items(
                            ui,
                            &mut self.extensions.menu,
                            engine,
                            view,
                            None,
                        );
                    }
                });

                if hit.middle_clicked() || hit.clicked() && over_close {
                    close = Some(i);
                } else if hit.clicked() {
                    select = Some(i);
                }

                if active && moving.is_none() {
                    let state = (ui.clip_rect().size(), extent, tab.id);
                    if self.reveal_tab
                        || self.tab_strip_state != state
                        || hit.drag_stopped()
                        || select == Some(i)
                    {
                        reveal = Some(rect);
                    }
                    self.tab_strip_state = state;
                }

                if drag.is_none() {
                    if let Some(capture) = tab.permissions.capture_label() {
                        hit.on_hover_text(format!("{}\n{capture}", tab.label()));
                    } else {
                        hit.on_hover_text(tab.label());
                    }
                }
            }

            reveal
        };

        let add = if vertical {
            let add = area.with_max_y(area.top() + TAB_HEIGHT);
            let tabs = area.with_min_y(add.bottom() + TAB_SPACING);
            let pinned_height =
                (pinned_count as f32 * (TAB_HEIGHT + TAB_SPACING)).min(if count > 0 {
                    tabs.height() * 0.5
                } else {
                    tabs.height()
                });
            let split = tabs.top() + pinned_height;
            if pinned_count > 0 {
                vertical_strip(
                    ui,
                    "vertical pinned",
                    tabs.with_max_y(split - TAB_SPACING),
                    0..pinned_count,
                    &mut draw_tabs,
                );
            }
            if count > 0 {
                vertical_strip(
                    ui,
                    "vertical tabs",
                    tabs.with_min_y(split),
                    pinned_count..pinned_count + count,
                    draw_tabs,
                );
            }

            add
        } else {
            let space = area.width() - 42.;
            let pinned_width = (pinned_count as f32 * (PINNED_WIDTH + TAB_SPACING))
                .min(if count > 0 { space * 0.5 } else { space });
            let width =
                ((space - pinned_width) / count.max(1) as f32 - TAB_SPACING).clamp(minimum, 216.);
            let split = area.left() + pinned_width;
            let right = (split + (width + TAB_SPACING) * count as f32).min(area.right() - 40.);
            if pinned_count > 0 {
                horizontal_strip(
                    ui,
                    "pinned",
                    area.with_max_x(split),
                    0..pinned_count,
                    PINNED_WIDTH,
                    &mut draw_tabs,
                );
            }
            if count > 0 {
                horizontal_strip(
                    ui,
                    "tabs",
                    area.with_min_x(split).with_max_x(right),
                    pinned_count..pinned_count + count,
                    width,
                    draw_tabs,
                );
            }

            Rect::from_center_size(pos2(right + 19., area.center().y + 1.), vec2(30., 30.))
        };

        if let Some(i) = close {
            self.close(ui.ctx(), i);
        } else if let Some(i) = pin {
            self.toggle_pin(i);
        } else if let Some(drag) = reorder {
            if drag.from != self.active {
                self.select(drag.from);
            }
            if drag.released && drag.from != drag.to {
                self.move_tab(drag.from, drag.to);
            }
        } else if let Some(i) = select {
            self.select(i);
        }

        let create = if add.width() > 70. {
            let hit = ui.interact(add, ui.scope_id().with("new tab"), Sense::click());
            if hit.hovered() {
                ui.painter()
                    .rect_filled(add, 7., Color32::from_white_alpha(25));
            }
            icons::draw(
                ui.painter(),
                add.left_center() + vec2(15., 0.),
                Icon::Plus,
                Color32::WHITE,
                1.,
            );
            caption(
                ui,
                add.with_min_x(add.left() + 30.),
                "New tab",
                Color32::WHITE,
            );

            hit.on_hover_text(command_key!("New tab  ·  ", "T"))
                .clicked()
        } else {
            tab_button(ui, add, Icon::Plus, command_key!("New tab  ·  ", "T"), true)
        };
        if create {
            self.new_tab();
        }

        add.right()
    }

    fn paint_tab(
        &self,
        ui: &Ui,
        hit: &egui::Response,
        i: usize,
        vertical: bool,
        active: bool,
        over_close: bool,
    ) {
        let tab = &self.tabs[i];
        let pinned = i < self.pinned;
        let rect = hit.rect;
        let compact = rect.width() <= 2. * CLOSE_WIDTH;
        let close_at = rect.right_center() - vec2(15., 0.);
        let colors = palette(ui);
        let color = if active {
            colors.ink
        } else if tab.discarded.is_some() {
            Color32::from_rgb(162, 180, 200)
        } else {
            Color32::from_rgb(238, 243, 249)
        };
        let p = ui.painter();
        let fill = if active {
            colors.bar
        } else if self.private {
            Color32::from_white_alpha(if hit.hovered() { 44 } else { 20 })
        } else if hit.hovered() {
            Color32::from_rgb(51, 78, 111)
        } else {
            Color32::from_rgb(32, 57, 91)
        };
        let corners = if vertical {
            egui::CornerRadius::same(7)
        } else {
            egui::CornerRadius {
                nw: 7,
                ne: 7,
                sw: 0,
                se: 0,
            }
        };
        p.rect_filled(rect, corners, fill);
        if active && ui.visuals().dark_mode {
            let accent = if vertical {
                rect.with_max_x(rect.left() + 3.).shrink2(vec2(0., 6.))
            } else {
                rect.with_max_y(rect.top() + 3.).shrink2(vec2(6., 0.))
            };
            p.rect_filled(accent, 2., colors.blue);
        }

        let marker = if compact {
            rect.center()
        } else {
            rect.left_center() + vec2(15., 0.)
        };
        if tab.loading {
            egui::Spinner::new()
                .size(13.)
                .color(if active { colors.blue } else { GOLD })
                .paint_at(ui, Rect::from_center_size(marker, vec2(14., 14.)));
        } else if let Some(icon) = tab
            .favicon
            .as_ref()
            .and_then(|icon| icon.texture(ui.ctx()))
            .or_else(|| (tab.url.is_empty() || tab.is_settings()).then_some(&self.icon))
        {
            p.image(
                icon.id(),
                Rect::from_center_size(marker, vec2(16., 16.)),
                Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                Color32::WHITE,
            );
        } else {
            icons::draw(
                p,
                marker,
                Icon::Globe,
                if active {
                    colors.blue
                } else {
                    Color32::from_rgb(206, 217, 231)
                },
                0.8,
            );
        }

        if tab.muted {
            let badge = if compact {
                let pos = marker + vec2(9., 6.);
                p.circle_filled(pos, 8., fill);

                pos
            } else {
                close_at - vec2(23., 0.)
            };
            icons::draw(
                p,
                badge,
                Icon::Muted,
                color,
                if compact { 0.65 } else { 0.85 },
            );
        }

        if tab.permissions.capture_label().is_some() {
            let pos = marker + vec2(7., -6.);
            p.circle_filled(pos, 5., fill);
            p.circle_filled(pos, 3.5, Color32::RED);
        }

        if !compact {
            let mut text = rect.shrink2(vec2(CLOSE_WIDTH, 0.));
            if tab.muted {
                text.max.x -= 22.;
            }
            caption(ui, text, tab.label(), color);
            if pinned {
                p.circle_filled(close_at, 3., color);
            } else {
                if over_close {
                    p.circle_filled(close_at, 10., Color32::from_black_alpha(32));
                }
                icons::draw(p, close_at, Icon::Close, color, 0.77);
            }
        }
    }
}

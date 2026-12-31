use std::ops::Range;

use eframe::egui::{
    self, Align, Align2, Color32, DragAndDrop, FontId, Key, Layout, PointerButton, Rect,
    ScrollArea, Sense, StrokeKind, TextEdit, Ui, UiBuilder, pos2,
    scroll_area::ScrollBarVisibility,
    text::{CCursor, CCursorRange},
    vec2,
};

use super::{
    Browser,
    icons::{self, Icon},
    window,
};
use crate::engine::{Action, Input};

const NAVY: Color32 = Color32::from_rgb(17, 39, 71);
pub(super) const INK: Color32 = Color32::from_rgb(35, 56, 85);
pub(super) const MUTED: Color32 = Color32::from_rgb(94, 113, 139);
pub(super) const BAR: Color32 = Color32::from_rgb(238, 243, 249);
pub(super) const LINE: Color32 = Color32::from_rgb(206, 217, 231);
pub(super) const BLUE: Color32 = Color32::from_rgb(52, 119, 191);
const GOLD: Color32 = Color32::from_rgb(255, 190, 76);
const TAB_SPACING: f32 = 4.;
const PINNED_WIDTH: f32 = 38.;
const CLOSE_WIDTH: f32 = 29.;

struct TabGrab {
    offset: f32,
}

#[derive(Clone, Copy)]
struct TabDrag {
    from: usize,
    to: usize,
    left: f32,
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

fn tab_button(ui: &Ui, rect: Rect, icon: Icon, label: &str, enabled: bool) -> bool {
    let (sense, color) = if enabled {
        (Sense::click(), BAR)
    } else {
        (Sense::hover(), MUTED)
    };
    let hit = ui.interact(rect, ui.scope_id().with(label), sense);
    if enabled && hit.hovered() {
        ui.painter()
            .rect_filled(rect, 5, Color32::from_white_alpha(25));
    }
    icons::draw(ui.painter(), rect.center(), icon, color, 1.);

    hit.on_hover_text(label).clicked()
}

fn strip(
    ui: &mut Ui,
    name: &str,
    rect: Rect,
    range: Range<usize>,
    width: f32,
    draw: impl FnOnce(&mut Ui, Range<usize>, f32, Rect) -> Option<Rect>,
) {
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
    row.spacing_mut().scroll.fade.strength = 0.;
    row.spacing_mut().scroll.kinetic.rubber_band = false;

    ScrollArea::horizontal()
        .min_scrolled_width(0.)
        .scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden)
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
            let size = vec2(content_width, rect.height());
            let (row, _) = tabs.allocate_exact_size(size, Sense::hover());
            let row = row.shrink2(inset).with_min_y(rect.top() + 5.);

            if let Some(tab) = draw(tabs, range, width, row) {
                tabs.scroll_to_rect(tab.expand2(inset), None);
            }
        });
}

fn scroll_while_dragging(ui: &Ui, x: f32, row: Rect) {
    let clip = ui.clip_rect();
    let edge = 24.;
    let direction = if x < clip.left() + edge && row.left() < clip.left() {
        1.
    } else if x > clip.right() - edge && row.right() > clip.right() {
        -1.
    } else {
        return;
    };

    let dt = ui.input(|i| i.stable_dt.min(0.05));
    ui.scroll_with_delta(vec2(direction * 550. * dt, 0.));
}

pub(super) fn caption(ui: &Ui, rect: Rect, text: &str, color: Color32) {
    caption_at_size(ui, rect, text, color, 13.);
}

pub(super) fn caption_at_size(ui: &Ui, rect: Rect, text: &str, color: Color32, size: f32) {
    let mut job = egui::text::LayoutJob::simple_singleline(
        text.to_owned(),
        FontId::proportional(size),
        color,
    );
    job.wrap.max_width = rect.width().max(1.);
    job.wrap.max_rows = 1;
    let galley = ui.painter().layout_job(job);
    let pos = pos2(rect.left(), rect.center().y - galley.size().y / 2.);

    ui.painter()
        .with_clip_rect(rect.intersect(ui.clip_rect()))
        .galley(pos, galley, color);
}

pub(super) fn page_tooltip(ui: &Ui, text: &str) {
    const DELAY: f32 = 0.6;

    if text.is_empty() {
        return;
    }

    let ctx = ui.ctx();
    let Some(idle) = ui.input(|i| {
        let idle = i.pointer.time_since_last_movement();

        (i.focused
            && !i.pointer.any_down()
            && idle < i.pointer.time_since_last_click()
            && idle < i.time_since_last_scroll())
        .then_some(idle)
    }) else {
        return;
    };

    if idle < DELAY {
        ctx.request_repaint_after_secs(DELAY - idle);
        return;
    }

    let id = ui.scope_id().with("page_tooltip");
    let bounds = ctx.content_rect().shrink(12.);
    let width = bounds.width().clamp(1., 480.);

    egui::Tooltip::always_open(ctx.clone(), ui.layer_id(), id, egui::PopupAnchor::Pointer)
        .gap(18.)
        .width(width)
        .show(|ui| {
            ui.set_max_width(width);
            let font = FontId::proportional(13.);
            let line_height = ui.fonts_mut(|f| f.row_height(&font));
            let mut job = egui::text::LayoutJob::simple(text.to_owned(), font, INK, width);
            job.wrap.max_rows = (bounds.height() / line_height).clamp(1., 24.) as usize;

            ui.add(egui::Label::new(job).wrap().show_tooltip_when_elided(false));
        });
}

impl Browser {
    pub(super) fn chrome(&mut self, ui: &mut Ui) -> Rect {
        let area = ui.max_rect();
        let row = |y: f32, height: f32| {
            Rect::from_min_size(area.min + vec2(0., y), vec2(area.width(), height))
        };
        let tabs = row(0., window::HEIGHT);
        let controls = row(tabs.height(), 46.);
        let bar = row(
            tabs.height() + controls.height(),
            if self.show_bookmark_bar() { 30. } else { 0. },
        );
        ui.painter().rect_filled(tabs, 0, NAVY);
        ui.painter().rect_filled(controls.union(bar), 0, BAR);
        ui.painter()
            .hline(bar.x_range(), bar.bottom() - 0.5, (1., LINE));

        self.app_menu(ui, tabs);
        let mut strip = tabs
            .with_min_x(tabs.left() + window::TAB_GAP.end)
            .with_max_x(tabs.right() - window::RESERVED_WIDTH);
        if self.private {
            caption(ui, strip, "Private", Color32::WHITE);
            strip.min.x += 54.;
        }

        let end = self.tab_strip(ui, strip);

        self.controls(ui, controls);
        self.reveal_tab = false;

        if bar.height() > 0. {
            self.bookmark_strip(ui, bar);
        }

        let mut height = tabs.height() + controls.height() + bar.height();
        if let Some(message) = self.error.as_deref() {
            let warning = row(height, 34.);
            ui.painter()
                .rect_filled(warning, 0, Color32::from_rgb(255, 241, 213));
            let rect = warning
                .shrink2(vec2(12., 0.))
                .with_max_x(warning.right() - 40.);
            caption(ui, rect, message, INK);
            ui.interact(rect, ui.scope_id().with("notice"), Sense::hover())
                .on_hover_text(message);

            if icons::button(
                ui,
                Rect::from_center_size(warning.right_center() - vec2(19., 0.), vec2(26., 26.)),
                Icon::Close,
                "Dismiss",
                true,
            )
            .clicked()
            {
                self.error = None;
            }
            height += warning.height();
        }
        ui.allocate_space(vec2(area.width(), height));

        tabs.with_min_x(end)
    }

    fn tab_drag(&self, ui: &Ui, range: &Range<usize>, row: Rect, width: f32) -> Option<TabDrag> {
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
            let over_close = from >= self.pinned && origin.x >= hit.rect.right() - CLOSE_WIDTH;
            if over_close || (pointer.x - origin.x).abs() < 4. {
                return None;
            }

            let offset = origin.x - hit.rect.left();
            DragAndDrop::set_payload(ctx, TabGrab { offset });

            offset
        };

        if !released {
            scroll_while_dragging(ui, pointer.x, row);
        }

        let visible = row.intersect(ui.clip_rect());
        let left = (pointer.x - offset).clamp(
            visible.left(),
            (visible.right() - width).max(visible.left()),
        );
        let stride = width + TAB_SPACING;
        let slot = ((left - row.left()) / stride).round() as usize;
        let to = range.start + slot.min(range.len() - 1);

        Some(TabDrag {
            from,
            to,
            left,
            released,
        })
    }

    fn tab_strip(&mut self, ui: &mut Ui, area: Rect) -> f32 {
        let pinned_count = self.pinned;
        let count = self.tabs.len() - pinned_count;
        let space = area.width() - 42.;
        let pinned_width = (self.pinned as f32 * (PINNED_WIDTH + TAB_SPACING)).min(if count > 0 {
            space * 0.5
        } else {
            space
        });
        let width = ((space - pinned_width) / count.max(1) as f32 - TAB_SPACING).clamp(112., 216.);
        let split = area.left() + pinned_width;
        let right = (split + (width + TAB_SPACING) * count as f32).min(area.right() - 40.);
        let mut select = None;
        let mut close = None;
        let mut pin = None;
        let mut reorder = None;

        let mut draw_tabs = |ui: &mut Ui, range: Range<usize>, width: f32, row: Rect| {
            let mut reveal = None;
            let stride = width + TAB_SPACING;
            let drag = self.tab_drag(ui, &range, row, width);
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
                let left = match moving {
                    Some(d) if i == d.from => d.left,
                    _ => row.left() + position * stride,
                };
                let rect = Rect::from_min_size(pos2(left, row.top()), vec2(width, row.height()));
                let hit = ui.interact(rect, ui.scope_id().with(tab.id), Sense::click_and_drag());

                let active = source.unwrap_or(self.active) == i;
                let close_at = rect.right_center() - vec2(15., 0.);
                let over_close = !pinned
                    && drag.is_none()
                    && hit
                        .hover_pos()
                        .is_some_and(|p| p.x >= rect.right() - CLOSE_WIDTH);
                let color = if active { INK } else { BAR };
                let p = ui.painter();
                let fill = if active {
                    BAR
                } else if hit.hovered() {
                    Color32::from_rgb(51, 78, 111)
                } else {
                    Color32::from_rgb(32, 57, 91)
                };
                p.rect_filled(
                    rect,
                    egui::CornerRadius {
                        nw: 7,
                        ne: 7,
                        sw: 0,
                        se: 0,
                    },
                    fill,
                );

                let marker = if pinned {
                    rect.center()
                } else {
                    rect.left_center() + vec2(15., 0.)
                };
                if tab.loading {
                    egui::Spinner::new()
                        .size(13.)
                        .color(if active { BLUE } else { GOLD })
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
                        if active { BLUE } else { LINE },
                        0.8,
                    );
                }

                if !pinned {
                    if width > 2. * CLOSE_WIDTH {
                        caption(ui, rect.shrink2(vec2(CLOSE_WIDTH, 0.)), tab.label(), color);
                    }
                    if over_close {
                        p.circle_filled(close_at, 10., Color32::from_black_alpha(32));
                    }
                    icons::draw(p, close_at, Icon::Close, color, 0.77);
                }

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
                    if let (Some(engine), Some(view)) = (&mut self.engine, tab.view) {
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
                    let state = (ui.clip_rect().width(), tab.id);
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
                    hit.on_hover_text(tab.label());
                }
            }

            reveal
        };

        if pinned_count > 0 {
            strip(
                ui,
                "pinned",
                area.with_max_x(split),
                0..pinned_count,
                PINNED_WIDTH,
                &mut draw_tabs,
            );
        }
        if count > 0 {
            strip(
                ui,
                "tabs",
                area.with_min_x(split).with_max_x(right),
                pinned_count..pinned_count + count,
                width,
                draw_tabs,
            );
        }

        if let Some(i) = close {
            self.close(i);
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

        let add = Rect::from_center_size(pos2(right + 19., area.center().y + 1.), vec2(30., 30.));
        if tab_button(ui, add, Icon::Plus, "New tab  ·  Ctrl+T", true) {
            self.new_tab();
        }

        add.right()
    }

    fn controls(&mut self, ui: &mut Ui, area: Rect) {
        let ctx = ui.ctx().clone();
        let at = |x| Rect::from_center_size(pos2(x, area.center().y), vec2(31., 31.));
        let tab = &self.tabs[self.active];
        let loading = tab.loading;
        let reload = if loading {
            (Icon::Close, "Stop", Action::Stop)
        } else {
            (Icon::Reload, "Reload  ·  Ctrl+R", Action::Reload)
        };

        for (x, icon, hint, action, enabled) in [
            (24., Icon::Back, "Back  ·  Alt+Left", Action::Back, tab.back),
            (
                57.,
                Icon::Forward,
                "Forward  ·  Alt+Right",
                Action::Forward,
                tab.forward,
            ),
            (
                90.,
                reload.0,
                reload.1,
                reload.2,
                !tab.url.is_empty() && !tab.is_settings(),
            ),
        ] {
            if icons::button(ui, at(x), icon, hint, enabled).clicked() {
                self.act(&ctx, action);
            }
        }

        self.downloads_button(ui, at(area.right() - 26.));
        let right = self.extension_toolbar(ui, area.with_max_x(area.right() - 36.));
        let field = area
            .shrink2(vec2(0., 6.))
            .with_min_x(114.)
            .with_max_x(right);
        let id = Self::address_id();
        let editing = ctx.memory(|m| m.has_focus(id)) || self.focus_address;
        ui.painter().rect_filled(field, 9, Color32::WHITE);
        ui.painter().rect_stroke(
            field,
            9,
            if editing { (1.5, BLUE) } else { (1., LINE) },
            StrokeKind::Inside,
        );
        icons::draw(
            ui.painter(),
            field.left_center() + vec2(17., 0.),
            if self.address.is_empty() {
                Icon::Search
            } else {
                Icon::Globe
            },
            MUTED,
            0.82,
        );

        let mut text_rect = field.shrink2(vec2(34., 0.));
        if self.passwords.has_site_prompt() {
            let key = at(field.right() - 50.);
            text_rect.max.x = key.left() - 2.;
            ui.painter()
                .rect_filled(key, 7., Color32::from_rgb(218, 235, 255));
            if icons::button(ui, key, Icon::Key, "Dismiss password prompt", true).clicked() {
                self.passwords.close_site(&mut self.tabs[self.active]);
            }
        }
        if self.reveal_tab && !self.focus_address {
            ctx.memory_mut(|memory| memory.surrender_focus(id));
        }

        let mut child = ui.new_child(
            UiBuilder::new()
                .max_rect(text_rect)
                .layout(Layout::left_to_right(Align::Center)),
        );
        let mut edit = TextEdit::singleline(&mut self.address)
            .id(id)
            .frame(egui::Frame::NONE)
            .hint_text(if self.preferences.data.search.engine.is_some() {
                "Search or enter an address"
            } else {
                "Enter an address"
            })
            .text_color(INK)
            .font(FontId::proportional(15.))
            .desired_width(text_rect.width())
            .show(&mut child);

        if self.focus_address || edit.response.gained_focus() {
            self.focus_address = false;
            edit.response.request_focus();
            edit.state.cursor.set_char_range(Some(CCursorRange::two(
                CCursor::new(0),
                CCursor::new(self.address.chars().count()),
            )));
            edit.state.store(&ctx, id);
        }

        if edit.response.lost_focus() {
            if ctx.input(|i| i.key_pressed(Key::Enter)) && !self.address.trim().is_empty() {
                self.navigate(&ctx, &self.address.clone());
            } else {
                self.address.clone_from(&self.tabs[self.active].url);
            }
        }

        let tab = &self.tabs[self.active];
        let saved = self.bookmarks.data.find(&tab.url).is_some();
        let label = if saved {
            "Remove bookmark  ·  Ctrl+D"
        } else {
            "Bookmark this page  ·  Ctrl+D"
        };
        if icons::button(
            ui,
            at(field.right() - 18.),
            Icon::Star(saved),
            label,
            !tab.url.is_empty() && !tab.is_settings(),
        )
        .clicked()
        {
            self.bookmark();
        }
    }

    pub(super) fn page(&mut self, ui: &mut Ui, forward: bool, page_had_keys: bool) {
        let ctx = ui.ctx();
        let rect = ui.available_rect_before_wrap();
        let scale = ctx.pixels_per_point();
        let size = [rect.width(), rect.height()].map(|v| (v * scale).round().max(1.) as u32);
        let tab = &self.tabs[self.active];
        let view = tab.view;
        let p = ui.painter().with_clip_rect(rect);
        p.rect_filled(rect, 0, Color32::WHITE);

        let changed = view != self.shown;
        if changed {
            if let (Some(engine), Some(old)) = (&mut self.engine, self.shown) {
                ctx.input(|i| self.input.leave(engine, old, rect, i));
                engine.focus(old, false);
                engine.show(old, false);
            }
            self.input = Input::default();
            self.shown = view;
        }

        if tab.is_local_settings() {
            self.settings_page(ui);
            return;
        }

        if tab.crashed {
            p.text(
                rect.center(),
                Align2::CENTER_CENTER,
                "Page stopped. Press Ctrl+R to reload.",
                FontId::proportional(16.),
                INK,
            );
            return;
        }

        let blocked = self.blocked(ctx);
        let keyboard = !blocked
            && !self.editing_chrome(ctx)
            && !self.extensions.sidebar_keyboard()
            && ctx.input(|i| i.focused);
        if tab.url.is_empty() {
            p.rect_filled(rect, 0, Color32::from_rgb(249, 251, 254));
            let center = rect.center() - vec2(0., rect.height() * 0.1);
            p.image(
                self.icon.id(),
                Rect::from_center_size(center - vec2(0., 31.), vec2(76., 76.)),
                Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                Color32::WHITE,
            );
            p.text(
                center + vec2(0., 36.),
                Align2::CENTER_CENTER,
                "Janua",
                FontId::proportional(32.),
                NAVY,
            );
        }

        let (Some(view), Some(engine)) = (view, &mut self.engine) else {
            return;
        };

        if changed {
            engine.show(view, true);
        }
        if changed || self.viewport != (size, scale) {
            engine.resize(view, size, scale);
            self.viewport = (size, scale);
        }

        if changed || keyboard != self.focused {
            self.focused = keyboard;
            engine.focus(view, keyboard);
        }
        if tab.url.is_empty() {
            return;
        }

        if let Some(texture) = engine.texture(view, ctx) {
            p.image(
                texture.id(),
                rect,
                Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                Color32::WHITE,
            );
        }

        if DragAndDrop::has_payload_of_type::<TabGrab>(ctx) {
            return;
        }

        if ctx.current_pass_index() == 0 {
            ctx.input(|i| {
                self.input.forward(
                    engine,
                    view,
                    rect,
                    i,
                    forward && !blocked,
                    keyboard && !changed && page_had_keys,
                )
            });
        }

        if !blocked && ui.rect_contains_pointer(rect) {
            ctx.output_mut(|output| {
                if output.cursor_icon == egui::CursorIcon::Default {
                    output.cursor_icon = tab.cursor;
                }
            });
            if !tab.hover.is_empty() {
                let hover = Rect::from_min_size(
                    rect.left_bottom() - vec2(0., 24.),
                    vec2(
                        (tab.hover.chars().count() as f32 * 8. + 18.).min(rect.width()),
                        24.,
                    ),
                );
                p.rect_filled(hover, 3, BAR);
                caption(ui, hover.shrink2(vec2(6., 0.)), &tab.hover, INK);
            }

            page_tooltip(ui, &tab.tooltip);
        }
    }
}

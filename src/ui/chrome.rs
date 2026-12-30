use eframe::egui::{
    self, Align, Align2, Color32, CursorIcon, FontId, Key, Layout, Rect, ScrollArea, Sense,
    StrokeKind, TextEdit, Ui, UiBuilder, pos2,
    scroll_area::ScrollBarVisibility,
    text::{CCursor, CCursorRange},
    vec2,
};

use super::{
    Browser,
    icons::{self, Icon},
};
use crate::{
    engine::{Action, Input},
    navigation::destination,
};

const NAVY: Color32 = Color32::from_rgb(17, 39, 71);
const INK: Color32 = Color32::from_rgb(35, 56, 85);
const MUTED: Color32 = Color32::from_rgb(94, 113, 139);
const BAR: Color32 = Color32::from_rgb(238, 243, 249);
const LINE: Color32 = Color32::from_rgb(206, 217, 231);
const BLUE: Color32 = Color32::from_rgb(52, 119, 191);
const GOLD: Color32 = Color32::from_rgb(255, 190, 76);

fn strip(ui: &mut Ui, name: &str, rect: Rect, draw: impl FnOnce(&mut Ui)) {
    let mut row = ui.new_child(
        UiBuilder::new()
            .id_salt(name)
            .max_rect(rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    row.set_clip_rect(rect);

    ScrollArea::horizontal()
        .scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden)
        .auto_shrink([false, false])
        .show(&mut row, |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 4.;
                draw(ui);
            });
        });
}

fn caption(ui: &Ui, rect: Rect, text: &str, color: Color32) {
    let mut job =
        egui::text::LayoutJob::simple_singleline(text.to_owned(), FontId::proportional(13.), color);
    job.wrap.max_width = rect.width().max(1.);
    job.wrap.max_rows = 1;
    let galley = ui.painter().layout_job(job);
    let pos = pos2(rect.left(), rect.center().y - galley.size().y / 2.);

    ui.painter()
        .with_clip_rect(rect.intersect(ui.clip_rect()))
        .galley(pos, galley, color);
}

impl Browser {
    pub(super) fn chrome(&mut self, ui: &mut Ui) {
        let area = ui.max_rect();
        let row = |y: f32, height: f32| {
            Rect::from_min_size(area.min + vec2(0., y), vec2(area.width(), height))
        };
        let tabs = row(0., 38.);
        let controls = row(38., 46.);
        let bar = row(84., 30.);
        ui.painter().rect_filled(tabs, 0, NAVY);
        ui.painter().rect_filled(controls.union(bar), 0, BAR);
        ui.painter()
            .hline(bar.x_range(), bar.bottom() - 0.5, (1., LINE));

        self.tab_strip(ui, tabs);
        self.controls(ui, controls);
        self.reveal_tab = false;
        self.bookmark_strip(ui, bar);
        self.editor(ui);

        let mut height = 114.;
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
    }

    fn tab_strip(&mut self, ui: &mut Ui, area: Rect) {
        let width = ((area.width() - 54.) / self.tabs.len() as f32 - 4.).clamp(112., 216.);
        let right = (10. + (width + 4.) * self.tabs.len() as f32).min(area.right() - 40.);
        let strip_rect = Rect::from_min_max(area.min + vec2(8., 5.), pos2(right, area.bottom()));
        let mut select = None;
        let mut close = None;

        strip(ui, "tabs", strip_rect, |ui| {
            for (i, tab) in self.tabs.iter().enumerate() {
                let (rect, _) = ui.allocate_exact_size(vec2(width, 33.), Sense::hover());
                let hit = ui.interact(rect, ui.scope_id().with(tab.id), Sense::click());
                let active = i == self.active;
                let close_at = rect.right_center() - vec2(15., 0.);
                let over_close = hit.hover_pos().is_some_and(|p| p.x >= rect.right() - 29.);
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

                let marker = rect.left_center() + vec2(15., 0.);
                if tab.loading {
                    egui::Spinner::new()
                        .size(13.)
                        .color(if active { BLUE } else { GOLD })
                        .paint_at(ui, Rect::from_center_size(marker, vec2(14., 14.)));
                } else if let Some(icon) = tab
                    .favicon
                    .as_ref()
                    .or_else(|| tab.url.is_empty().then_some(&self.icon))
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

                caption(ui, rect.shrink2(vec2(29., 0.)), tab.label(), color);
                if over_close {
                    p.circle_filled(close_at, 10., Color32::from_black_alpha(32));
                }
                icons::draw(p, close_at, Icon::Close, color, 0.77);

                if hit.middle_clicked() || hit.clicked() && over_close {
                    close = Some(i);
                } else if hit.clicked() {
                    select = Some(i);
                }
                if active && self.reveal_tab {
                    hit.scroll_to_me(None);
                }
                hit.on_hover_text(tab.label());
            }
        });

        if let Some(i) = close {
            self.close(i);
        } else if let Some(i) = select {
            self.select(i);
        }

        let add = Rect::from_center_size(pos2(right + 19., area.center().y + 1.), vec2(30., 30.));
        let hit = ui.interact(add, ui.scope_id().with("new"), Sense::click());
        if hit.hovered() {
            ui.painter()
                .rect_filled(add, 5, Color32::from_white_alpha(25));
        }
        icons::draw(ui.painter(), add.center(), Icon::Plus, BAR, 1.);
        if hit.on_hover_text("New tab  ·  Ctrl+T").clicked() {
            self.new_tab(true);
        }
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
            (90., reload.0, reload.1, reload.2, !tab.url.is_empty()),
        ] {
            if icons::button(ui, at(x), icon, hint, enabled).clicked() {
                self.act(&ctx, action);
            }
        }

        let field = area
            .shrink2(vec2(0., 6.))
            .with_min_x(114.)
            .with_max_x(area.right() - 11.);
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

        let text_rect = field.shrink2(vec2(34., 0.));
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
            .hint_text("Search or enter an address")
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
        let saved = self.bookmarks.find(&tab.url).is_some();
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
            !tab.url.is_empty(),
        )
        .clicked()
        {
            self.bookmark();
        }
    }

    fn bookmark_strip(&mut self, ui: &mut Ui, rect: Rect) {
        if self.bookmarks.items.is_empty() {
            ui.painter().text(
                rect.left_center() + vec2(14., -2.),
                Align2::LEFT_CENTER,
                "Press Ctrl+D to add a bookmark",
                FontId::proportional(12.),
                MUTED,
            );
            return;
        }

        let mut open = None;
        let mut remove = None;
        strip(ui, "bookmarks", rect.shrink2(vec2(9., 1.)), |ui| {
            for (i, entry) in self.bookmarks.items.iter().enumerate() {
                let galley = ui.painter().layout_no_wrap(
                    entry.title.clone(),
                    FontId::proportional(13.),
                    INK,
                );
                let (r, response) = ui.allocate_exact_size(
                    vec2(galley.size().x.min(158.) + 30., 24.),
                    Sense::click(),
                );
                if response.hovered() {
                    ui.painter().rect_filled(r, 5, LINE);
                }
                icons::draw(
                    ui.painter(),
                    r.left_center() + vec2(11., 0.),
                    Icon::Globe,
                    MUTED,
                    0.67,
                );
                caption(
                    ui,
                    r.with_min_x(r.left() + 23.).with_max_x(r.right() - 6.),
                    &entry.title,
                    INK,
                );

                if response.clicked() || response.middle_clicked() {
                    open = Some((
                        entry.url.clone(),
                        response.middle_clicked() || ui.input(|s| s.modifiers.command),
                    ));
                }

                response.context_menu(|ui| {
                    if ui.button("Open in new tab").clicked() {
                        open = Some((entry.url.clone(), true));
                        ui.close();
                    }
                    if ui.button("Edit bookmark").clicked() {
                        self.edit = Some((i, entry.clone()));
                        ui.close();
                    }
                    if ui.button("Remove").clicked() {
                        remove = Some(i);
                        ui.close();
                    }
                });
                response
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(&entry.url);
            }
        });

        if let Some(i) = remove {
            self.change_bookmark(Some(i), None);
        }
        if let Some((url, new_tab)) = open {
            if new_tab {
                self.new_tab(true);
            }
            self.navigate(ui.ctx(), &url);
        }
    }

    fn editor(&mut self, ui: &mut Ui) {
        let Some((i, mut entry)) = self.edit.take() else {
            return;
        };

        let mut cancel = false;
        let mut save = false;
        let modal = egui::Modal::new(egui::Id::unique("edit_bookmark")).show(ui.ctx(), |ui| {
            ui.spacing_mut().item_spacing.y = 6.;
            ui.heading("Edit bookmark");
            ui.label("Name");
            ui.add(TextEdit::singleline(&mut entry.title).desired_width(340.));
            ui.label("Address");
            ui.add(TextEdit::singleline(&mut entry.url).desired_width(340.));
            let valid = !entry.title.trim().is_empty() && destination(&entry.url).is_ok();
            ui.horizontal(|ui| {
                save = ui.add_enabled(valid, egui::Button::new("Save")).clicked()
                    || (valid && ui.input(|input| input.key_pressed(Key::Enter)));
                cancel |= ui.button("Cancel").clicked();
            });
        });

        if save && let Ok(url) = destination(&entry.url) {
            entry.url = url;
            self.change_bookmark(Some(i), Some(entry));
        } else if !cancel && !modal.should_close() {
            self.edit = Some((i, entry));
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
                engine.focus(old, false);
                engine.show(old, false);
            }
            self.input = Input::default();
            self.shown = view;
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

        let (Some(view), Some(engine)) = (view, &mut self.engine) else {
            if !tab.loading {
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
            return;
        };

        if changed {
            engine.show(view, true);
        }
        if changed || self.viewport != (size, scale) {
            engine.resize(view, size, scale);
            self.viewport = (size, scale);
        }

        let blocked = self.edit.is_some() || egui::Popup::is_any_open(ctx);
        let keyboard = !blocked
            && !ctx.memory(|m| m.has_focus(Self::address_id()))
            && ctx.input(|i| i.focused);
        if changed || keyboard != self.focused {
            self.focused = keyboard;
            engine.focus(view, keyboard);
        }
        if let Some(texture) = engine.texture(view, ctx) {
            p.image(
                texture.id(),
                rect,
                Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                Color32::WHITE,
            );
        }
        if !blocked && forward {
            ctx.input(|i| {
                self.input.forward(
                    engine,
                    view,
                    rect,
                    scale,
                    i,
                    keyboard && !changed && page_had_keys,
                )
            });
        }
        if !blocked && ctx.input(|i| i.pointer.hover_pos().is_some_and(|pos| rect.contains(pos))) {
            ctx.set_cursor_icon(tab.cursor);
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
        }
    }
}

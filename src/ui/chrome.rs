use eframe::egui::{
    self, Align, Align2, Color32, DragAndDrop, FontId, Layout, Rect, Sense, StrokeKind, TextEdit,
    Ui, UiBuilder, pos2,
    text::{CCursor, CCursorRange},
    vec2,
};

use super::{
    Browser,
    icons::{self, Icon},
    tabs::{TabGrab, tab_button},
    window,
};
use crate::{
    engine::{Action, Input},
    profile::{SidebarPosition, TabLayout},
    ui::theme::palette,
};

const NAVY: Color32 = Color32::from_rgb(17, 39, 71);
const PURPLE: Color32 = Color32::from_rgb(56, 30, 92);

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
            let mut job =
                egui::text::LayoutJob::simple(text.to_owned(), font, palette(ui).ink, width);
            job.wrap.max_rows = (bounds.height() / line_height).clamp(1., 24.) as usize;

            ui.add(egui::Label::new(job).wrap().show_tooltip_when_elided(false));
        });
}

fn take_row(area: &mut Rect, height: f32) -> Rect {
    let row = area.with_max_y(area.top() + height);
    area.min.y = row.bottom();

    row
}

impl Browser {
    pub(super) fn chrome(&mut self, ui: &mut Ui) -> (Rect, Rect) {
        let appearance = self.preferences.data.appearance;
        let vertical = appearance.layout != TabLayout::Top;
        let right = appearance.layout == TabLayout::Side
            && appearance.sidebar_position == SidebarPosition::Right;

        let mut page = ui.max_rect();
        let title = take_row(&mut page, window::HEIGHT);
        let background = if self.private { PURPLE } else { NAVY };
        ui.painter().rect_filled(title, 0, background);
        self.app_menu(ui, title);

        let mut strip = title
            .with_min_x(title.left() + window::TAB_GAP.end)
            .with_max_x(title.right() - window::RESERVED_WIDTH);
        if self.private {
            icons::draw(
                ui.painter(),
                strip.left_center() + vec2(10., 0.),
                Icon::Private,
                Color32::WHITE,
                1.,
            );
            strip.min.x += 26.;
            caption(ui, strip, "Private", Color32::WHITE);
            strip.min.x += 54.;
        }

        let end = if vertical {
            let toggle =
                Rect::from_center_size(strip.left_center() + vec2(15., 0.), vec2(30., 30.));
            let label = if self.preferences.data.sidebar_collapsed {
                "Expand sidebar"
            } else {
                "Collapse sidebar"
            };
            if tab_button(ui, toggle, Icon::Sidebar(right), label, true) {
                let mut prefs = self.preferences.data.clone();
                prefs.sidebar_collapsed = !prefs.sidebar_collapsed;
                self.save_preferences(prefs);
            }
            let title = strip.with_min_x(toggle.right() + 12.);
            caption(ui, title, self.tabs[self.active].label(), Color32::WHITE);

            toggle.right()
        } else {
            self.tab_strip(ui, strip, false)
        };

        let collapsed = self.preferences.data.sidebar_collapsed;
        let stacked = appearance.layout == TabLayout::Sidebar && !collapsed;
        if !stacked {
            self.toolbar(ui, &mut page, false);
        }

        if vertical {
            let expanded = (page.width() * 0.22).clamp(190., 260.);
            let width = if collapsed { 50. } else { expanded };
            let side = |area: Rect, width| {
                if right {
                    area.with_min_x(area.right() - width)
                } else {
                    area.with_max_x(area.left() + width)
                }
            };
            let mut sidebar = side(page, width);
            let overlay = side(page, expanded);
            if right {
                page.max.x = sidebar.left();
            } else {
                page.min.x = sidebar.right();
            }

            if stacked {
                self.toolbar(ui, &mut sidebar, true);
            }
            ui.painter().rect_filled(sidebar, 0, background);

            self.sidebar_hovered =
                collapsed && appearance.expand_on_hover && self.hovering_tabs(ui, sidebar, overlay);

            if self.sidebar_hovered {
                egui::Area::new(egui::Id::unique("expanded vertical tabs"))
                    .order(egui::Order::Middle)
                    .fixed_pos(overlay.min)
                    .movable(false)
                    .fade_in(false)
                    .sense(Sense::hover())
                    .show(ui.ctx(), |ui| {
                        ui.set_min_size(overlay.size());
                        ui.painter().rect_filled(overlay, 0, background);
                        self.tab_strip(ui, overlay.shrink(6.), true);
                    });
            } else {
                self.tab_strip(ui, sidebar.shrink(6.), true);
            }
        } else {
            self.sidebar_hovered = false;
        }
        self.reveal_tab = false;

        if let Some(message) = self.error.as_deref() {
            let warning = take_row(&mut page, 34.);
            ui.painter().rect_filled(warning, 0, palette(ui).warning);
            let rect = warning
                .shrink2(vec2(12., 0.))
                .with_max_x(warning.right() - 40.);
            caption(ui, rect, message, palette(ui).ink);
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
        }

        (title.with_min_x(end), page)
    }

    fn hovering_tabs(&self, ui: &Ui, sidebar: Rect, overlay: Rect) -> bool {
        if !self.sidebar_hovered {
            return !self.blocked(ui.ctx()) && ui.rect_contains_pointer(sidebar);
        }

        ui.ctx()
            .pointer_hover_pos()
            .is_some_and(|p| overlay.contains(p))
            || egui::Popup::is_any_open(ui.ctx())
            || DragAndDrop::has_payload_of_type::<TabGrab>(ui.ctx())
    }

    fn toolbar(&mut self, ui: &mut Ui, area: &mut Rect, stacked: bool) {
        let controls = take_row(area, if stacked { 86. } else { 46. });
        let bookmarks = take_row(area, if self.show_bookmark_bar() { 30. } else { 0. });
        ui.painter()
            .rect_filled(controls.union(bookmarks), 0, palette(ui).bar);
        ui.painter().hline(
            bookmarks.x_range(),
            bookmarks.bottom() - 0.5,
            (1., palette(ui).line),
        );

        self.controls(ui, controls, stacked);
        if bookmarks.height() > 0. {
            self.bookmark_strip(ui, bookmarks);
        }
    }

    fn controls(&mut self, ui: &mut Ui, mut area: Rect, stacked: bool) {
        let ctx = ui.ctx().clone();
        let buttons = take_row(&mut area, 46.);
        let at = |x| Rect::from_center_size(pos2(x, buttons.center().y), vec2(31., 31.));
        let tab = &self.tabs[self.active];
        let loading = tab.loading;
        let reload = if loading {
            (Icon::Close, "Stop", Action::Stop)
        } else {
            (
                Icon::Reload,
                command_key!("Reload  ·  ", "R"),
                Action::Reload,
            )
        };

        for (x, icon, hint, action, enabled) in [
            (
                24.,
                Icon::Back,
                if cfg!(target_os = "macos") {
                    "Back  ·  Cmd+["
                } else {
                    "Back  ·  Alt+Left"
                },
                Action::Back,
                tab.back,
            ),
            (
                57.,
                Icon::Forward,
                if cfg!(target_os = "macos") {
                    "Forward  ·  Cmd+]"
                } else {
                    "Forward  ·  Alt+Right"
                },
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
            if icons::button(ui, at(buttons.left() + x), icon, hint, enabled).clicked() {
                self.act(&ctx, action);
            }
        }

        self.downloads_button(ui, at(buttons.right() - 26.));
        let right = self.extension_toolbar(ui, buttons.with_max_x(buttons.right() - 36.), stacked);
        let field = if stacked {
            area.shrink2(vec2(9., 0.)).with_max_y(area.bottom() - 6.)
        } else {
            buttons
                .shrink2(vec2(0., 6.))
                .with_min_x(buttons.left() + 114.)
                .with_max_x(right)
        };
        let at = |x| Rect::from_center_size(pos2(x, field.center().y), vec2(31., 31.));
        let id = Self::address_id();
        let editing = ctx.memory(|m| m.has_focus(id)) || self.focus_address;
        ui.painter().rect_filled(field, 9, palette(ui).surface);
        ui.painter().rect_stroke(
            field,
            9,
            if editing {
                (1.5, palette(ui).blue)
            } else {
                (1., palette(ui).line)
            },
            StrokeKind::Inside,
        );
        let tab = &self.tabs[self.active];
        let site = at(field.left() + 17.);
        if let (Some(engine), Some(view)) = (&self.engine, tab.view)
            && !tab.crashed
            && !self.address.is_empty()
            && tab.permissions.site.origin.is_some()
        {
            tab.permissions
                .site_button(ui, site, engine, view, &tab.url);
        } else {
            let icon = if self.address.is_empty() {
                Icon::Search
            } else {
                Icon::Globe
            };
            icons::draw(ui.painter(), site.center(), icon, palette(ui).muted, 0.82);
        }

        let mut text_rect = field.shrink2(vec2(34., 0.));
        if self.passwords.has_site_prompt() {
            let key = at(field.right() - 50.);
            text_rect.max.x = key.left() - 2.;
            ui.painter().rect_filled(key, 7., palette(ui).selected);
            if icons::button(ui, key, Icon::Key, "Dismiss password prompt", true).clicked() {
                self.passwords.close_site(&mut self.tabs[self.active]);
            }
        }
        if self.reveal_tab && !self.focus_address {
            ctx.memory_mut(|memory| memory.surrender_focus(id));
        }

        if editing
            && !self.blocked(&ctx)
            && let Some(url) = self.suggestions.handle_keys(&ctx, &mut self.address)
        {
            self.navigate(&ctx, &url);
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
            .text_color(palette(ui).ink)
            .font(FontId::proportional(15.))
            .desired_width(text_rect.width())
            .show(&mut child);

        if self.focus_address || edit.response.gained_focus() {
            self.suggestions = Default::default();
            self.focus_address = false;
            edit.response.request_focus();
            edit.state.cursor.set_char_range(Some(CCursorRange::two(
                CCursor::new(0),
                CCursor::new(self.address.chars().count()),
            )));
            edit.state.store(&ctx, id);
        }

        self.address_input(field, &edit.response);

        let tab = &self.tabs[self.active];
        let saved = self.bookmarks.data.find(&tab.url).is_some();
        let label = if saved {
            command_key!("Edit bookmark  ·  ", "D")
        } else {
            command_key!("Bookmark this page  ·  ", "D")
        };
        let star = at(field.right() - 18.);
        self.bookmark_ui.star = star.right_bottom();
        if icons::button(
            ui,
            star,
            Icon::Star(saved),
            label,
            !tab.url.is_empty() && !tab.is_settings(),
        )
        .clicked()
        {
            self.bookmark(&ctx);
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
        p.rect_filled(rect, 0, palette(ui).surface);

        let changed = view != self.shown;
        if changed {
            if let (Some(engine), Some(old)) = (&mut self.engine, self.shown) {
                self.input.cancel_file_drag(engine, old);
                ctx.input(|i| self.input.leave(engine, old, rect, i));
                engine.focus(old, false);
                engine.show(old, false);
            }
            self.input = Input::default();
            self.shown = view;
        }

        if tab.is_local_settings() {
            self.settings_page(ui, forward, page_had_keys);
            return;
        }

        if tab.crashed {
            p.text(
                rect.center(),
                Align2::CENTER_CENTER,
                command_key!("Page stopped. Press ", "R to reload."),
                FontId::proportional(16.),
                palette(ui).ink,
            );
            return;
        }

        let chrome_blocked = self.blocked_by_chrome(ctx);
        let blocked = chrome_blocked || self.dropdown.is_open();
        let keyboard = !blocked
            && !ctx.egui_wants_keyboard_input()
            && !self.extensions.sidebar_keyboard()
            && ctx.input(|i| i.focused);
        if tab.url.is_empty() {
            p.rect_filled(rect, 0, palette(ui).page);
            let center = rect.center() - vec2(0., rect.height() * 0.1);
            let logo = center - vec2(0., 31.);
            if self.private {
                p.circle_filled(logo, 38., PURPLE);
                icons::draw(&p, logo, Icon::Private, Color32::WHITE, 2.4);
            } else {
                p.image(
                    self.icon.id(),
                    Rect::from_center_size(logo, vec2(76., 76.)),
                    Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                    Color32::WHITE,
                );
            }

            p.text(
                center + vec2(0., 36.),
                Align2::CENTER_CENTER,
                if self.private {
                    "Private browsing"
                } else {
                    "Janua"
                },
                FontId::proportional(if self.private { 26. } else { 32. }),
                palette(ui).ink,
            );
            if self.private {
                p.text(
                    center + vec2(0., 82.),
                    Align2::CENTER_CENTER,
                    "Janua won’t save your browsing history.\nDownloaded files stay on your device.",
                    FontId::proportional(14.),
                    palette(ui).muted,
                );
            }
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

        // Keep the field focused while its menu takes input.
        let selecting = self.dropdown.for_view(view);
        let edit_menu = self
            .extensions
            .menu
            .as_ref()
            .is_some_and(|menu| menu.data.view == view && menu.data.editable);
        let focused =
            keyboard || ((edit_menu && self.focused || selecting) && ctx.input(|i| i.focused));
        if changed || focused != self.focused {
            self.focused = focused;
            engine.focus(view, focused);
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

        if DragAndDrop::has_any_payload(ctx) {
            self.input.cancel_file_drag(engine, view);
            return;
        }

        if ctx.current_pass_index() == 0 {
            let interactive = forward && !blocked;
            let accept_files = interactive && !changed && !self.passwords.has_site_prompt();
            ctx.input(|i| {
                if let Err(err) = self.input.file_drag(engine, view, rect, i, accept_files) {
                    self.error = Some(err.to_string());
                }

                self.input.forward(
                    engine,
                    view,
                    rect,
                    i,
                    interactive,
                    keyboard && !changed && page_had_keys,
                )
            });
        }

        if selecting && !chrome_blocked {
            self.dropdown.show(ui, engine, view, rect);
        } else if !blocked && ui.rect_contains_pointer(rect) {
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
                p.rect_filled(hover, 3, palette(ui).bar);
                caption(ui, hover.shrink2(vec2(6., 0.)), &tab.hover, palette(ui).ink);
            }

            page_tooltip(ui, &tab.tooltip);
        }
    }
}

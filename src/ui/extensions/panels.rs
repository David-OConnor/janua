use std::time::{Duration, Instant};

use eframe::egui::{
    Align2, Area, Button, Color32, Context, CursorIcon, FontId, Id, Key, Order, Rect, Sense,
    StrokeKind, Ui, Vec2, pos2, vec2,
};

use super::{Extensions, MANAGER_URL};
use crate::{
    engine::{Engine, Input},
    ui::{
        Browser,
        chrome::{caption, page_tooltip},
        dropdown::Dropdown,
        icons::{self, Icon},
        theme::palette,
    },
};

pub(in crate::ui) struct Panel {
    pub view: u64,
    pub id: String,
    pub cursor: CursorIcon,
    pub tooltip: String,
    input: Input,
    viewport: ([u32; 2], f32),
    focused: bool,
}

impl Panel {
    pub fn new(view: u64, id: String) -> Self {
        Self {
            view,
            id,
            cursor: CursorIcon::Default,
            tooltip: String::new(),
            input: Input::default(),
            viewport: ([0; 2], 0.),
            focused: false,
        }
    }

    fn resize(&mut self, engine: &Engine, size: Vec2, scale: f32) {
        let pixels = [size.x, size.y].map(|s| (s * scale).round().max(1.) as u32);
        if self.viewport != (pixels, scale) {
            engine.resize(self.view, pixels, scale);
            self.viewport = (pixels, scale);
        }
    }

    pub(super) fn page(
        &mut self,
        ui: &Ui,
        engine: &mut Engine,
        dropdown: &mut Dropdown,
        rect: Rect,
        forward: bool,
        keyboard: bool,
    ) {
        let ctx = ui.ctx();
        let scale = ctx.pixels_per_point();
        self.resize(engine, rect.size(), scale);

        let selecting = dropdown.for_view(self.view);
        let focused = if selecting {
            ui.input(|i| i.focused)
        } else {
            keyboard
        };
        if focused != self.focused {
            self.focused = focused;
            engine.focus(self.view, focused);
        }

        let painter = ui.painter().with_clip_rect(rect);
        painter.rect_filled(rect, 0, Color32::WHITE);
        if let Some(texture) = engine.texture(self.view, ctx) {
            painter.image(
                texture.id(),
                rect,
                Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                Color32::WHITE,
            );
        }

        if ctx.current_pass_index() == 0 {
            ctx.input(|i| {
                self.input.forward(
                    engine,
                    self.view,
                    rect,
                    i,
                    forward && !selecting,
                    keyboard && !selecting,
                )
            });
        }

        if selecting {
            dropdown.show(ui, engine, self.view, rect);
        } else if forward && ui.rect_contains_pointer(rect) {
            ctx.set_cursor_icon(self.cursor);
            page_tooltip(ui, &self.tooltip);
        }
    }
}

pub(super) struct Popover {
    pub panel: Panel,
    pub ready: bool,
    pub size: Vec2,
    owner: u64,
    shown: Option<Instant>,
}

impl Popover {
    pub fn new(view: u64, owner: u64, id: String, size: Vec2) -> Self {
        Self {
            panel: Panel::new(view, id),
            ready: false,
            owner,
            size,
            shown: None,
        }
    }
}

impl Extensions {
    pub(in crate::ui) fn page_rect(&self, rect: Rect) -> Rect {
        if self.visible_sidebar.is_none() {
            return rect;
        }

        rect.with_max_x(rect.right() - (rect.width() * 0.4).min(340.) - 1.)
    }

    pub fn dismiss_popup(&mut self, engine: &mut Engine) {
        if let Some(popup) = self.popup.take() {
            engine.dismiss_popup(popup.panel.view);
        }
    }

    pub fn close_sidebar(&mut self, engine: &mut Engine, view: u64) {
        if self.visible_sidebar == Some(view) {
            self.visible_sidebar = None;
            self.sidebar_keyboard = false;
        }
        self.sidebars.retain(|p| p.view != view);
        engine.close(view);
    }
}

fn header(ui: &Ui, rect: Rect, title: &str, close_hint: &str) -> bool {
    ui.painter().rect_filled(rect, 0, palette(ui).bar);
    caption(
        ui,
        rect.shrink2(vec2(10., 0.)).with_max_x(rect.right() - 32.),
        title,
        palette(ui).ink,
    );
    let button = Rect::from_center_size(rect.right_center() - vec2(16., 0.), vec2(26., 26.));

    icons::button(ui, button, Icon::Close, close_hint, true).clicked()
}

impl Browser {
    pub(in crate::ui) fn attach_manager(&mut self, ctx: &Context, view: u64) {
        self.extensions.manager_request = None;
        self.extensions.manager = Some(Panel::new(view, String::new()));
        self.report_window(ctx);

        let engine = self.engine.as_mut().unwrap();
        engine.attach(view);
        engine.show(view, true);
        engine.load(view, MANAGER_URL, None);
    }

    pub(in crate::ui) fn close_manager(&mut self, ctx: &Context) {
        self.extensions.manager_request = None;
        self.extensions.manager_failed = false;
        if let Some(panel) = self.extensions.manager.take() {
            self.close_view(panel.view);
            self.report_window(ctx);
        }
    }

    pub(in crate::ui) fn extension_manager(
        &mut self,
        ui: &mut Ui,
        height: f32,
        forward: bool,
        page_keys: bool,
    ) {
        let (rect, hit) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
        ui.painter()
            .hline(rect.x_range(), rect.bottom(), (1., palette(ui).line));

        let interactive = forward && !self.blocked(ui.ctx());
        if let Some(panel) = &mut self.extensions.manager {
            if interactive && hit.is_pointer_button_down_on() {
                hit.request_focus();
            }

            let keyboard = page_keys && hit.has_focus() && !self.extensions.sidebar_keyboard;
            panel.page(
                ui,
                self.engine.as_mut().unwrap(),
                &mut self.dropdown,
                rect,
                interactive,
                keyboard,
            );

            return;
        }

        if self.extensions.manager_failed || self.error.is_some() && self.engine.is_none() {
            let retry = Rect::from_center_size(rect.center(), vec2(180., 28.));
            if !ui
                .put(retry, Button::new("Retry loading extensions"))
                .clicked()
            {
                return;
            }

            self.error = None;
            self.extensions.manager_failed = false;
        }

        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            "Loading extensions…",
            FontId::proportional(13.),
            palette(ui).ink,
        );
        if self.extensions.manager_request.is_none() {
            let request = self.next_id;
            self.next_id += 1;
            self.extensions.manager_request = Some(request);
            self.engine(ui.ctx())
                .create(request, ui.ctx().pixels_per_point());
        }
    }

    pub(in crate::ui) fn extension_sidebar(
        &mut self,
        ui: &Ui,
        content: Rect,
        forward: bool,
        page_keys: bool,
    ) {
        let blocked = self.blocked(ui.ctx());
        let ext = &mut self.extensions;
        let Some(panel) = ext
            .sidebars
            .iter_mut()
            .find(|p| Some(p.view) == ext.visible_sidebar)
        else {
            return;
        };

        let area = ui
            .available_rect_before_wrap()
            .with_min_x(content.right() + 1.);
        let top = area.with_max_y(area.top() + 32.);
        let page = area.with_min_y(top.bottom());
        let title = ext
            .actions
            .iter()
            .find(|a| a.sidebar && a.id == panel.id)
            .map_or(panel.id.as_str(), |a| {
                a.state(self.tabs[self.active].view).title.as_str()
            });
        let engine = self.engine.as_mut().unwrap();
        if header(ui, top, title, "Close sidebar") {
            let view = panel.view;
            ext.close_sidebar(engine, view);

            return;
        }

        if ui.ctx().egui_wants_keyboard_input() || !page_keys {
            ext.sidebar_keyboard = false;
        }
        if forward && !blocked && ui.input(|i| i.pointer.any_pressed()) {
            ext.sidebar_keyboard = ui.input(|i| {
                i.pointer
                    .interact_pos()
                    .is_some_and(|pos| page.contains(pos))
            });
        }

        let keyboard = ext.sidebar_keyboard && page_keys && !blocked && ui.input(|i| i.focused);
        panel.page(
            ui,
            engine,
            &mut self.dropdown,
            page,
            forward && !blocked,
            keyboard,
        );
        ui.painter()
            .vline(area.left(), area.y_range(), (1., palette(ui).line));
    }

    pub(in crate::ui) fn extension_popup(&mut self, ui: &Ui, page_keys: bool) {
        let ext = &mut self.extensions;
        let Some(popup) = &mut ext.popup else {
            return;
        };

        let ctx = ui.ctx();
        let engine = self.engine.as_mut().unwrap();
        let interactive = ext.prompts.is_empty()
            && !ext.choose_file
            && ext.menu.is_none()
            && !self.dropdown.is_open();
        if Some(popup.owner) != self.tabs[self.active].view
            || interactive
                && ctx.input(|i| {
                    !i.focused
                        || i.key_pressed(Key::Escape)
                        || (!popup.ready && i.pointer.any_pressed())
                })
        {
            ext.dismiss_popup(engine);
            return;
        }

        let bounds = ctx.content_rect().shrink(8.);
        let top = ext.anchor.y.min(bounds.bottom() - 64.);
        let size = popup
            .size
            .max(vec2(1., 1.))
            .min(vec2(bounds.width(), bounds.bottom() - top - 32.));
        popup.panel.resize(engine, size, ctx.pixels_per_point());
        if !popup.ready {
            return;
        }

        let width = size.x.max(200.).min(bounds.width());
        let right = ext.anchor.x.clamp(bounds.left() + width, bounds.right());
        let rect = Align2::RIGHT_TOP.anchor_size(pos2(right, top), vec2(width, size.y + 32.));
        if interactive
            && ctx.input(|i| {
                i.pointer.any_click()
                    && !i
                        .pointer
                        .interact_pos()
                        .is_some_and(|pos| rect.contains(pos))
            })
        {
            ext.dismiss_popup(engine);
            return;
        }

        let title = ext
            .actions
            .iter()
            .find(|a| a.id == popup.panel.id)
            .map_or("Extension", |a| a.name.as_str());
        let shown = popup.shown.get_or_insert_with(|| {
            engine.popup_shown(popup.panel.view);
            Instant::now()
        });
        // Match Ladybird's delay for clicks intended for the page underneath.
        let input = interactive && shown.elapsed() >= Duration::from_millis(400);
        let response = Area::new(Id::unique(("extension_popup", popup.panel.view)))
            .order(Order::Foreground)
            .fixed_pos(rect.min)
            .movable(false)
            .fade_in(false)
            .show(ctx, |ui| {
                let (frame, _) = ui.allocate_exact_size(rect.size(), Sense::hover());
                ui.painter().rect_filled(frame, 6., palette(ui).surface);
                ui.painter()
                    .rect_stroke(frame, 6., (1., palette(ui).line), StrokeKind::Outside);
                let page = Rect::from_min_size(frame.min + vec2((width - size.x) / 2., 32.), size);
                popup.panel.page(
                    ui,
                    engine,
                    &mut self.dropdown,
                    page,
                    input,
                    input && page_keys && !ctx.egui_wants_keyboard_input(),
                );

                header(
                    ui,
                    frame.with_max_y(page.top()),
                    title,
                    "Close extension popup",
                )
            });
        if response.inner {
            ext.dismiss_popup(engine);
        }
    }
}

use eframe::egui::{
    Context, Key, Modifiers, Rect, Ui, ViewportBuilder, ViewportCommand, ViewportId, vec2,
};
use url::Url;

use super::{Extensions, Panel, menus::OpenMenu};
use crate::{
    engine::{Action, Engine},
    ui::{
        Browser,
        chrome::caption,
        dropdown::Dropdown,
        icons::{self, Icon},
        permissions::Permissions,
        theme::palette,
    },
};

pub(super) struct PopupWindow {
    pub key: u64,
    pub panel: Panel,
    pub permissions: Permissions,
    origin: String,
    builder: ViewportBuilder,
    size: [u32; 2],
    focused: bool,
}

impl PopupWindow {
    pub fn new(
        key: u64,
        view: u64,
        name: String,
        origin: String,
        size: [u32; 2],
        focused: bool,
    ) -> Self {
        let builder = ViewportBuilder::default()
            .with_title(format!("{name} — Janua"))
            .with_inner_size(size.map(|v| v as f32))
            .with_min_inner_size([320., 240.])
            .with_active(focused);

        Self {
            key,
            panel: Panel::new(view, name),
            permissions: Permissions::default(),
            origin,
            builder,
            size,
            focused,
        }
    }

    fn id(&self) -> ViewportId {
        ViewportId::from_hash_of(("extension_window", self.key))
    }

    fn close(&self, engine: &mut Engine) {
        // The Hub needs the closing report before the last view goes away.
        engine.report_popup(self.key, self.panel.view, self.size, false, true);
        engine.close(self.panel.view);
    }

    fn show(
        &mut self,
        ui: &Ui,
        engine: &mut Engine,
        menu: Option<&mut OpenMenu>,
        dropdown: &mut Dropdown,
    ) -> bool {
        if ui.input(|i| i.viewport().close_requested())
            || ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::W))
        {
            return false;
        }

        let view = self.panel.view;
        if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F5)) {
            engine.act(view, Action::HardReload);
        }

        let rect = ui.available_rect_before_wrap();
        let size = [rect.width(), rect.height()].map(|v| v.round().max(1.) as u32);
        let focused = ui.input(|i| i.focused);
        if self.size != size || self.focused != focused {
            self.size = size;
            self.focused = focused;
            engine.report_popup(self.key, view, size, focused, false);
        }

        let bar = rect.with_max_y(rect.top() + 38.);
        ui.painter().rect_filled(bar, 0, palette(ui).bar);
        let mut button = Rect::from_center_size(bar.left_center() + vec2(20., 0.), vec2(30., 30.));
        for (icon, label, action, modifiers, key) in [
            (
                Icon::Back,
                "Back",
                Action::Back,
                Modifiers::ALT,
                Key::ArrowLeft,
            ),
            (
                Icon::Forward,
                "Forward",
                Action::Forward,
                Modifiers::ALT,
                Key::ArrowRight,
            ),
            (
                Icon::Reload,
                "Reload",
                Action::Reload,
                Modifiers::COMMAND,
                Key::R,
            ),
        ] {
            if icons::button(ui, button, icon, label, true).clicked()
                || ui.input_mut(|i| i.consume_key(modifiers, key))
            {
                engine.act(view, action);
            }
            button = button.translate(vec2(33., 0.));
        }

        if self.permissions.site.origin.is_some() {
            self.permissions
                .site_button(ui, button, engine, view, &self.origin);
            button = button.translate(vec2(33., 0.));
        }
        caption(
            ui,
            bar.with_min_x(button.left() + 5.),
            &self.origin,
            palette(ui).ink,
        );
        ui.painter()
            .hline(bar.x_range(), bar.bottom(), (1., palette(ui).line));
        let page = rect.with_min_y(bar.bottom() + 1.);
        let blocked = self.permissions.pending() || eframe::egui::Popup::is_any_open(ui.ctx());
        self.panel.page(
            ui,
            engine,
            dropdown,
            page,
            menu.is_none() && !blocked,
            focused && !blocked,
        );
        if let Some(menu) = menu {
            menu.show_page(ui, engine, page, None);
        } else {
            self.permissions.show(ui.ctx(), engine, &self.origin);
        }

        true
    }
}

impl Extensions {
    pub(in crate::ui) fn window_url(&mut self, view: u64, url: &str) {
        if let Some(window) = self.windows.iter_mut().find(|w| w.panel.view == view) {
            window.origin = Url::parse(url)
                .map(|url| url.origin().ascii_serialization())
                .unwrap_or_default();
        }
    }
}

impl Browser {
    pub(in crate::ui) fn activate_view(&mut self, ctx: &Context, view: u64) -> Option<()> {
        if let Some(i) = self.by_view(view) {
            self.select(i);
        } else {
            let window = self
                .extensions
                .windows
                .iter()
                .find(|w| w.panel.view == view)?;
            ctx.send_viewport_cmd_to(window.id(), ViewportCommand::Focus);
        }

        Some(())
    }

    pub(in crate::ui) fn remove_view(&mut self, ctx: &Context, view: u64) -> Option<()> {
        if let Some(i) = self.by_view(view) {
            self.close(ctx, i);
        } else {
            self.remove_popup(|w| w.panel.view == view)?;
        }

        Some(())
    }

    pub(super) fn remove_popup(&mut self, matches: impl Fn(&PopupWindow) -> bool) -> Option<()> {
        let windows = &mut self.extensions.windows;
        let i = windows.iter().position(matches)?;
        windows.remove(i).close(self.engine.as_mut().unwrap());

        Some(())
    }

    pub(in crate::ui) fn extension_windows(&mut self, ctx: &Context) {
        let Some(engine) = &mut self.engine else {
            return;
        };

        self.extensions.windows.retain_mut(|window| {
            let open = ctx.show_viewport_immediate(window.id(), window.builder.clone(), |ui, _| {
                let menu = self
                    .extensions
                    .menu
                    .as_mut()
                    .filter(|m| m.data.view == window.panel.view);

                window.show(ui, engine, menu, &mut self.dropdown)
            });
            if !open {
                window.close(engine);
                ctx.request_repaint();
            }

            open
        });
    }
}

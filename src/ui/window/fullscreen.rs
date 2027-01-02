use eframe::egui::{Color32, Context, FontId, Rect, Ui, ViewportCommand, vec2};
use url::Url;

use crate::ui::Browser;

const ENTER_TIMEOUT: f64 = 3.;
const HINT_DURATION: f64 = 3.;

pub(in crate::ui) struct Fullscreen {
    view: u64,
    was_fullscreen: bool,
    restore_maximized: bool,
    entered: bool,
    deadline: f64,
    hint: String,
}

impl Browser {
    fn fullscreen_allowed(&self, ctx: &Context, view: u64) -> bool {
        let tab = &self.tabs[self.active];

        tab.view == Some(view)
            && !tab.crashed
            && !tab.url.is_empty()
            && !self.focus_address
            && !self.editing_chrome(ctx)
            && !self.suggestions.is_open()
            && !self.passwords.has_site_prompt()
            && !self.blocked_by_chrome(ctx)
            && !ctx.input(|i| i.viewport().close_requested())
    }

    pub(in crate::ui) fn request_fullscreen(
        &mut self,
        ctx: &Context,
        _frame: &eframe::Frame,
        view: u64,
    ) {
        if !self.fullscreen_allowed(ctx, view)
            || self.dropdown.is_open()
            || self.shown != Some(view)
            || !self.focused
            || !ctx.input(|i| i.focused)
        {
            self.engine.as_ref().unwrap().deny_fullscreen(view);
            return;
        }

        if self.fullscreen.is_some() {
            return;
        }

        if self.tabs[self.active].find.open {
            self.close_find(ctx);
        }

        self.sidebar_hovered = false;
        self.extensions.focus_page();
        #[cfg(windows)]
        super::windows::uninstall(_frame);

        let url = Url::parse(&self.tabs[self.active].url).ok();
        let host = url.as_ref().and_then(Url::host_str).unwrap_or("This page");
        let (was_fullscreen, now) = ctx.input(|i| (i.viewport().fullscreen == Some(true), i.time));

        // Windows otherwise constrains the fullscreen window to the work area.
        let restore_maximized =
            cfg!(windows) && !was_fullscreen && ctx.input(|i| i.viewport().maximized == Some(true));

        self.fullscreen = Some(Fullscreen {
            view,
            was_fullscreen,
            restore_maximized,
            entered: false,
            deadline: now + ENTER_TIMEOUT,
            hint: format!("{host} is full screen. Press Esc to exit."),
        });

        if restore_maximized {
            ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
        }
        if !was_fullscreen {
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(true));
        }
    }

    pub(in crate::ui) fn exit_fullscreen(&mut self, ctx: &Context, requested_by: Option<u64>) {
        let Some(state) = self
            .fullscreen
            .take_if(|s| requested_by.is_none_or(|view| view == s.view))
        else {
            return;
        };

        if let Some(engine) = &self.engine
            && self.by_view(state.view).is_some()
        {
            if state.entered {
                if requested_by.is_none() {
                    engine.exit_fullscreen(state.view);
                }
                engine.set_fullscreen(state.view, false);
            } else {
                engine.deny_fullscreen(state.view);
            }
        }

        if !state.was_fullscreen {
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
        }
        if state.restore_maximized {
            ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
        }
    }

    pub(in crate::ui) fn update_fullscreen(&mut self, ctx: &Context) {
        let Some(state) = &self.fullscreen else {
            return;
        };

        let (fullscreen, now) = ctx.input(|i| (i.viewport().fullscreen == Some(true), i.time));
        if !self.fullscreen_allowed(ctx, state.view)
            || self.tabs[self.active].find.open
            || !fullscreen && (state.entered || now >= state.deadline)
        {
            self.exit_fullscreen(ctx, None);
            return;
        }

        if state.entered {
            return;
        }

        // Confirm only after the native window has entered fullscreen.
        if !fullscreen {
            ctx.request_repaint_after_secs((state.deadline - now) as f32);
            return;
        }

        let state = self.fullscreen.as_mut().unwrap();
        self.engine
            .as_ref()
            .unwrap()
            .set_fullscreen(state.view, true);
        state.entered = true;
        state.deadline = now + HINT_DURATION;
        ctx.request_repaint_after_secs(HINT_DURATION as f32);
    }
}

impl Fullscreen {
    pub(in crate::ui) fn show_hint(&self, ui: &Ui) {
        if !self.entered || ui.input(|i| i.time >= self.deadline) {
            return;
        }

        let painter = ui.painter();
        let text = painter.layout(
            self.hint.clone(),
            FontId::proportional(15.),
            Color32::WHITE,
            ui.max_rect().width() - 60.,
        );
        let center = ui.max_rect().center_top() + vec2(0., 32. + text.size().y / 2.);
        let rect = Rect::from_center_size(center, text.size());
        painter.rect_filled(rect.expand2(vec2(16., 10.)), 12., Color32::from_gray(30));
        painter.galley(rect.min, text, Color32::WHITE);
    }
}

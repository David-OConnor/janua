use eframe::egui::{
    CentralPanel, Context, Key, Modifiers, Popup, Pos2, Rect, ViewportBuilder, ViewportCommand,
    ViewportId, vec2,
};

use super::{BookmarkUi, Browser, TabTarget};

fn manager_id() -> ViewportId {
    ViewportId::from_hash_of("manage_bookmarks")
}

fn focus(ctx: &Context, id: ViewportId) {
    if ctx.input(|i| i.raw.viewports.get(&id).and_then(|info| info.minimized) == Some(true)) {
        ctx.send_viewport_cmd_to(id, ViewportCommand::Minimized(false));
    }

    ctx.send_viewport_cmd_to(id, ViewportCommand::Focus);
}

impl BookmarkUi {
    pub(in crate::ui) fn open_manager(&mut self, ctx: &Context) {
        if self.window.is_some() {
            focus(ctx, manager_id());
            return;
        }

        let initial = (ctx.content_rect().size() * 0.92).min(vec2(1080., 720.));
        let mut size = self.layout.size.unwrap_or(initial);
        let (browser, monitor) =
            ctx.input(|i| (i.viewport().outer_rect, i.viewport().monitor_size));
        if let Some(monitor) = monitor {
            size = size.min(monitor * 0.95);
        }

        let mut builder = ViewportBuilder::default()
            .with_title("Manage bookmarks")
            .with_inner_size(size)
            .with_min_inner_size([460., 240.])
            .with_maximized(self.layout.maximized)
            .with_active(true);

        // Leave placement to the OS if the saved title bar could be off-screen.
        if let Some(pos) = self.layout.position {
            let title = pos + vec2(size.x * 0.5, 12.);
            if browser.is_some_and(|rect| rect.contains(title))
                || monitor.is_some_and(|size| Rect::from_min_size(Pos2::ZERO, size).contains(title))
            {
                builder = builder.with_position(pos);
            }
        }

        self.layout.restore_folders = true;
        self.layout.restore_items = true;
        self.window = Some(builder);
    }

    fn close_manager(&mut self) {
        self.window = None;
        self.manager_popup = false;
        self.clipboard = None;

        if self.manager_prompt {
            self.editor = None;
            self.remove = None;
            self.manager_prompt = false;
        }
        if !self.browser_dialog() {
            self.status = None;
        }
    }
}

impl Browser {
    pub(super) fn bookmark_manager(&mut self, ctx: &Context) {
        let Some(builder) = self.bookmark_ui.window.clone() else {
            return;
        };

        let mut open = None;
        let mut close = false;
        ctx.show_viewport_immediate(manager_id(), builder, |ui, _| {
            close |= ui.input_mut(|i| {
                i.viewport().close_requested() || i.consume_key(Modifiers::COMMAND, Key::W)
            });
            if close || ui.input(|i| i.viewport().minimized == Some(true)) {
                self.bookmark_ui.manager_popup = false;
                return;
            }

            let state = &mut self.bookmark_ui;
            state.layout.maximized = ui.input(|i| i.viewport().maximized.unwrap_or(false));
            if !state.layout.maximized {
                state.layout.position = ui.input(|i| i.viewport().outer_rect.map(|r| r.min));
                state.layout.size = Some(ui.ctx().content_rect().size());
            }

            let browser_dialog = state.browser_dialog();
            let escape = !state.manager_prompt && !Popup::is_any_open(ui.ctx());
            CentralPanel::default().show(ui, |ui| {
                if browser_dialog {
                    ui.disable();
                }

                self.manager(ui, &mut open);
            });

            if !browser_dialog && self.bookmark_ui.editing() {
                self.bookmark_ui.manager_prompt = true;
                self.bookmark_prompt(ui.ctx());
                self.bookmark_ui.manager_prompt = self.bookmark_ui.editing();
            }

            self.bookmark_ui.manager_popup = Popup::is_any_open(ui.ctx());
            close |= escape && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        });

        if close {
            self.bookmark_ui.close_manager();
            ctx.request_repaint();
        }

        // Navigate with the browser's focus and display scale.
        if let Some((url, target)) = open {
            let activate =
                target == TabTarget::Current || self.preferences.data.browsing.focus_bookmark_tabs;
            self.open_bookmark(ctx, &url, target);
            if activate {
                focus(ctx, ViewportId::ROOT);
            }
        }
    }
}

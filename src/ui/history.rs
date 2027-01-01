use eframe::egui::{
    Atom, AtomExt, Button, Context, Event, Image, Key, Modifiers, ScrollArea, Ui, vec2,
};

use super::{
    Browser, HISTORY, TabTarget,
    icons::{self, Icon},
};
use crate::{engine::Action, history::Entry};

// Cmd+H hides the app on macOS.
pub(super) const SHORTCUT: (Key, &str) = if cfg!(target_os = "macos") {
    (Key::Y, "Cmd+Y")
} else {
    (Key::H, "Ctrl+H")
};

pub(super) fn clear_data_shortcut(ctx: &Context) -> bool {
    let modifiers = Modifiers::COMMAND | Modifiers::SHIFT;

    ctx.input_mut(|input| {
        // egui-winit translates Shift+Delete to Cut even with Ctrl held.
        if cfg!(windows)
            && input.modifiers.matches_exact(modifiers)
            && let Some(index) = input.events.iter().position(|e| matches!(e, Event::Cut))
        {
            input.events.remove(index);
            return true;
        }

        input.consume_key(modifiers, Key::Delete)
            || (cfg!(target_os = "macos") && input.consume_key(modifiers, Key::Backspace))
    })
}

fn command(label: &'static str, shortcut: &'static str) -> Button<'static> {
    let space = Atom::default().atom_size(vec2(16., 16.));

    Button::new((space, label)).gap(6.).shortcut_text(shortcut)
}

impl Browser {
    pub(super) fn refresh_history(&mut self, except: Option<u64>) {
        self.suggestions = Default::default();
        let Some(engine) = &self.engine else {
            return;
        };

        for tab in &self.tabs {
            if tab.url == HISTORY
                && tab.view != except
                && let Some(view) = tab.view
            {
                engine.act(view, Action::Reload);
            }
        }
    }

    pub(super) fn view_history(&mut self, ctx: &Context) {
        if let Some(index) = self.tabs.iter().position(|tab| tab.url == HISTORY) {
            self.select(index);
            self.act(ctx, Action::Reload);
            return;
        }

        let index = self.add_tab(true);
        self.open(ctx, index, HISTORY.into(), None);
    }

    pub(super) fn home(&mut self, ctx: &Context) {
        self.save_new_tab_url();
        let url = self.preferences.data.new_tab_url.clone();
        if !url.is_empty() {
            self.navigate(ctx, &url);
            return;
        }

        if self.active < self.pinned && !self.tabs[self.active].url.is_empty() {
            self.new_tab();
            return;
        }

        if !self.tabs[self.active].url.is_empty() {
            self.open(ctx, self.active, "about:newtab".into(), None);
        }

        self.address.clear();
        self.focus_address = true;
    }

    pub(super) fn history_menu(&mut self, ui: &mut Ui) {
        ui.set_width((ui.ctx().content_rect().width() - 298.).clamp(280., 386.));
        ui.spacing_mut().item_spacing.y = 0.;

        let tab = &self.tabs[self.active];
        for (label, shortcut, enabled, action) in [
            ("Back", "Alt+Left", tab.back, Action::Back),
            ("Forward", "Alt+Right", tab.forward, Action::Forward),
        ] {
            if ui.add_enabled(enabled, command(label, shortcut)).clicked() {
                self.act(ui.ctx(), action);
                ui.close();
            }
        }
        if ui.add(command("Home", "Alt+Home")).clicked() {
            self.home(ui.ctx());
            ui.close();
        }
        ui.separator();

        if !self.private {
            match self.history.recent() {
                Ok(entries) if !entries.is_empty() => {
                    if let Some((url, target)) = recent_entries(ui, entries) {
                        self.navigate_url(ui.ctx(), &url, target);
                        ui.close();
                    }
                    ui.separator();
                }
                Ok(_) => {}
                Err(err) => {
                    ui.weak("Could not load history")
                        .on_hover_text(err.to_string());
                }
            }
        }

        if ui.add(command("View History", SHORTCUT.1)).clicked() {
            self.view_history(ui.ctx());
            ui.close();
        }
        if ui
            .add(command("Clear Browsing Data…", command_key!("Shift+Del")))
            .clicked()
        {
            self.clear_data_settings(ui.ctx());
            ui.close();
        }
    }
}

fn recent_entries(ui: &mut Ui, entries: &[Entry]) -> Option<(String, TabTarget)> {
    let row_height = ui.spacing().interact_size.y;
    let available = ui.ctx().content_rect().height() - 5. * row_height - 48.;
    let rows = (available / row_height)
        .floor()
        .clamp(1., entries.len() as f32);
    let height = rows * row_height;
    let mut open = None;

    ScrollArea::vertical()
        .id_salt("recent history")
        .min_scrolled_height(height)
        .max_height(height)
        .show(ui, |ui| {
            for entry in entries {
                let title = if entry.title.is_empty() {
                    &entry.url
                } else {
                    &entry.title
                };
                let size = vec2(16., 16.);
                let icon = if let Some(texture) =
                    entry.icon.as_ref().and_then(|icon| icon.texture(ui.ctx()))
                {
                    Atom::from(Image::new((texture.id(), size)))
                } else {
                    Atom::paint(size, |ui, args| {
                        icons::draw(
                            ui.painter(),
                            args.rect.center(),
                            Icon::Globe,
                            args.fallback_text_color,
                            0.78,
                        );
                    })
                };

                let hit = ui
                    .add(Button::new((icon, title)).gap(6.).truncate())
                    .on_hover_text(&entry.url);
                if let Some(target) = TabTarget::for_click(&hit, TabTarget::NewFromLink) {
                    open = Some((entry.url.clone(), target));
                }
            }
        });

    open
}

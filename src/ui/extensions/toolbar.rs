use eframe::egui::{
    Align2, Button, Color32, CursorIcon, FontId, Popup, PopupCloseBehavior, Rect, ScrollArea,
    Sense, Ui, pos2, vec2,
};

use super::menus::{OpenMenu, chrome_items};
use crate::{
    engine::{
        Engine,
        extensions::{Action, ActionState},
    },
    ui::{
        Browser,
        icons::{self, Icon},
        menu::menu_style,
        theme::palette,
    },
};

fn paint_icon(ui: &Ui, rect: Rect, state: &ActionState) {
    let center = rect.center();
    let p = ui.painter();
    if let Some(icon) = &state.icon {
        let tint = Color32::from_white_alpha(if state.enabled { 255 } else { 110 });
        p.image(
            icon.id(),
            Rect::from_center_size(center, vec2(20., 20.)),
            Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
            tint,
        );
    } else {
        icons::draw(
            p,
            center,
            Icon::Extensions,
            if state.enabled {
                palette(ui).ink
            } else {
                Color32::GRAY
            },
            1.,
        );
    }

    if !state.badge.is_empty() {
        let text: String = state.badge.chars().take(4).collect();
        let galley = p.layout_no_wrap(
            text,
            FontId::proportional(10.),
            state.foreground.unwrap_or(Color32::WHITE),
        );
        let badge =
            Align2::RIGHT_BOTTOM.anchor_size(rect.right_bottom(), galley.size() + vec2(4., 1.));
        p.rect_filled(badge, 3., state.background.unwrap_or(palette(ui).blue));
        p.galley(badge.min + vec2(2., 0.), galley, Color32::WHITE);
    }
}

fn controls(
    ui: &mut Ui,
    engine: &mut Engine,
    action: &Action,
    view: Option<u64>,
    menu: &mut Option<OpenMenu>,
) {
    let label = if action.pinned {
        "Unpin from toolbar"
    } else {
        "Pin to toolbar"
    };
    if ui.button(label).clicked() {
        engine.pin_extension(&action.id, !action.pinned);
        ui.close();
    }
    if let Some(view) = view {
        if action.options && ui.button("Options").clicked() {
            engine.extension_options(view, &action.id);
            ui.close();
        }
        chrome_items(ui, menu, engine, view, Some(&action.id));
    }
}

fn menu_action(
    ui: &mut Ui,
    engine: &mut Engine,
    action: &Action,
    view: Option<u64>,
    menu: &mut Option<OpenMenu>,
) {
    let state = action.state(view);
    if action.page_action && !state.enabled {
        return;
    }

    ui.push_id((&action.id, action.sidebar), |ui| {
        ui.horizontal(|ui| {
            let (icon, _) = ui.allocate_exact_size(vec2(26., 26.), Sense::hover());
            paint_icon(ui, icon, state);
            let name = if action.sidebar {
                format!("{} (sidebar)", action.name)
            } else {
                action.name.clone()
            };
            ui.add_enabled_ui(state.enabled && view.is_some(), |ui| {
                let button = Button::new(name).truncate().frame(false);
                if ui
                    .add_sized([183., 28.], button)
                    .on_hover_text(&state.title)
                    .clicked()
                    && let Some(view) = view
                {
                    engine.extension_action(view, action);
                    ui.close();
                }
            });
            ui.menu_button("…", |ui| controls(ui, engine, action, view, menu));
        });
    });
}

impl Browser {
    pub(in crate::ui) fn extension_toolbar(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        stacked: bool,
    ) -> f32 {
        let at = |x| Rect::from_center_size(pos2(x, area.center().y), vec2(31., 31.));

        let ext = &mut self.extensions;
        let view = self.tabs[self.active].view;
        let mut right = area.right() - 11.;
        ext.anchor = pos2(right, area.bottom());
        let Some(engine) = &mut self.engine else {
            return right;
        };
        if ext.actions.is_empty() {
            return right;
        }

        let menu = icons::button(ui, at(right - 15.), Icon::Extensions, "Extensions", true);
        right -= 36.;
        let mut manage = false;
        Popup::menu(&menu)
            .style(menu_style)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_width(278.);
                ui.strong("Extensions");
                ui.separator();
                let height = (ui.ctx().content_rect().height() - 190.).clamp(80., 460.);
                ScrollArea::vertical().max_height(height).show(ui, |ui| {
                    for action in &ext.actions {
                        menu_action(ui, engine, action, view, &mut ext.menu);
                    }
                });
                ui.separator();
                if ui.button("Manage extensions…").clicked() {
                    manage = true;
                    ui.close();
                }
            });

        for action in &ext.actions {
            let state = action.state(view);
            if !(action.pinned || action.page_action)
                || action.page_action && !state.enabled
                || right - area.left() < if stacked { 146. } else { 340. }
            {
                continue;
            }

            let rect = at(right - 15.);
            let enabled = state.enabled && view.is_some();
            let hit = ui.interact(
                rect,
                ui.scope_id().with((&action.id, action.sidebar)),
                Sense::click(),
            );
            let open =
                ext.popup.as_ref().is_some_and(|p| p.panel.id == action.id) && !action.sidebar;
            if open {
                ext.anchor.x = right;
            }
            if open || hit.hovered() {
                ui.painter().rect_filled(rect, 6., palette(ui).hover);
            }
            paint_icon(ui, rect, state);
            if enabled
                && !open
                && hit.clicked()
                && let Some(view) = view
            {
                engine.extension_action(view, action);
            }
            hit.context_menu(|ui| controls(ui, engine, action, view, &mut ext.menu));
            hit.on_hover_cursor(if enabled {
                CursorIcon::PointingHand
            } else {
                CursorIcon::Default
            })
            .on_hover_text(if state.title.is_empty() {
                &action.name
            } else {
                &state.title
            });
            right -= 34.;
        }

        if manage {
            self.open_extensions();
        }

        right
    }
}

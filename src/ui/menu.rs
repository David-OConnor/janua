use eframe::egui::{
    self, Align, Atom, Button, Color32, CursorIcon, Layout, Popup, PopupCloseBehavior, Rect,
    RichText, ScrollArea, Sense, Ui, UiBuilder, ViewportCommand, pos2, scroll_area, vec2,
};

use super::{
    Browser,
    bookmarks::{BookmarkAction, BookmarkDrag, BookmarkUi, scroll_while_dragging},
    icons::{self, Icon},
};
use crate::{
    bookmarks::{Item, Location},
    engine::Action,
};

const MENU_CENTER_X: f32 = 23.;
const MENU_SIZE: egui::Vec2 = vec2(32., 30.);
pub(super) const MENU_RIGHT: f32 = MENU_CENTER_X + MENU_SIZE.x / 2.;

pub(super) fn menu_style(style: &mut egui::Style) {
    egui::menu::menu_style(style);
    style.spacing.button_padding = vec2(9., 4.);
    style.spacing.interact_size.y = 26.;
    style.spacing.item_spacing.y = 1.;
    style.visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(22, 100, 195);
    style.visuals.widgets.hovered.fg_stroke.color = Color32::WHITE;
}

pub(super) fn folder_menu(
    ui: &mut Ui,
    items: &[Item],
    parent: &Location,
    offset: usize,
    menu_top: f32,
    state: &mut BookmarkUi,
    action: &mut Option<BookmarkAction>,
) {
    const SCROLL_ID: &str = "bookmarks";

    ui.set_width(258.);
    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);

    if items.is_empty() {
        ui.weak("Empty folder");
        return;
    }

    let height = ui.spacing().interact_size.y;
    let gap = ui.spacing().item_spacing.y;
    let step = height + gap;

    let margins = egui::Frame::popup(ui.style()).total_margin().sum().y;
    let available = ui.ctx().content_rect().bottom() - menu_top - margins;
    let capacity = ((available + gap) / step).floor().max(2.) as usize;
    let visible = if items.len() > capacity {
        capacity - 1
    } else {
        items.len()
    };

    // Allocate whole rows beyond egui's default popup height.
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), visible as f32 * step - gap));
    let mut list = ui.new_child(UiBuilder::new().max_rect(rect));
    let mut scroll = ScrollArea::vertical()
        .id_salt(SCROLL_ID)
        .min_scrolled_height(height);
    let mut over_arrow = false;

    if visible < items.len() {
        let id = list.make_persistent_id(egui::IdSalt::new(SCROLL_ID));
        let offset = scroll_area::State::load(ui.ctx(), id)
            .unwrap_or_default()
            .clamped_offset()
            .y;
        let end = (items.len() - visible) as f32 * step;

        let (_, button) = ui.allocate_space(vec2(ui.available_width(), height));
        let hit = icons::button(ui, button, Icon::Down, "Scroll down", offset < end);
        over_arrow = hit.contains_pointer();

        if hit.clicked() {
            let page = (rect.height() - height).max(step);
            let next = (offset / step).ceil() * step + page;
            scroll = scroll.vertical_scroll_offset(next.min(end));
        }
    }

    let drag = BookmarkDrag::in_folder(ui.ctx(), parent);
    scroll.show_rows(&mut list, height, items.len(), |ui, rows| {
        if drag.is_some() {
            scroll_while_dragging(ui, height);
        }

        for i in rows {
            if ui.next_widget_position().y >= ui.clip_rect().bottom() {
                break;
            }

            let index = offset + i;
            let item = &items[i];
            let hit = match item {
                Item::Link(link) => {
                    let icon = link
                        .icon
                        .as_ref()
                        .and_then(|icon| icon.texture(ui.ctx()))
                        .map(|texture| egui::Image::new((texture.id(), vec2(16., 16.))));

                    ui.add(
                        Button::opt_image_and_text(icon, Some(link.name.as_str().into()))
                            .sense(Sense::click_and_drag())
                            .truncate(),
                    )
                }
                Item::Folder { children, .. } => {
                    let mut submenu = egui::menu::SubMenuButton::new(item.display_name());
                    submenu.button = submenu.button.sense(Sense::click_and_drag());

                    // Submenu hover ignores clipping and active drags.
                    if over_arrow || drag.is_some() {
                        ui.add(submenu.button)
                    } else {
                        submenu
                            .ui(ui, |ui| {
                                folder_menu(
                                    ui,
                                    children,
                                    &parent.child(index),
                                    0,
                                    menu_top,
                                    state,
                                    action,
                                );
                            })
                            .0
                    }
                }
                Item::Separator => {
                    let (rect, hit) =
                        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
                    ui.painter().hline(
                        rect.x_range(),
                        rect.center().y,
                        ui.visuals().widgets.noninteractive.bg_stroke,
                    );

                    hit
                }
            };

            let row = hit.rect.expand2(vec2(0., gap / 2.));
            if let Some(drag) = &drag
                && !over_arrow
                && ui.rect_contains_pointer(row)
                && let Some(pointer) = ui.ctx().pointer_interact_pos()
            {
                let (slot, line) = if drag.before(index, pointer.y - row.center().y) {
                    (index, [row.left_top(), row.right_top()])
                } else {
                    (index + 1, [row.left_bottom(), row.right_bottom()])
                };
                *action = drag.drop_at(ui, slot, line);
            }

            if !matches!(item, Item::Separator)
                && let Some(open) = state.item_response(hit, item, parent, index)
            {
                *action = Some(open);
                ui.close();
            }
        }
    });
}

impl Browser {
    pub(super) fn app_menu(&mut self, ui: &mut Ui, area: Rect) {
        let center = pos2(area.left() + MENU_CENTER_X, area.center().y);
        let rect = Rect::from_center_size(center, MENU_SIZE);
        let hit = ui
            .interact(rect, ui.scope_id().with("app_menu"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text("Janua menu");
        let menu = Popup::menu(&hit)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .style(menu_style)
            .gap(4.);

        if hit.hovered() || menu.is_open() {
            ui.painter()
                .rect_filled(rect, 6, Color32::from_white_alpha(35));
        }
        ui.painter().image(
            self.icon.id(),
            Rect::from_center_size(center, vec2(23., 23.)),
            Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
            Color32::WHITE,
        );

        menu.show(|ui| {
            ui.set_width(258.);
            if ui
                .add(Button::new("New tab").shortcut_text(command_key!("T")))
                .clicked()
            {
                self.new_tab();
                ui.close();
            }
            if ui
                .add(Button::new("New private window").shortcut_text(command_key!("Shift+N")))
                .clicked()
            {
                self.open_private_window(None);
                ui.close();
            }
            if ui
                .add_enabled(
                    !self.closed.is_empty(),
                    Button::new("Reopen closed tab").shortcut_text(command_key!("Shift+T")),
                )
                .clicked()
            {
                self.reopen(ui.ctx(), 0);
                ui.close();
            }

            ui.separator();
            ui.menu_button("History", |ui| self.history_menu(ui));
            ui.menu_button("Bookmarks", |ui| self.bookmarks_menu(ui));
            ui.separator();

            if ui
                .add_enabled(
                    self.tabs[self.active].can_find(),
                    Button::new("Find in page").shortcut_text(command_key!("F")),
                )
                .clicked()
            {
                self.focus_find = true;
                ui.ctx().request_repaint();
                ui.close();
            }

            ui.add_enabled_ui(self.tabs[self.active].view.is_some(), |ui| {
                ui.horizontal(|ui| {
                    ui.add_space(9.);
                    ui.label("Zoom");
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        for (label, hint, action) in [
                            ("+", command_key!("Zoom in  ·  ", "+"), Action::ZoomIn),
                            (
                                "Reset",
                                command_key!("Reset zoom  ·  ", "0"),
                                Action::ResetZoom,
                            ),
                            ("−", command_key!("Zoom out  ·  ", "−"), Action::ZoomOut),
                        ] {
                            if ui.button(label).on_hover_text(hint).clicked() {
                                self.act(ui.ctx(), action);
                            }
                        }
                    });
                });
            });
            ui.separator();
            if ui
                .add(Button::new("Settings").shortcut_text(command_key!(",")))
                .clicked()
            {
                self.open_settings();
                ui.close();
            }
            if ui.button("Quit").clicked() {
                ui.ctx().send_viewport_cmd(ViewportCommand::Close);
            }
        });
    }

    fn bookmarks_menu(&mut self, ui: &mut Ui) {
        ui.set_width(258.);
        let tab = &self.tabs[self.active];
        let label = if self.bookmarks.data.find(&tab.url).is_some() {
            "Edit bookmark…"
        } else {
            "Bookmark this page…"
        };

        if ui
            .add_enabled(
                !tab.url.is_empty() && !tab.is_settings(),
                Button::new(label).shortcut_text(command_key!("D")),
            )
            .clicked()
        {
            self.bookmark(ui.ctx());
            ui.close();
        }
        if ui
            .add(Button::new("Manage bookmarks…").shortcut_text(command_key!("Shift+O")))
            .clicked()
        {
            self.bookmark_ui.open_manager(ui.ctx());
            ui.close();
        }
        ui.separator();

        ui.scope(|ui| {
            // Checkboxes don't paint the blue menu row behind the text.
            ui.visuals_mut().widgets.hovered = ui.ctx().global_style().visuals.widgets.hovered;

            let mut show_bar = self.show_bookmark_bar();
            let label = (
                "Show bookmarks bar",
                Atom::grow(),
                RichText::new(command_key!("Shift+B")).weak(),
            );
            if ui.checkbox(&mut show_bar, label).changed() {
                self.toggle_bookmark_bar();
            }
        });

        let mut action = None;
        let menu_top = ui.next_widget_position().y;
        ui.menu_button("Bookmarks bar", |ui| {
            folder_menu(
                ui,
                &self.bookmarks.data.bar,
                &Location::BAR,
                0,
                menu_top,
                &mut self.bookmark_ui,
                &mut action,
            );
        });
        if !self.bookmarks.data.menu.is_empty() {
            ui.separator();
            folder_menu(
                ui,
                &self.bookmarks.data.menu,
                &Location::MENU,
                0,
                ui.next_widget_position().y,
                &mut self.bookmark_ui,
                &mut action,
            );
        }

        self.bookmark_action(ui.ctx(), action);
    }
}

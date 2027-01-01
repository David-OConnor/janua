use eframe::egui::{
    FocusDirection, FontId, Frame, Key, Margin, Modifiers, Popup, PopupCloseBehavior, Rect,
    RectAlign, Response, Role, ScrollArea, Sense, StrokeKind, TextEdit, Ui, WidgetInfo,
    style::ScrollStyle, vec2,
};

use super::{Bookmarks, Icon, Location, icons};
use crate::ui::{
    chrome::{caption, caption_at_size},
    theme::palette,
};

const ROW: f32 = 27.;

#[derive(Default)]
pub(super) struct FolderPicker {
    query: String,
    results: Vec<Location>,
    total: usize,
    cursor: usize,
}

impl FolderPicker {
    fn filter(&mut self, data: &Bookmarks, folder: &Location, exclude: Option<&Location>) {
        self.results.clear();
        self.cursor = 0;
        let query = self.query.trim().to_lowercase();
        let words: Vec<_> = query.split_whitespace().collect();
        data.visit(|candidate, _| {
            if exclude.is_some_and(|loc| loc.contains(candidate)) {
                return;
            }

            if query.is_empty() {
                if candidate == folder {
                    self.cursor = self.results.len();
                }
            } else {
                let name = candidate.folder_name(data).to_lowercase();
                if !words.iter().any(|word| name.contains(word)) {
                    return;
                }

                if words.len() > 1 {
                    let path = candidate.label(data).to_lowercase();
                    if !words.iter().all(|word| path.contains(word)) {
                        return;
                    }
                }
            }

            self.results.push(candidate.clone());
        });

        if query.is_empty() {
            self.total = self.results.len();
        } else {
            self.results.sort_by_cached_key(|loc| {
                let name = loc.folder_name(data).to_lowercase();

                (
                    name != query,
                    !name.starts_with(&query),
                    !name.contains(&query),
                )
            });
        }
    }

    fn search(&mut self, ui: &mut Ui, opening: bool) -> Response {
        if opening {
            self.query.clear();
        }

        let mut edit = ui.add(
            TextEdit::singleline(&mut self.query)
                .hint_text("Search folders")
                .desired_width(f32::INFINITY)
                .margin(Margin::symmetric(30, 6)),
        );
        icons::draw(
            ui.painter(),
            edit.rect.left_center() + vec2(15., 0.),
            Icon::Search,
            palette(ui).muted,
            0.75,
        );

        if opening {
            edit.request_focus();
        } else if !self.query.is_empty() {
            let rect =
                Rect::from_center_size(edit.rect.right_center() - vec2(15., 0.), vec2(22., 22.));
            if icons::button(ui, rect, Icon::Close, "Clear search", true).clicked() {
                self.query.clear();
                edit.mark_changed();
                edit.request_focus();
            }
        }

        edit
    }

    fn button(ui: &mut Ui, data: &Bookmarks, folder: &Location, width: f32) -> (Response, bool) {
        let height = ui.spacing().interact_size.y.max(ROW);
        let (rect, hit) = ui.allocate_exact_size(vec2(width, height), Sense::click());
        hit.widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, folder.label(data)));
        let id = Popup::default_response_id(&hit);
        let open = Popup::is_id_open(ui.ctx(), id);
        if hit.has_focus()
            && !open
            && (hit.gained_focus() && ui.input(|i| i.key_pressed(Key::Tab))
                || ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowDown)))
        {
            ui.memory_mut(|m| m.move_focus(FocusDirection::None));
            Popup::open_id(ui.ctx(), id);
        }

        let border = if open || hit.has_focus() {
            palette(ui).blue
        } else {
            palette(ui).line
        };
        ui.painter().rect_filled(
            rect,
            6.,
            if hit.hovered() {
                palette(ui).bar
            } else {
                palette(ui).surface
            },
        );
        ui.painter()
            .rect_stroke(rect, 6., (1., border), StrokeKind::Inside);
        folder_label(ui, data, folder, rect.with_max_x(rect.right() - 24.), true);
        let arrow = if open { Icon::Up } else { Icon::Down };
        icons::draw(
            ui.painter(),
            rect.right_center() - vec2(14., 0.),
            arrow,
            palette(ui).ink,
            0.8,
        );

        (hit.on_hover_text(folder.label(data)), open)
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        data: &Bookmarks,
        folder: &mut Location,
        exclude: Option<&Location>,
        width: f32,
    ) -> bool {
        let (hit, open) = Self::button(ui, data, folder, width);
        if !hit.enabled() {
            return false;
        }

        let screen = ui.ctx().content_rect();
        let above = hit.rect.top() - screen.top();
        let below = screen.bottom() - hit.rect.bottom();
        let align = if above > below {
            RectAlign::TOP_START
        } else {
            RectAlign::BOTTOM_START
        };
        let frame = Frame::popup(ui.style())
            .fill(palette(ui).surface)
            .stroke((1., palette(ui).line))
            .corner_radius(9.)
            .inner_margin(8);
        let width = width.max(360.).min(screen.width() - 16.);
        let popup = Popup::from_toggle_button_response(&hit)
            .align(align)
            .align_alternatives(&[])
            .gap(4.)
            .width(width)
            .frame(frame)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_width(width - frame.total_margin().sum().x);
                ui.spacing_mut().item_spacing.y = 6.;

                let step = |key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
                let down = step(Key::ArrowDown);
                let up = step(Key::ArrowUp);
                let edit = self.search(ui, !open);
                if down || up {
                    ui.memory_mut(|m| m.move_focus(FocusDirection::None));
                    edit.request_focus();
                }

                let reset = !open || edit.changed();
                if reset {
                    self.filter(data, folder, exclude);
                }

                let header = edit.rect.height() + ui.spacing().item_spacing.y;
                let available = above.max(below) - frame.total_margin().sum().y - header - 12.;
                let rows = (available / ROW)
                    .floor()
                    .clamp(2., 24.)
                    .min(self.total as f32);
                if above > below {
                    // Keep the search field still as results shrink.
                    ui.set_min_height(rows * ROW);
                }

                let enter = open && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
                if self.results.is_empty() {
                    ui.colored_label(palette(ui).muted, "No matching folders");
                    if enter {
                        edit.request_focus();
                    }

                    return false;
                }

                if down {
                    self.cursor = (self.cursor + 1).min(self.results.len() - 1);
                } else if up {
                    self.cursor = self.cursor.saturating_sub(1);
                }

                if self.list(ui, data, folder, rows, reset, down || up) || enter {
                    folder.clone_from(&self.results[self.cursor]);
                    ui.close();
                    return true;
                }

                false
            });

        popup.is_some_and(|popup| popup.inner)
    }

    fn list(
        &mut self,
        ui: &mut Ui,
        data: &Bookmarks,
        folder: &Location,
        rows: f32,
        reset: bool,
        reveal: bool,
    ) -> bool {
        let count = self.results.len();
        let rows = rows.min(count as f32);
        let height = rows * ROW;
        let mut scroll = ScrollArea::vertical()
            .min_scrolled_height(height)
            .max_height(height)
            .animated(false);
        if reset {
            let first = (self.cursor as f32 - (rows / 2.).floor()).clamp(0., count as f32 - rows);
            scroll = scroll.vertical_scroll_offset(first * ROW);
        }

        ui.spacing_mut().item_spacing.y = 0.;
        ui.spacing_mut().scroll = ScrollStyle::solid();
        ui.spacing_mut().scroll.fade.strength = 0.;
        let searching = !self.query.trim().is_empty();

        scroll
            .show_rows(ui, ROW, count, |ui, range| {
                if reveal {
                    let y = ui.max_rect().top() + (self.cursor as f32 - range.start as f32) * ROW;
                    ui.scroll_to_rect(
                        Rect::from_x_y_ranges(ui.max_rect().x_range(), y..=y + ROW),
                        None,
                    );
                }

                for i in range {
                    let location = &self.results[i];
                    let (rect, hit) =
                        ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
                    if hit.gained_focus() {
                        self.cursor = i;
                    }
                    if i == self.cursor {
                        ui.painter().rect_filled(rect, 5., palette(ui).selected);
                    } else if hit.hovered() {
                        ui.painter().rect_filled(rect, 5., palette(ui).bar);
                    }

                    let selected = location == folder;
                    let label = location.label(data);
                    hit.widget_info(|| WidgetInfo::selected(Role::Button, true, selected, &label));
                    folder_label(ui, data, location, rect, searching);
                    if selected {
                        ui.painter().rect_filled(
                            rect.with_max_x(rect.left() + 3.).shrink2(vec2(0., 4.)),
                            2.,
                            palette(ui).blue,
                        );
                    }

                    if hit.on_hover_text(label).clicked() {
                        self.cursor = i;
                        return true;
                    }
                }

                false
            })
            .inner
    }
}

fn folder_label(ui: &Ui, data: &Bookmarks, folder: &Location, rect: Rect, show_parent: bool) {
    let width = |label: &str, size| {
        ui.painter()
            .layout_no_wrap(
                label.to_owned(),
                FontId::proportional(size),
                palette(ui).ink,
            )
            .size()
            .x
    };

    let indent = if show_parent {
        0.
    } else {
        10. * folder.depth().min(7) as f32
    };
    let icon = rect.left_center() + vec2(15. + indent, 0.);
    icons::draw(ui.painter(), icon, Icon::Folder, palette(ui).muted, 0.8);
    let text = rect.with_min_x(icon.x + 14.).with_max_x(rect.right() - 10.);
    let caption_text = folder.folder_caption(data);
    let name = caption_text.as_ref();
    if !show_parent || folder.depth() == 0 {
        caption(ui, text, name, palette(ui).ink);
        return;
    }

    let split = text.left() + width(name, 13.).min(text.width() * 0.6);
    caption(ui, text.with_max_x(split), name, palette(ui).ink);

    let detail = text.with_min_x(split + 12.);
    let parent = folder.split().0;
    let mut path = parent.label(data);
    if parent.depth() > 0 && width(&path, 12.) > detail.width() {
        path = format!("… / {}", parent.folder_name(data));
    }

    caption_at_size(ui, detail, &path, palette(ui).muted, 12.);
}

use std::cmp::Reverse;

use eframe::egui::{
    Context, CursorIcon, Event, FocusDirection, Key, Modifiers, Popup, Rect, Response, ScrollArea,
    Sense, TextEdit, Ui,
    text::{CCursor, CCursorRange},
    vec2,
};

use super::{
    Browser,
    chrome::{caption, caption_at_size},
    icons::{self, Icon},
};
use crate::{bookmarks::Item, ui::theme::palette};

const LIMIT: usize = 8;

pub(super) fn take_plain_tab(ctx: &Context) -> bool {
    let pressed = ctx.input_mut(|i| {
        let before = i.events.len();
        i.events.retain(|event| {
            !matches!(event,
                Event::Key { key: Key::Tab, pressed: true, modifiers, .. } if !modifiers.any()
            )
        });

        before != i.events.len()
    });
    if pressed {
        ctx.memory_mut(|m| m.move_focus(FocusDirection::None));
    }

    pressed
}

struct Suggestion {
    title: String,
    url: String,
    bookmark: bool,
    rank: (Reverse<i64>, u8),
}

impl Suggestion {
    fn row(&self, ui: &mut Ui, first: bool, selected: bool) -> Response {
        let (rect, hit) = ui.allocate_exact_size(vec2(ui.available_width(), 42.), Sense::click());
        if selected {
            ui.painter()
                .rect_filled(rect, 5., palette(ui).blue.gamma_multiply(0.45));
        } else if first {
            ui.painter().rect_filled(rect, 5., palette(ui).selected);
        } else if hit.hovered() {
            ui.painter().rect_filled(rect, 5., palette(ui).hover);
        }

        let icon = if self.bookmark {
            Icon::Star(true)
        } else {
            Icon::Globe
        };
        icons::draw(
            ui.painter(),
            rect.left_center() + vec2(16., 0.),
            icon,
            palette(ui).blue,
            0.8,
        );
        let text = rect
            .with_min_x(rect.left() + 34.)
            .with_max_x(rect.right() - 8.);
        if self.title.is_empty() || self.title == self.url {
            caption(ui, text, &self.url, palette(ui).ink);
        } else {
            caption(
                ui,
                text.with_max_y(text.center().y + 2.),
                &self.title,
                palette(ui).ink,
            );
            caption_at_size(
                ui,
                text.with_min_y(text.center().y - 2.),
                &self.url,
                palette(ui).muted,
                12.,
            );
        }

        hit.on_hover_cursor(CursorIcon::PointingHand)
    }
}

#[derive(Default)]
pub(super) struct Suggestions {
    typed: String,
    rows: Vec<Suggestion>,
    selected: Option<usize>,
    reveal: bool,
}

impl Suggestions {
    pub(super) fn is_open(&self) -> bool {
        !self.rows.is_empty()
    }

    fn match_text<'a>(
        query: &str,
        url: &str,
        page_title: &'a str,
        bookmark_name: Option<&'a str>,
    ) -> Option<(&'a str, u8)> {
        let address = url.to_lowercase();
        let title = page_title.to_lowercase();
        let name = bookmark_name
            .filter(|&name| name != page_title)
            .unwrap_or_default()
            .to_lowercase();
        let host = address
            .split_once("://")
            .map_or(address.as_str(), |(_, tail)| tail);
        let match_rank = if address.starts_with(query)
            || host.starts_with(query)
            || host
                .strip_prefix("www.")
                .is_some_and(|rest| rest.starts_with(query))
            || name.starts_with(query)
            || title.starts_with(query)
        {
            0
        } else if address.contains(query) || name.contains(query) || title.contains(query) {
            1
        } else {
            return None;
        };

        let label = match bookmark_name {
            Some(label) if name.contains(query) || !title.contains(query) => label,
            _ => page_title,
        };

        Some((label, match_rank))
    }

    fn add(&mut self, url: &str, title: &str, bookmark: bool, match_rank: u8, last_access: i64) {
        let rank = (Reverse(last_access), match_rank);
        let index = self.rows.partition_point(|row| row.rank <= rank);
        if index == LIMIT || self.rows.iter().any(|row| row.url == url) {
            return;
        }

        self.rows.insert(
            index,
            Suggestion {
                title: title.to_owned(),
                url: url.to_owned(),
                bookmark,
                rank,
            },
        );
        self.rows.truncate(LIMIT);
    }

    pub(super) fn handle_keys(&mut self, ctx: &Context, address: &mut String) -> Option<String> {
        let first = self.rows.first()?;
        let id = Browser::address_id();
        if !ctx.memory(|m| m.has_focus(id)) {
            return None;
        }

        if take_plain_tab(ctx) {
            return Some(first.url.clone());
        }

        let count = self.rows.len();
        let current = self.selected.unwrap_or(count);
        let next = if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowDown)) {
            (current + 1) % (count + 1)
        } else if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowUp)) {
            (current + count) % (count + 1)
        } else {
            return None;
        };

        self.selected = (next < count).then_some(next);
        self.reveal = true;
        address.clone_from(self.rows.get(next).map_or(&self.typed, |row| &row.url));
        let mut state = TextEdit::load_state(ctx, id).unwrap_or_default();
        state
            .cursor
            .set_char_range(Some(CCursorRange::one(CCursor::new(
                address.chars().count(),
            ))));
        state.store(ctx, id);

        None
    }

    fn show(&mut self, field: Rect, edit: &Response) -> Option<String> {
        let mut clicked = None;
        let reveal = std::mem::take(&mut self.reveal);
        Popup::new(
            edit.id.with("suggestions"),
            edit.ctx.clone(),
            field,
            edit.layer_id,
        )
        .gap(3.)
        .width(field.width())
        .show(|ui| {
            let margin = eframe::egui::Frame::popup(ui.style())
                .total_margin()
                .sum()
                .x;
            ui.set_width((field.width() - margin).max(1.));
            ui.spacing_mut().item_spacing.y = 1.;
            let height = (ui.ctx().content_rect().bottom() - field.bottom() - 20.).max(44.);
            ScrollArea::vertical().max_height(height).show(ui, |ui| {
                for (i, row) in self.rows.iter().enumerate() {
                    let hit = row.row(ui, i == 0, self.selected == Some(i));
                    if reveal && i == self.selected.unwrap_or(0) {
                        hit.scroll_to_me(None);
                    }

                    if hit.is_pointer_button_down_on() {
                        edit.request_focus();
                    }
                    if hit.clicked() {
                        clicked = Some(row.url.clone());
                    }
                }
            });
        });

        clicked
    }
}

impl Browser {
    fn suggest(&mut self) {
        self.suggestions = Default::default();
        let query = self.address.trim().to_lowercase();
        if query.is_empty() {
            return;
        }

        let suggestions = &mut self.suggestions;
        suggestions.reveal = true;
        suggestions.typed.clone_from(&self.address);

        let mut matches = Vec::new();
        self.bookmarks.data.visit(|_, items| {
            for item in items {
                let Item::Link(link) = item else { continue };
                let Some((label, rank)) =
                    Suggestions::match_text(&query, &link.url, &link.page_title, Some(&link.name))
                else {
                    continue;
                };

                matches.push((link.normalized_url(), label, rank));
            }
        });

        let times = if self.private || matches.is_empty() {
            Default::default()
        } else {
            let urls = matches.iter().map(|(url, ..)| url.as_ref());
            self.history.bookmark_times(urls).unwrap_or_else(|err| {
                self.error = Some(format!("Could not read bookmark visits. {err}"));

                Default::default()
            })
        };

        for (url, label, rank) in &matches {
            let time = times.get(url.as_ref()).copied().unwrap_or_default();
            suggestions.add(url, label, true, *rank, time);
        }

        let prefs = &self.preferences.data.browsing;
        if prefs.autocomplete_history && !self.private {
            match self
                .history
                .search(&query, prefs.history_recency_days, 2 * LIMIT)
            {
                Ok(pages) => {
                    for (url, title, visited_ns) in pages {
                        if let Some((label, rank)) =
                            Suggestions::match_text(&query, &url, &title, None)
                        {
                            suggestions.add(&url, label, false, rank, visited_ns);
                        }
                    }
                }
                Err(err) => self.error = Some(format!("Could not search browsing history. {err}")),
            }
        }
    }

    pub(super) fn address_input(&mut self, field: Rect, edit: &Response) {
        let ctx = &edit.ctx;
        if edit.changed() {
            self.suggest();
        }

        if self.suggestions.is_open()
            && !self.blocked(ctx)
            && let Some(url) = self.suggestions.show(field, edit)
        {
            self.suggestions = Default::default();
            self.navigate(ctx, &url);
            return;
        }

        if !edit.has_focus() || self.blocked(ctx) {
            self.suggestions = Default::default();
        }

        if edit.lost_focus() {
            if ctx.input(|i| i.key_pressed(Key::Enter)) && !self.address.trim().is_empty() {
                self.navigate(ctx, &self.address.clone());
            } else {
                self.address.clone_from(&self.tabs[self.active].url);
            }
        }
    }
}

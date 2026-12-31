use std::cmp::Reverse;

use chrono::{DateTime, Local};
use eframe::egui::{CursorIcon, Rect, Role, Sense, Ui, WidgetInfo, vec2};

use super::{Icon, Item, Location, icons};
use crate::ui::{chrome::caption_at_size, theme::palette};

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
enum Column {
    Name,
    Url,
    Added,
    Modified,
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(super) struct Sort {
    column: Column,
    descending: bool,
}

impl Sort {
    pub(super) fn apply(self, rows: &mut [(Location, &Item)]) {
        fn sort<T: Ord>(
            rows: &mut [(Location, &Item)],
            descending: bool,
            key: impl Fn(&Item) -> Option<T>,
        ) {
            // Keep missing values last in both directions.
            if descending {
                rows.sort_by_cached_key(|(_, item)| Reverse(key(item)));
            } else {
                rows.sort_by_cached_key(|(_, item)| {
                    let value = key(item);

                    (value.is_none(), value)
                });
            }
        }

        match self.column {
            Column::Name => sort(rows, self.descending, |item| {
                (!matches!(item, Item::Separator)).then(|| item.name().to_lowercase())
            }),
            Column::Url => sort(rows, self.descending, |item| {
                item.url().map(str::to_lowercase)
            }),
            Column::Added => sort(rows, self.descending, |item| item.dates().added),
            Column::Modified => sort(rows, self.descending, |item| item.dates().modified),
        }
    }
}

fn cells(rect: Rect) -> [Rect; 4] {
    let date_width = if rect.width() >= 640. { 130. } else { 106. };
    let modified = rect.right() - date_width;
    let added = modified - date_width;
    let url = rect.left() + 28. + (added - rect.left() - 28.) * 0.45;

    [
        rect.with_max_x(url),
        rect.with_min_x(url).with_max_x(added),
        rect.with_min_x(added).with_max_x(modified),
        rect.with_min_x(modified),
    ]
}

pub(super) fn header(ui: &mut Ui, sort: &mut Option<Sort>) {
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), 25.));
    ui.painter().rect_filled(rect, 4, palette(ui).bar);
    let columns = [
        (Column::Name, "Name"),
        (Column::Url, "URL"),
        (Column::Added, "Date added"),
        (Column::Modified, "Date modified"),
    ];
    for ((column, label), cell) in columns.into_iter().zip(cells(rect)) {
        let hit = ui
            .interact(cell, ui.scope_id().with(column), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        hit.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
        let active = sort.filter(|s| s.column == column);
        let next = match active {
            None => Some(Sort {
                column,
                descending: false,
            }),
            Some(s) if !s.descending => Some(Sort {
                column,
                descending: true,
            }),
            _ => None,
        };
        if hit.hovered() || hit.has_focus() {
            ui.painter().rect_filled(cell, 4, palette(ui).line);
        }
        if column != Column::Name {
            ui.painter().vline(
                cell.left(),
                cell.shrink(5.).y_range(),
                (1., palette(ui).line),
            );
        }

        let mut text = cell.shrink2(vec2(6., 0.));
        if column == Column::Name {
            text = text.with_min_x(cell.left() + 28.);
        }
        if let Some(s) = active {
            let arrow = if s.descending { Icon::Down } else { Icon::Up };
            icons::draw(
                ui.painter(),
                cell.right_center() - vec2(12., 0.),
                arrow,
                palette(ui).blue,
                0.8,
            );
            text = text.with_max_x(cell.right() - 21.);
        }
        caption_at_size(ui, text, label, palette(ui).ink, 12.);

        let hint = match next {
            None => "Restore bookmark order",
            Some(s) if s.descending => "Sort descending",
            _ => "Sort ascending",
        };
        if hit.on_hover_text(hint).clicked() {
            *sort = next;
        }
    }
}

fn date(time: Option<i64>, format: &str) -> String {
    let Some(date) = time.and_then(|t| DateTime::from_timestamp(t, 0)) else {
        return "—".into();
    };

    date.with_timezone(&Local).format(format).to_string()
}

pub(super) fn draw(ui: &Ui, rect: Rect, item: &Item) {
    let [name, url, added, modified] = cells(rect);
    let name = name
        .with_min_x(name.left() + 28.)
        .with_max_x(name.right() - 6.);
    caption_at_size(ui, name, item.name(), palette(ui).ink, 12.);
    if let Item::Link(link) = item {
        caption_at_size(
            ui,
            url.shrink2(vec2(6., 0.)),
            &link.url,
            palette(ui).muted,
            12.,
        );
    }

    let dates = item.dates();
    let format = if added.width() >= 130. {
        "%Y-%m-%d %H:%M"
    } else {
        "%Y-%m-%d"
    };
    for (cell, time) in [(added, dates.added), (modified, dates.modified)] {
        caption_at_size(
            ui,
            cell.shrink2(vec2(6., 0.)),
            &date(time, format),
            palette(ui).muted,
            12.,
        );
    }
}

pub(super) fn tooltip(ui: &mut Ui, item: &Item) {
    let dates = item.dates();
    for (label, time) in [("Added", dates.added), ("Modified", dates.modified)] {
        if time.is_some() {
            ui.weak(format!("{label}  {}", date(time, "%Y-%m-%d %H:%M:%S")));
        }
    }
}

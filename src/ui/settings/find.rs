use std::ops::Range;

use eframe::egui::{
    Align, Color32, FontSelection, Id, Rect, Response, RichText, TextWrapMode, Ui, WidgetText,
    text::LayoutJob, vec2,
};

use super::Browser;
use crate::ui::theme::palette;

// Count during layout so matches outside the scroll viewport are included.
#[derive(Clone, Default)]
struct Matches {
    query: String,
    match_case: bool,
    current: u64,
    count: u64,
    reveal: bool,
}

impl Browser {
    pub(in crate::ui) fn settings_page(&mut self, ui: &mut Ui, forward: bool, page_keys: bool) {
        let index = self.active;
        let find = &mut self.tabs[index].find;
        if !find.open || find.query.is_empty() {
            self.settings_content(ui, forward, page_keys);
            return;
        }

        let scope = Id::unique(("settings find", self.settings.page, &self.settings.query));
        if self.settings.find_scope.replace(scope) != Some(scope) {
            find.result = None;
        }

        let matches = Matches {
            query: find.query.clone(),
            match_case: find.match_case,
            current: find.result.map_or(0, |(index, _)| index),
            count: 0,
            reveal: std::mem::take(&mut find.reveal_match) || find.result.is_none(),
        };
        ui.data_mut(|data| data.insert_temp(Id::NULL, matches));
        self.settings_content(ui, forward, page_keys);
        let matches = ui.data_mut(|data| data.remove_temp::<Matches>(Id::NULL).unwrap());
        if !self.tabs[index].is_local_settings() {
            return;
        }

        let find = &mut self.tabs[index].find;
        let current = matches.current.min(matches.count.saturating_sub(1));
        find.reveal_match = current != matches.current;
        let result = Some((current, matches.count));
        if find.result != result {
            find.result = result;
            ui.ctx().request_repaint();
        }
    }
}

impl Matches {
    fn ranges(&mut self, value: &str) -> Vec<(Range<usize>, bool)> {
        if self.query.is_empty() {
            return Vec::new();
        }

        // Keep byte offsets in the original text, even when casing changes UTF-8 length.
        let mut ranges = Vec::new();
        let mut end = 0;
        for (start, _) in value.char_indices() {
            if start < end {
                continue;
            }

            let mut chars = value[start..].chars();
            let matched = self.query.chars().all(|q| {
                chars.next().is_some_and(|c| {
                    c == q || !self.match_case && c.to_lowercase().eq(q.to_lowercase())
                })
            });
            if matched {
                end = value.len() - chars.as_str().len();
                ranges.push((start..end, self.count == self.current));
                self.count += 1;
            }
        }

        ranges
    }
}

pub(in crate::ui) trait SettingsText {
    fn searchable_text(&self, text: impl Into<WidgetText>) -> WidgetText;
    fn searchable_label(&mut self, text: impl Into<WidgetText>) -> Response;
    fn searchable_weak(&mut self, text: impl Into<RichText>) -> Response;
    fn searchable_button(&mut self, text: impl Into<WidgetText>) -> Response;
    fn searchable_caption(&self, rect: Rect, text: &str, size: f32);
}

impl SettingsText for Ui {
    fn searchable_text(&self, text: impl Into<WidgetText>) -> WidgetText {
        let text = text.into();
        let (ranges, reveal) = self.data_mut(|data| {
            let matches = data.get_temp_mut_or_default::<Matches>(Id::NULL);

            (matches.ranges(text.text()), matches.reveal)
        });
        if ranges.is_empty() {
            return text;
        }

        let original =
            text.into_layout_job(self.style(), FontSelection::Default, self.text_valign());
        let format = &original.sections[0].format;
        let mut job = LayoutJob::default();
        let mut last = 0;

        for (range, current) in ranges {
            if current && reveal {
                self.scroll_to_cursor(Some(Align::Center));
            }

            if last < range.start {
                job.append(&original.text[last..range.start], 0., format.clone());
            }

            let mut mark = format.clone();
            mark.color = Color32::from_rgb(35, 56, 85);
            mark.background = if current {
                Color32::from_rgb(255, 173, 74)
            } else {
                Color32::from_rgb(255, 235, 116)
            };
            last = range.end;
            job.append(&original.text[range], 0., mark);
        }

        if last < original.text.len() {
            job.append(&original.text[last..], 0., format.clone());
        }

        job.into()
    }

    fn searchable_label(&mut self, text: impl Into<WidgetText>) -> Response {
        self.label(self.searchable_text(text))
    }

    fn searchable_weak(&mut self, text: impl Into<RichText>) -> Response {
        self.searchable_label(text.into().weak())
    }

    fn searchable_button(&mut self, text: impl Into<WidgetText>) -> Response {
        self.button(self.searchable_text(text))
    }

    fn searchable_caption(&self, rect: Rect, text: &str, size: f32) {
        let text = self.searchable_text(RichText::new(text).size(size).color(palette(self).ink));
        let galley = text.into_galley(
            self,
            Some(TextWrapMode::Truncate),
            rect.width(),
            FontSelection::Default,
        );
        let pos = rect.left_center() - vec2(0., galley.size().y / 2.);

        self.painter_at(rect).galley(pos, galley, palette(self).ink);
    }
}

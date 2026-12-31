use eframe::egui::{
    self, Align2, CursorIcon, FontId, Rect, RichText, Sense, TextEdit, Ui, WidgetInfo, vec2,
};

use super::{Browser, Page, SettingsText, heading, section};
use crate::{navigation::SearchEngine, ui::theme::palette};

impl Browser {
    pub(super) fn search_page(&mut self, ui: &mut Ui, query: &str) -> bool {
        let search = &self.preferences.data.search;
        if !"custom search engines address bar".contains(query)
            && !search
                .engines()
                .any(|(name, _)| name.to_lowercase().contains(query))
        {
            return false;
        }

        heading(ui, Page::Search);
        let mut selected = search.engine.clone();
        let mut edit = self.settings.custom.is_some();
        section(ui, "Search engine", |ui| {
            ui.spacing_mut().item_spacing.y = 2.;
            if choice(ui, "None", selected.is_none()) {
                selected = None;
            }
            for (name, _) in search.engines() {
                if choice(ui, name, selected.as_deref() == Some(name)) {
                    selected = Some(name.to_owned());
                }
            }

            ui.add_space(8.);
            let label = if edit {
                "Done"
            } else {
                "Custom search engines…"
            };
            if ui.link(ui.searchable_text(label)).clicked() {
                edit = !edit;
                self.settings.custom = edit.then(SearchEngine::default);
                self.settings.custom_error = None;
            }
        });

        if search.engine != selected {
            let mut prefs = self.preferences.data.clone();
            prefs.search.engine = selected;
            self.save_preferences(prefs);
        }
        if edit {
            section(ui, "Custom search engines", |ui| self.custom_engines(ui));
        }

        true
    }

    fn custom_engines(&mut self, ui: &mut Ui) {
        let Some(draft) = &mut self.settings.custom else {
            return;
        };

        let mut remove = None;
        for (i, engine) in self.preferences.data.search.custom.iter().enumerate() {
            ui.horizontal(|ui| {
                let width = ui.available_width() - 80.;
                ui.add_sized(
                    [width, 24.],
                    egui::Label::new(ui.searchable_text(&engine.name)).truncate(),
                )
                .on_hover_text(&engine.url);
                if ui.searchable_button("Remove").clicked() {
                    remove = Some(i);
                }
            });
        }

        ui.searchable_label("Search engine name");
        ui.add(
            TextEdit::singleline(&mut draft.name)
                .margin(6.)
                .char_limit(80)
                .desired_width(f32::INFINITY),
        );
        ui.searchable_label("Search URL with %s for the search term");
        let url = ui.add(
            TextEdit::singleline(&mut draft.url)
                .hint_text("https://example.com/search?q=%s")
                .margin(6.)
                .char_limit(4096)
                .desired_width(f32::INFINITY),
        );
        if let Some(err) = &self.settings.custom_error {
            ui.searchable_label(RichText::new(err).color(ui.visuals().error_fg_color));
        }

        if ui.searchable_button("Add engine").clicked()
            || url.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
        {
            let mut prefs = self.preferences.data.clone();
            if let Err(err) = prefs.search.add(draft) {
                self.settings.custom_error = Some(err.to_string());
                return;
            }

            *draft = SearchEngine::default();
            self.settings.custom_error = None;
            self.save_preferences(prefs);
        } else if let Some(i) = remove {
            let mut prefs = self.preferences.data.clone();
            let removed = prefs.search.custom.remove(i);
            if prefs.search.engine.as_ref() == Some(&removed.name) {
                prefs.search.engine = None;
            }
            self.save_preferences(prefs);
        }
    }
}

fn choice(ui: &mut Ui, name: &str, selected: bool) -> bool {
    let (rect, hit) = ui.allocate_exact_size(vec2(ui.available_width(), 34.), Sense::click());
    hit.widget_info(|| WidgetInfo::selected(egui::Role::RadioButton, true, selected, name));
    let p = ui.painter();
    if selected || hit.hovered() || hit.has_focus() {
        let fill = if selected {
            palette(ui).selected
        } else {
            palette(ui).hover
        };
        p.rect_filled(rect, 5., fill);
    }

    let center = rect.left_center() + vec2(17., 0.);
    p.rect_filled(
        Rect::from_center_size(center, vec2(21., 21.)),
        5.,
        palette(ui).line,
    );
    if name != "None" {
        let initial = name.chars().next().unwrap_or_default().to_uppercase();
        p.text(
            center,
            Align2::CENTER_CENTER,
            initial,
            FontId::proportional(13.),
            palette(ui).ink,
        );
    }
    ui.searchable_caption(rect.shrink2(vec2(36., 0.)), name, 13.);
    if selected {
        let center = rect.right_center() - vec2(17., 0.);
        p.add(egui::Shape::line(
            vec![
                center + vec2(-5., 0.),
                center + vec2(-1., 4.),
                center + vec2(6., -4.),
            ],
            (2., palette(ui).blue),
        ));
    }

    hit.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

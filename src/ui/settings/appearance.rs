use eframe::egui::{
    self, ComboBox, CursorIcon, FontSelection, Rect, RichText, Sense, StrokeKind, ThemePreference,
    Ui, WidgetInfo, pos2, vec2,
};

use super::{Browser, Page, SettingsText, heading, section, setting, switch};
use crate::{
    profile::{SidebarPosition, TabLayout, TabWidth},
    ui::theme::palette,
};

impl Browser {
    pub(super) fn appearance_page(&mut self, ui: &mut Ui, query: &str) -> bool {
        let interface = "appearance interface theme system light dark".contains(query);
        let websites =
            "websites preferred color scheme theme system light dark design".contains(query);
        let width = "minimum tab width small medium large".contains(query);
        let hover = "expand vertical tabs on hover when collapsed".contains(query);
        let side = "sidebar position left right".contains(query);
        let layout = "layout tabs on top tabs on the side everything in the sidebar"
            .contains(query)
            || width
            || hover
            || side;
        if !interface && !websites && !layout {
            return false;
        }

        let mut appearance = self.preferences.data.appearance;
        heading(ui, Page::Appearance);
        section(ui, "", |ui| {
            if interface {
                setting(ui, "Appearance", "", 220., |ui| {
                    scheme(ui, &mut appearance.interface);
                });
            }

            if websites {
                if interface {
                    ui.separator();
                }

                setting(
                    ui,
                    "Websites",
                    "Ask websites to use their light or dark design.",
                    220.,
                    |ui| scheme(ui, &mut appearance.websites),
                );
            }

            if !layout {
                return;
            }

            if interface || websites {
                ui.separator();
            }
            ui.searchable_label(RichText::new("Layout").size(13.).color(palette(ui).ink));
            layouts(ui, &mut appearance.layout);

            if appearance.layout == TabLayout::Top {
                if width {
                    ui.separator();
                    dropdown(
                        ui,
                        "Minimum tab width",
                        &mut appearance.minimum_tab_width,
                        &[
                            (TabWidth::Small, "Small"),
                            (TabWidth::Medium, "Medium"),
                            (TabWidth::Large, "Large"),
                        ],
                    );
                }

                return;
            }

            if hover {
                ui.separator();
                switch(
                    ui,
                    "Expand vertical tabs on hover when collapsed",
                    "",
                    &mut appearance.expand_on_hover,
                );
            }

            if side && appearance.layout == TabLayout::Side {
                ui.separator();
                dropdown(
                    ui,
                    "Sidebar position",
                    &mut appearance.sidebar_position,
                    &[
                        (SidebarPosition::Left, "Left"),
                        (SidebarPosition::Right, "Right"),
                    ],
                );
            }
        });

        if appearance != self.preferences.data.appearance {
            let mut prefs = self.preferences.data.clone();
            prefs.appearance = appearance;
            self.save_preferences(prefs);
            ui.ctx()
                .set_theme(self.preferences.data.appearance.interface);
            ui.ctx().request_repaint();
        }

        true
    }
}

fn dropdown<T: Copy + PartialEq>(ui: &mut Ui, label: &str, value: &mut T, options: &[(T, &str)]) {
    setting(ui, label, "", 94., |ui| {
        let selected = options.iter().find(|(item, _)| item == value).unwrap().1;

        ComboBox::from_id_salt(label)
            .width(94.)
            .selected_text(ui.searchable_text(selected))
            .show_ui(ui, |ui| {
                for &(item, text) in options {
                    ui.selectable_value(value, item, text);
                }
            });
    });
}

fn choice(ui: &Ui, rect: Rect, label: &str, selected: bool) -> egui::Response {
    let hit = ui.interact(rect, ui.next_auto_id().with(label), Sense::click());
    hit.widget_info(|| WidgetInfo::selected(egui::Role::RadioButton, true, selected, label));

    hit.on_hover_cursor(CursorIcon::PointingHand)
}

fn centered_label(ui: &Ui, rect: Rect, label: &str) {
    let text = ui.searchable_text(RichText::new(label).color(palette(ui).ink).size(12.));
    let galley = text.into_galley(ui, None, rect.width(), FontSelection::Default);
    ui.painter()
        .galley(rect.center() - galley.size() * 0.5, galley, palette(ui).ink);
}

fn scheme(ui: &mut Ui, value: &mut ThemePreference) {
    let colors = palette(ui);
    let (row, _) =
        ui.allocate_exact_size(vec2(ui.available_width().min(220.), 28.), Sense::hover());
    ui.painter().rect_filled(row, 6., colors.sidebar);

    let choices = [
        (ThemePreference::System, "System"),
        (ThemePreference::Light, "Light"),
        (ThemePreference::Dark, "Dark"),
    ];
    let width = (row.width() - 4.) / 3.;
    for (i, (theme, label)) in choices.into_iter().enumerate() {
        let rect = Rect::from_min_size(row.min + vec2(2. + i as f32 * width, 2.), vec2(width, 24.));
        let selected = *value == theme;
        let hit = choice(ui, rect, label, selected);
        if hit.clicked() {
            *value = theme;
        }

        if selected {
            let fill = if ui.visuals().dark_mode {
                colors.selected
            } else {
                colors.surface
            };
            ui.painter().rect_filled(rect, 5., fill);
        } else if hit.hovered() {
            ui.painter().rect_filled(rect, 5., colors.hover);
        }
        if hit.has_focus() {
            ui.painter()
                .rect_stroke(rect, 5., (1., colors.blue), StrokeKind::Inside);
        }
        centered_label(ui, rect, label);
    }
}

fn layouts(ui: &mut Ui, value: &mut TabLayout) {
    let choices = [
        (TabLayout::Top, "Tabs on top"),
        (TabLayout::Side, "Tabs on the side"),
        (TabLayout::Sidebar, "Everything in the sidebar"),
    ];
    let colors = palette(ui);
    let compact = ui.available_width() < 475.;
    let height = if compact { 58. } else { 132. };
    let size = vec2(
        ui.available_width(),
        if compact { 3. * height + 16. } else { height },
    );
    let (row, _) = ui.allocate_exact_size(size, Sense::hover());
    for (i, (layout, label)) in choices.into_iter().enumerate() {
        let rect = if compact {
            Rect::from_min_size(
                row.min + vec2(0., i as f32 * (height + 8.)),
                vec2(row.width(), height),
            )
        } else {
            let width = (row.width() - 20.) / 3.;

            Rect::from_min_size(
                row.min + vec2(i as f32 * (width + 10.), 0.),
                vec2(width, height),
            )
        };
        let selected = *value == layout;
        let hit = choice(ui, rect, label, selected);
        if hit.clicked() {
            *value = layout;
        }

        if selected || hit.hovered() {
            ui.painter().rect_filled(
                rect,
                9.,
                if selected {
                    colors.selected
                } else {
                    colors.hover
                },
            );
        }
        let border = if selected || hit.has_focus() {
            (2., colors.blue)
        } else {
            (1., colors.line)
        };
        ui.painter()
            .rect_stroke(rect, 9., border, StrokeKind::Inside);

        let inner = rect.shrink(9.);
        if compact {
            preview(ui, inner.with_max_x(inner.left() + 72.), layout);
            centered_label(ui, inner.with_min_x(inner.left() + 82.), label);
        } else {
            preview(ui, inner.with_max_y(inner.bottom() - 26.), layout);
            centered_label(ui, rect.with_min_y(inner.bottom() - 26.), label);
        }
    }
}

fn preview(ui: &Ui, rect: Rect, layout: TabLayout) {
    let p = ui.painter();
    let colors = palette(ui);
    let block = |x, y, w, h, color| {
        let at = |x: f32, y: f32| {
            pos2(
                rect.left() + x * rect.width(),
                rect.top() + y * rect.height(),
            )
        };

        p.rect_filled(Rect::from_min_max(at(x, y), at(x + w, y + h)), 2., color);
    };

    p.rect_filled(rect, 6., colors.surface);
    let top = layout == TabLayout::Top;
    let sidebar = layout == TabLayout::Sidebar;
    if top {
        block(0.01, 0.02, 0.98, 0.16, colors.line);
        block(0.06, 0.07, 0.18, 0.12, colors.bar);
        for x in [0.27, 0.45] {
            block(x, 0.09, 0.15, 0.06, colors.muted);
        }
    } else {
        block(0.01, 0.02, 0.27, 0.96, colors.bar);
        for y in [0.24, 0.35, 0.46] {
            block(0.045, y, 0.20, 0.055, colors.muted);
        }
    }
    if !sidebar {
        let y = if top { 0.18 } else { 0.02 };
        block(0.01, y, 0.98, 0.15, colors.bar);
        block(
            if top { 0.06 } else { 0.32 },
            y + 0.04,
            if top { 0.88 } else { 0.62 },
            0.07,
            colors.line,
        );
    } else {
        block(0.045, 0.11, 0.20, 0.09, colors.line);
    }

    let x = if top { 0.14 } else { 0.38 };
    let y = match layout {
        TabLayout::Top => 0.44,
        TabLayout::Side => 0.28,
        TabLayout::Sidebar => 0.13,
    };
    let width = 0.9 - x;
    block(x, y, width * 0.5, 0.06, colors.muted);
    for (i, len) in [1., 0.91, 0.62].into_iter().enumerate() {
        block(
            x,
            y + 0.13 + 0.08 * i as f32,
            width * len,
            0.035,
            colors.line,
        );
    }
    p.rect_stroke(rect, 6., (1., colors.line), StrokeKind::Inside);
}

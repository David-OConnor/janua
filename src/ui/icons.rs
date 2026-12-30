use std::f32::consts::{PI, TAU};

use eframe::egui::{
    Color32, CursorIcon, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, Vec2, vec2,
};

#[derive(Clone, Copy)]
pub(super) enum Icon {
    Back,
    Forward,
    Reload,
    Close,
    Plus,
    Star(bool),
    Globe,
    Search,
}

pub(super) fn draw(p: &Painter, center: Pos2, icon: Icon, color: Color32, scale: f32) {
    let at = |x, y| center + vec2(x, y) * scale;
    let stroke = Stroke::new(1.65 * scale, color);
    let line = |points| {
        p.line_segment(points, stroke);
    };

    match icon {
        Icon::Back | Icon::Forward => {
            let d = if matches!(icon, Icon::Back) { 1. } else { -1. };
            line([at(-7. * d, 0.), at(7. * d, 0.)]);
            p.add(Shape::line(
                vec![at(-d, -6.), at(-7. * d, 0.), at(-d, 6.)],
                stroke,
            ));
        }
        Icon::Plus => {
            line([at(-6., 0.), at(6., 0.)]);
            line([at(0., -6.), at(0., 6.)]);
        }
        Icon::Close => {
            line([at(-5., -5.), at(5., 5.)]);
            line([at(5., -5.), at(-5., 5.)]);
        }
        Icon::Reload => {
            let points = (0..=30)
                .map(|i| {
                    let angle = 0.35 + i as f32 * (TAU - 0.9) / 30.;
                    at(7. * angle.cos(), 7. * angle.sin())
                })
                .collect();

            p.add(Shape::line(points, stroke));
            p.add(Shape::line(
                vec![at(6., -8.), at(6., -3.), at(1., -3.)],
                stroke,
            ));
        }
        Icon::Star(saved) => {
            let points: Vec<_> = (0..10)
                .map(|i| {
                    let angle = i as f32 * PI / 5. - PI / 2.;
                    center
                        + Vec2::angled(angle) * if i % 2 == 0 { 9. * scale } else { 4.65 * scale }
                })
                .collect();

            if saved {
                for i in 0..5 {
                    p.add(Shape::convex_polygon(
                        vec![
                            center,
                            points[(i * 2 + 9) % 10],
                            points[i * 2],
                            points[i * 2 + 1],
                        ],
                        color,
                        Stroke::NONE,
                    ));
                }
            }
            p.add(Shape::closed_line(points, stroke));
        }
        Icon::Globe => {
            p.circle_stroke(center, 8. * scale, stroke);
            line([at(-8., 0.), at(8., 0.)]);
            p.add(Shape::closed_line(
                (0..24)
                    .map(|i| {
                        let angle = i as f32 * TAU / 24.;
                        at(3.5 * angle.cos(), 8. * angle.sin())
                    })
                    .collect(),
                stroke,
            ));
        }
        Icon::Search => {
            p.circle_stroke(at(-1.5, -1.5), 5.8 * scale, stroke);
            line([at(3., 3.), at(7., 7.)]);
        }
    }
}

pub(super) fn button(ui: &Ui, rect: Rect, icon: Icon, label: &str, enabled: bool) -> Response {
    let response = ui.interact(
        rect,
        ui.scope_id().with(label),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    if enabled && response.hovered() {
        ui.painter()
            .rect_filled(rect, 6, Color32::from_rgb(215, 225, 238));
    }
    let color = match icon {
        Icon::Star(true) => Color32::from_rgb(223, 143, 15),
        _ if !enabled => Color32::from_rgb(161, 174, 192),
        _ => Color32::from_rgb(37, 61, 92),
    };
    draw(ui.painter(), rect.center(), icon, color, 1.);

    response
        .on_hover_cursor(if enabled {
            CursorIcon::PointingHand
        } else {
            CursorIcon::Default
        })
        .on_hover_text(label)
}

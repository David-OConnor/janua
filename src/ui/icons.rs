use std::f32::consts::{PI, TAU};

use eframe::egui::{
    Color32, CursorIcon, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, Vec2,
    vec2,
};

use crate::ui::theme::palette;

#[derive(Clone, Copy)]
pub(super) enum Icon {
    Back,
    Forward,
    Reload,
    Close,
    Minimize,
    Maximize,
    Restore,
    Plus,
    Left,
    Right,
    Up,
    Down,
    Overflow,
    Star(bool),
    Globe,
    Folder,
    Downloads,
    Memory,
    Muted,
    Private,
    Shield,
    Extensions,
    Key,
    Eye(bool),
    Appearance,
    Sidebar(bool),
    Search,
}

pub(super) fn draw(p: &Painter, center: Pos2, icon: Icon, color: Color32, scale: f32) {
    let at = |x, y| center + vec2(x, y) * scale;
    let stroke = Stroke::new(1.65 * scale, color);
    let line = |points| {
        p.line_segment(points, stroke);
    };

    match icon {
        Icon::Appearance => {
            p.circle_stroke(center, 8. * scale, stroke);
            let half = (0..=16)
                .map(|i| center + Vec2::angled((i as f32 / 16. - 0.5) * PI) * (8. * scale))
                .collect();
            p.add(Shape::convex_polygon(half, color, Stroke::NONE));
        }
        Icon::Sidebar(right) => {
            let rect = Rect::from_two_pos(at(-8., -7.), at(8., 7.));
            p.rect_stroke(rect, 2., stroke, StrokeKind::Middle);
            let x = if right { 2.5 } else { -2.5 };
            line([at(x, -7.), at(x, 7.)]);
        }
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
        Icon::Left | Icon::Right => {
            let d = if matches!(icon, Icon::Left) { 1. } else { -1. };
            p.add(Shape::line(
                vec![at(2.5 * d, -5.), at(-2.5 * d, 0.), at(2.5 * d, 5.)],
                stroke,
            ));
        }
        Icon::Up | Icon::Down => {
            let d = if matches!(icon, Icon::Up) { 1. } else { -1. };
            p.add(Shape::line(
                vec![at(-5., 2.5 * d), at(0., -2.5 * d), at(5., 2.5 * d)],
                stroke,
            ));
        }
        Icon::Overflow => {
            for x in [-5.5, 0.5] {
                p.add(Shape::line(
                    vec![at(x, -5.), at(x + 5., 0.), at(x, 5.)],
                    stroke,
                ));
            }
        }
        Icon::Close => {
            line([at(-5., -5.), at(5., 5.)]);
            line([at(5., -5.), at(-5., 5.)]);
        }
        Icon::Muted => {
            p.add(Shape::line(
                vec![
                    at(-8., -3.),
                    at(-5., -3.),
                    at(-1., -7.),
                    at(-1., 7.),
                    at(-5., 3.),
                    at(-8., 3.),
                    at(-8., -3.),
                ],
                stroke,
            ));
            line([at(3., -2.5), at(8., 2.5)]);
            line([at(3., 2.5), at(8., -2.5)]);
        }
        Icon::Minimize => line([at(-6., 0.), at(6., 0.)]),
        Icon::Maximize => {
            let rect = Rect::from_two_pos(at(-6., -6.), at(6., 6.));
            p.rect_stroke(rect, 1., stroke, StrokeKind::Middle);
        }
        Icon::Restore => {
            let rect = Rect::from_two_pos(at(-6., -3.), at(3., 6.));
            p.rect_stroke(rect, 1., stroke, StrokeKind::Middle);
            p.add(Shape::line(
                vec![
                    at(-3., -3.),
                    at(-3., -6.),
                    at(6., -6.),
                    at(6., 3.),
                    at(3., 3.),
                ],
                stroke,
            ));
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
        Icon::Downloads => {
            line([at(0., -8.), at(0., 3.)]);
            p.add(Shape::line(
                vec![at(-5., -1.), at(0., 4.), at(5., -1.)],
                stroke,
            ));
            line([at(-7., 8.), at(7., 8.)]);
        }
        Icon::Folder => {
            p.add(Shape::closed_line(
                vec![
                    at(-9., -6.),
                    at(-2., -6.),
                    at(0., -4.),
                    at(9., -4.),
                    at(9., 7.),
                    at(-9., 7.),
                ],
                stroke,
            ));
            line([at(-9., -1.), at(9., -1.)]);
        }
        Icon::Memory => {
            for size in [13., 6.] {
                let rect = Rect::from_center_size(center, Vec2::splat(size * scale));
                p.rect_stroke(rect, 1., stroke, StrokeKind::Middle);
            }
            for pin in [-3., 3.] {
                for side in [-1., 1.] {
                    line([at(pin, 6.5 * side), at(pin, 9. * side)]);
                    line([at(6.5 * side, pin), at(9. * side, pin)]);
                }
            }
        }
        Icon::Private => {
            p.add(Shape::convex_polygon(
                vec![at(-6., -2.5), at(-4., -8.), at(4., -8.), at(6., -2.5)],
                color,
                Stroke::NONE,
            ));
            line([at(-9., -0.5), at(9., -0.5)]);
            for x in [-4.5, 4.5] {
                p.circle_stroke(at(x, 5.), 3. * scale, stroke);
            }
            line([at(-1.5, 4.5), at(1.5, 4.5)]);
        }
        Icon::Shield => {
            p.add(Shape::closed_line(
                vec![
                    at(0., -8.),
                    at(7., -5.5),
                    at(7., -1.),
                    at(6., 3.),
                    at(4., 5.5),
                    at(0., 8.),
                    at(-4., 5.5),
                    at(-6., 3.),
                    at(-7., -1.),
                    at(-7., -5.5),
                ],
                stroke,
            ));
        }
        Icon::Key => {
            p.circle_stroke(at(-4., -3.), 4.5 * scale, stroke);
            line([at(-0.8, 0.2), at(7., 8.)]);
            line([at(4., 5.), at(6.5, 2.5)]);
            line([at(7., 8.), at(9., 6.)]);
        }
        Icon::Eye(hidden) => {
            p.add(Shape::closed_line(
                vec![
                    at(-9., 0.),
                    at(-6., -3.5),
                    at(-3., -5.),
                    at(0., -5.5),
                    at(3., -5.),
                    at(6., -3.5),
                    at(9., 0.),
                    at(6., 3.5),
                    at(3., 5.),
                    at(0., 5.5),
                    at(-3., 5.),
                    at(-6., 3.5),
                ],
                stroke,
            ));
            p.circle_stroke(center, 2.4 * scale, stroke);
            if hidden {
                line([at(-7., -7.), at(7., 7.)]);
            }
        }
        Icon::Extensions => {
            let mut points = vec![at(-7., -6.), at(-3., -6.)];
            for i in 0..=12 {
                let a = PI * i as f32 / 12.;
                points.push(at(-0.5 - 2.5 * a.cos(), -6. - 2.5 * a.sin()));
            }
            points.extend([at(6., -6.), at(6., -2.)]);
            for i in 0..=12 {
                let a = PI * i as f32 / 12.;
                points.push(at(6. + 2.5 * a.sin(), 0.5 - 2.5 * a.cos()));
            }
            points.extend([at(6., 7.), at(-7., 7.), at(-7., 3.)]);
            for i in 0..=12 {
                let a = PI * i as f32 / 12.;
                points.push(at(-7. + 2.5 * a.sin(), 0.5 + 2.5 * a.cos()));
            }
            p.add(Shape::closed_line(points, stroke));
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
        ui.painter().rect_filled(rect, 6, palette(ui).hover);
    }
    let color = match icon {
        Icon::Star(true) => Color32::from_rgb(223, 143, 15),
        _ if !enabled => palette(ui).muted.gamma_multiply(0.65),
        _ => palette(ui).ink,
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

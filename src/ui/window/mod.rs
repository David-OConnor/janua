mod fullscreen;
#[cfg(windows)]
mod windows;

use std::{env, process::Command};

use anyhow::Result;
use eframe::egui::{
    Color32, CursorIcon, PointerButton, Rect, ResizeDirection, Sense, Ui, ViewportCommand, vec2,
};
pub(super) use fullscreen::Fullscreen;

use super::{
    Browser,
    icons::{self, Icon},
    menu,
};
use crate::navigation::saved_url;

const BUTTON_WIDTH: f32 = 42.;
pub(super) const HEIGHT: f32 = 38.;
pub(super) const TAB_GAP: std::ops::Range<f32> = menu::MENU_RIGHT..menu::MENU_RIGHT + 28.;

// Keep a drag target even when the tabs overflow.
pub(super) const RESERVED_WIDTH: f32 = 3. * BUTTON_WIDTH + 34.;

impl Browser {
    pub(super) fn open_private_window(&mut self, url: Option<&str>) {
        if let Err(err) = open_private(url) {
            self.error = Some(format!("Could not open private window. {err:#}"));
        }
    }
}

fn open_private(url: Option<&str>) -> Result<()> {
    let mut cmd = Command::new(env::current_exe()?);
    cmd.arg("--private");
    if let Some(url) = url {
        cmd.arg(saved_url(url)?);
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    }

    let mut child = cmd.spawn()?;
    std::thread::spawn(move || child.wait());

    Ok(())
}

pub(super) fn title_bar(ui: &Ui, _frame: &eframe::Frame, area: Rect) -> bool {
    let maximized = ui.input(|i| i.viewport().maximized.unwrap_or(false));
    let (icon, label) = if maximized {
        (Icon::Restore, "Restore")
    } else {
        (Icon::Maximize, "Maximize")
    };
    let left = area.right() - 3. * BUTTON_WIDTH;

    let buttons = [
        (Icon::Minimize, "Minimize", ViewportCommand::Minimized(true)),
        (icon, label, ViewportCommand::Maximized(!maximized)),
        (Icon::Close, "Close window", ViewportCommand::Close),
    ];
    for (index, (icon, label, command)) in buttons.into_iter().enumerate() {
        let x = left + index as f32 * BUTTON_WIDTH;
        let rect = area.with_min_x(x).with_max_x(x + BUTTON_WIDTH);
        let hit = ui.interact(rect, ui.scope_id().with(label), Sense::click());
        if hit.hovered() {
            let fill = if matches!(icon, Icon::Close) {
                Color32::from_rgb(196, 43, 28)
            } else {
                Color32::from_white_alpha(32)
            };
            ui.painter().rect_filled(rect, 0, fill);
        }
        icons::draw(ui.painter(), rect.center(), icon, Color32::WHITE, 0.88);

        if hit.on_hover_text(label).clicked() {
            ui.ctx().send_viewport_cmd(command);
        }
    }

    #[cfg(windows)]
    if windows::install(_frame, area.left()) {
        return false;
    }

    for (index, range) in [TAB_GAP, area.left()..left].into_iter().enumerate() {
        let rect = area.with_min_x(range.start).with_max_x(range.end);
        let id = ui.scope_id().with(("window_drag", index));
        let drag = ui.interact(rect, id, Sense::CLICK | Sense::DRAG);
        if drag.double_clicked() {
            ui.ctx()
                .send_viewport_cmd(ViewportCommand::Maximized(!maximized));
        } else if drag.drag_started_by(PointerButton::Primary) {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
    }

    resize(ui)
}

fn handles(rect: Rect) -> [(Rect, ResizeDirection, CursorIcon); 8] {
    use CursorIcon::{ResizeHorizontal, ResizeNeSw, ResizeNwSe, ResizeVertical};
    use ResizeDirection::*;

    let inner = rect.shrink(4.);
    let corner = |pos| Rect::from_center_size(pos, vec2(16., 16.)).intersect(rect);

    [
        (rect.with_max_y(inner.top()), North, ResizeVertical),
        (rect.with_min_y(inner.bottom()), South, ResizeVertical),
        (rect.with_max_x(inner.left()), West, ResizeHorizontal),
        (rect.with_min_x(inner.right()), East, ResizeHorizontal),
        (corner(rect.left_top()), NorthWest, ResizeNwSe),
        (corner(rect.right_top()), NorthEast, ResizeNeSw),
        (corner(rect.left_bottom()), SouthWest, ResizeNeSw),
        (corner(rect.right_bottom()), SouthEast, ResizeNwSe),
    ]
}

fn resize(ui: &Ui) -> bool {
    if ui.input(|i| i.viewport().maximized == Some(true) || i.viewport().fullscreen == Some(true)) {
        return false;
    }

    let handles = handles(ui.ctx().content_rect());
    let mut resizing = false;
    for (index, (area, direction, cursor)) in handles.into_iter().enumerate() {
        let id = ui.scope_id().with(("resize", index));
        let hit = ui.interact(area, id, Sense::DRAG).on_hover_cursor(cursor);
        if hit.drag_started_by(PointerButton::Primary) {
            ui.ctx()
                .send_viewport_cmd(ViewportCommand::BeginResize(direction));
        }
        resizing |= hit.dragged() || hit.drag_stopped();
    }

    resizing
}

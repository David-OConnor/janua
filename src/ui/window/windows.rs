use eframe::egui::{Pos2, Rect, ResizeDirection, pos2, vec2};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::ScreenToClient,
    UI::{
        HiDpi::GetDpiForWindow,
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            GetClientRect, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION, HTLEFT, HTRIGHT,
            HTTOP, HTTOPLEFT, HTTOPRIGHT, IsZoomed, WM_NCDESTROY, WM_NCHITTEST,
        },
    },
};

use super::{BUTTON_WIDTH, HEIGHT, TAB_GAP};

pub(super) fn uninstall(frame: &eframe::Frame) {
    if let Ok(RawWindowHandle::Win32(handle)) = frame.window_handle().map(|w| w.as_raw()) {
        unsafe { RemoveWindowSubclass(handle.hwnd.get() as HWND, Some(hit_test), 1) };
    }
}

pub(super) fn install(frame: &eframe::Frame, tabs_end: f32) -> bool {
    let Ok(RawWindowHandle::Win32(handle)) = frame.window_handle().map(|w| w.as_raw()) else {
        return false;
    };

    // Reusing the subclass ID updates the drag boundary without retaining a Rust pointer.
    unsafe {
        SetWindowSubclass(
            handle.hwnd.get() as HWND,
            Some(hit_test),
            1,
            tabs_end.ceil() as usize,
        ) != 0
    }
}

unsafe extern "system" fn hit_test(
    hwnd: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    tabs_end: usize,
) -> LRESULT {
    if message == WM_NCDESTROY {
        unsafe { RemoveWindowSubclass(hwnd, Some(hit_test), id) };
    } else if message == WM_NCHITTEST
        && let Some(hit) = window_part(hwnd, l, tabs_end as f32)
    {
        return hit as LRESULT;
    }

    unsafe { DefSubclassProc(hwnd, message, w, l) }
}

fn window_part(hwnd: HWND, coords: LPARAM, tabs_end: f32) -> Option<u32> {
    use ResizeDirection::*;

    let mut point = POINT {
        x: coords as i16 as i32,
        y: (coords >> 16) as i16 as i32,
    };
    let mut bounds = RECT::default();
    if unsafe { ScreenToClient(hwnd, &mut point) == 0 || GetClientRect(hwnd, &mut bounds) == 0 } {
        return None;
    }

    let scale = unsafe { GetDpiForWindow(hwnd) } as f32 / 96.;
    let pos = pos2(point.x as f32, point.y as f32) / scale;
    let size = vec2(bounds.right as f32, bounds.bottom as f32) / scale;
    let rect = Rect::from_min_size(Pos2::ZERO, size);
    if unsafe { IsZoomed(hwnd) == 0 } {
        for (area, direction, _) in super::handles(rect).into_iter().rev() {
            if area.contains(pos) {
                return Some(match direction {
                    North => HTTOP,
                    South => HTBOTTOM,
                    West => HTLEFT,
                    East => HTRIGHT,
                    NorthWest => HTTOPLEFT,
                    NorthEast => HTTOPRIGHT,
                    SouthWest => HTBOTTOMLEFT,
                    SouthEast => HTBOTTOMRIGHT,
                });
            }
        }
    }

    let after_tabs = tabs_end..size.x - 3. * BUTTON_WIDTH;

    (pos.y < HEIGHT && (TAB_GAP.contains(&pos.x) || after_tabs.contains(&pos.x)))
        .then_some(HTCAPTION)
}

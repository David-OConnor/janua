//! This module handles dragging files from your OS into the browser window. E.g. for
//! uploading files to cloud services, email attachments, etc.

use std::path::PathBuf;

use anyhow::{Result, ensure};
use eframe::egui::{HoveredFile, InputState, Pos2, Rect, pos2};

use super::{
    Engine, Input, Outgoing,
    input::modifiers,
    messages::server,
    uploads::{MAX_FILES, check_count, put_files},
    wire::{MAX_INLINE, SERVER, Wire, header, put_utf16},
};

// winit reports paths but no positions. The OS may capture all pointer motion during a drag.
#[cfg(windows)]
fn cursor() -> Option<Pos2> {
    use windows_sys::Win32::{Foundation::POINT, UI::WindowsAndMessaging::GetCursorPos};

    let mut point = POINT::default();

    (unsafe { GetCursorPos(&mut point) } != 0).then(|| pos2(point.x as f32, point.y as f32))
}

#[cfg(target_os = "macos")]
fn cursor() -> Option<Pos2> {
    use core_graphics::{
        event::CGEvent,
        event_source::{CGEventSource, CGEventSourceStateID},
    };

    let source = CGEventSource::new(CGEventSourceStateID::CombinedSessionState).ok()?;
    let point = CGEvent::new(source).ok()?.location();

    Some(pos2(point.x as f32, point.y as f32))
}

#[cfg(target_os = "linux")]
fn cursor() -> Option<Pos2> {
    use x11rb::{
        connection::Connection, protocol::xproto::ConnectionExt, rust_connection::RustConnection,
    };

    thread_local! {
        static DISPLAY: Option<(RustConnection, usize)> = x11rb::connect(None).ok();
    }

    DISPLAY.with(|display| {
        let (connection, screen) = display.as_ref()?;
        let root = connection.setup().roots[*screen].root;
        let point = connection.query_pointer(root).ok()?.reply().ok()?;

        point
            .same_screen
            .then(|| pos2(point.root_x as f32, point.root_y as f32))
    })
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Target {
    page: Pos2,
    screen: Pos2,
    modifiers: u32,
}

enum Drag<'a> {
    Preview(&'a [HoveredFile]),
    Start(&'a [PathBuf]),
    Move,
    End,
    Drop,
}

impl Target {
    fn at_pointer(input: &InputState, rect: Rect) -> Option<Self> {
        let scale = input.pixels_per_point();
        let window = input.viewport().inner_rect?;
        let screen = cursor()?;
        #[cfg(target_os = "macos")]
        let screen = screen * input.viewport().native_pixels_per_point?;

        // Ladybird ignores the entire drag if it starts outside the viewport.
        let page = (screen - (window.min + rect.min.to_vec2()) * scale).round();
        let size = (rect.size() * scale).round();
        if !(0.0..size.x).contains(&page.x) || !(0.0..size.y).contains(&page.y) {
            return None;
        }

        Some(Self {
            page: page.to_pos2(),
            screen,
            modifiers: modifiers(input.modifiers),
        })
    }
}

impl Input {
    fn drag_event(&mut self, view: u64, target: Target, kind: Drag<'_>) -> Vec<u8> {
        self.serial += 1;
        let mut data = header(SERVER, server::ENQUEUE_DRAG_EVENT, 0);
        data.put(view);
        data.put(self.serial);

        data.put(match kind {
            Drag::Preview(_) | Drag::Start(_) => 0u8,
            Drag::Move => 1,
            Drag::End => 2,
            Drag::Drop => 3,
        });
        for point in [target.page, target.screen] {
            data.put(point.x.round() as i32);
            data.put(point.y.round() as i32);
        }

        data.put(0u8); // No button transition
        data.put(u8::from(!matches!(kind, Drag::End | Drag::Drop)));
        data.put(target.modifiers);

        match kind {
            // Ladybird reads files at DragStart. Preview only their types until release.
            Drag::Preview(files) => {
                data.put(files.len() as u32);
                for file in files {
                    let mut name = PathBuf::from("file");
                    if let Some(ext) = file.path.as_ref().and_then(|path| path.extension()) {
                        name.set_extension(ext);
                    }

                    put_utf16(&mut data, &name.to_string_lossy());
                    data.put(1u8); // Empty ByteBuffer
                    data.put(0u32);
                    data.put(false);
                }
            }
            Drag::Start(files) => put_files(&mut data, files),
            _ => data.put(0u32),
        }
        data.put(0u64);

        data
    }

    pub fn cancel_file_drag(&mut self, engine: &Engine, view: u64) {
        if let Some((target, _)) = self.file_hover.take() {
            engine.send(self.drag_event(view, target, Drag::End));
        }
    }

    pub fn file_drag(
        &mut self,
        engine: &Engine,
        view: u64,
        rect: Rect,
        input: &InputState,
        interactive: bool,
    ) -> Result<()> {
        let hovered = &input.raw.hovered_files;
        let dropped = &input.raw.dropped_files;
        let preview = (1..=MAX_FILES).contains(&hovered.len());
        let target = if interactive && (preview || !dropped.is_empty()) {
            Target::at_pointer(input, rect)
        } else {
            None
        };

        let Some(target) = target else {
            self.cancel_file_drag(engine, view);

            return Ok(());
        };

        if !dropped.is_empty() {
            self.cancel_file_drag(engine, view);
            check_count(dropped.len())?;

            let files: Vec<_> = dropped.iter().map(|file| file.path().to_owned()).collect();
            let start = self.drag_event(view, target, Drag::Start(&files));
            ensure!(start.len() <= MAX_INLINE, "Drop fewer files at once.");

            // Hit-test again after dragenter. Sites can reveal a new drop target there.
            let events = [
                start,
                self.drag_event(view, target, Drag::Move),
                self.drag_event(view, target, Drag::Move),
                self.drag_event(view, target, Drag::Drop),
            ];
            let _ = engine.tx.send(Outgoing::DropFiles { events, files });

            return Ok(());
        }

        if let Some((last, time)) = self.file_hover {
            if last == target && input.time - time < 0.15 {
                return Ok(());
            }
        } else {
            let start = self.drag_event(view, target, Drag::Preview(hovered));
            if start.len() > MAX_INLINE {
                return Ok(());
            }

            engine.send(start);
        }

        engine.send(self.drag_event(view, target, Drag::Move));
        self.file_hover = Some((target, input.time));

        Ok(())
    }
}

use eframe::egui::{
    Event, ImeEvent, InputState, Key, Modifiers, MouseWheelUnit, PointerButton, Pos2, Rect, Vec2,
};

use super::{
    Action, Engine, PasteMode, drag,
    messages::server,
    wire::{self, Reader, Wire},
};

#[derive(Default)]
pub struct Input {
    pub(super) serial: u64,
    pub(super) file_hover: Option<(drag::Target, f64)>,
    buttons: u8,
    position: Option<Pos2>,
    last_click: Option<(f64, Pos2, u8)>,
    clicks: u32,
}

pub(super) fn modifiers(m: Modifiers) -> u32 {
    u32::from(m.alt)
        | (u32::from(m.ctrl) << 1)
        | (u32::from(m.shift) << 2)
        | (u32::from(m.mac_cmd) << 3)
}

// LibWebCommon/UIEvents/KeyCode.ipc
fn code(key: Key) -> u8 {
    match key {
        Key::Backspace => 8,
        Key::Tab => 9,
        Key::Enter => 13,
        Key::Escape => 27,
        Key::Space => 32,
        Key::PageUp => 33,
        Key::PageDown => 34,
        Key::End => 35,
        Key::Home => 36,
        Key::ArrowLeft => 37,
        Key::ArrowUp => 38,
        Key::ArrowRight => 39,
        Key::ArrowDown => 40,
        Key::Delete => 46,
        Key::Exclamationmark => 0x61,
        Key::Plus => 0x6a,
        Key::Minus => 0x6b,
        Key::Slash => 0x6c,
        Key::Comma => 0x6d,
        Key::Period => 0x6e,
        Key::Colon => 0x6f,
        Key::Quote => 0x7d,
        Key::Insert => 0x7e,
        Key::Semicolon => 0x7f,
        Key::Equals => 0x81,
        Key::Questionmark => 0x83,
        Key::OpenBracket => 0x84,
        Key::CloseBracket => 0x85,
        Key::Backslash => 0x86,
        Key::OpenCurlyBracket => 0x88,
        Key::CloseCurlyBracket => 0x89,
        Key::Pipe => 0x8a,
        Key::Backtick => 0x8c,
        _ if key.name().len() == 1 => key.name().as_bytes()[0],
        _ if (Key::F1..=Key::F12).contains(&key) => 0x70 + key as u8 - Key::F1 as u8,
        _ => 0,
    }
}

pub(super) fn is_find_key_down(mut r: Reader<'_>) -> anyhow::Result<bool> {
    r.take(24)?; // Request, view and input IDs
    let key_down = r.u8()? == 0;
    let key = r.u8()?;
    let mods = r.u32()?;
    let command = if cfg!(target_os = "macos") {
        Modifiers::MAC_CMD
    } else {
        Modifiers::CTRL
    };

    Ok(key_down && key == code(Key::F) && mods == modifiers(command))
}

#[derive(Default)]
struct Mouse {
    kind: u8,
    button: u8,
    position: Pos2,
    delta: Vec2,
    precise: bool,
    modifiers: Modifiers,
}

struct KeyEvent {
    key: Key,
    physical_key: Key,
    pressed: bool,
    modifiers: Modifiers,
    text: Option<char>,
    repeat: bool,
}

impl Input {
    fn send_key(&mut self, engine: &Engine, view: u64, event: KeyEvent) {
        self.serial += 1;
        engine.view(server::ENQUEUE_KEY_EVENT, view, |b| {
            b.put(self.serial);
            b.put(!event.pressed);
            b.put(code(event.key));
            b.put(modifiers(event.modifiers));
            b.put(event.text.map_or(0, u32::from));
            b.put(event.repeat);
            b.put(event.pressed && event.text.is_some());
            b.extend([0; 2]); // No async scroll or pending scroll count
            b.put(0u64);
            b.put(0u32); // No native editing commands
            b.put(false);
            b.put(code(event.physical_key));
            b.put(code(event.key));
        });
    }

    pub fn press_key(&mut self, engine: &Engine, view: u64, key: Key) {
        for pressed in [true, false] {
            let event = KeyEvent {
                key,
                physical_key: key,
                pressed,
                modifiers: Modifiers::NONE,
                text: None,
                repeat: false,
            };
            self.send_key(engine, view, event);
        }
    }

    fn send_mouse(&mut self, engine: &Engine, view: u64, rect: Rect, scale: f32, mouse: Mouse) {
        self.serial += 1;
        engine.view(server::ENQUEUE_MOUSE_EVENT, view, |b| {
            b.put(self.serial);
            b.put(mouse.kind);

            let local = (mouse.position - rect.min) * scale;
            for point in [local, mouse.position.to_vec2() * scale] {
                b.put(point.x.round() as i32);
                b.put(point.y.round() as i32);
            }

            b.put(mouse.button);
            b.put(self.buttons);
            b.put(modifiers(mouse.modifiers));

            for delta in [
                mouse.delta,
                mouse.delta * if mouse.precise { 3. } else { 1. },
            ] {
                b.put(f64::from(delta.x));
                b.put(f64::from(delta.y));
            }

            b.put(mouse.precise);
            b.put(0u8);
            b.put(self.clicks);
            b.put(false);
            b.put(0u64);
            b.extend([0; 5]); // Optional scrollbar, pen, gesture, pointer lock, autoscroll
        });
    }

    pub fn leave(&mut self, engine: &Engine, view: u64, rect: Rect, input: &InputState) {
        let Some(position) = self.position.take() else {
            return;
        };

        let mouse = Mouse {
            kind: 3,
            position,
            modifiers: input.modifiers,
            ..Default::default()
        };
        self.send_mouse(engine, view, rect, input.pixels_per_point(), mouse);
    }

    pub fn forward(
        &mut self,
        engine: &mut Engine,
        view: u64,
        rect: Rect,
        input: &InputState,
        interactive: bool,
        keyboard: bool,
    ) {
        if !interactive && self.buttons == 0 {
            return;
        }

        let scale = input.pixels_per_point();
        let mut events = input.events.iter().peekable();
        while let Some(event) = events.next() {
            let mut mouse = Mouse {
                kind: 2,
                modifiers: input.modifiers,
                ..Default::default()
            };

            match event {
                Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers,
                } if rect.contains(*pos) || self.buttons != 0 => {
                    let bit = match button {
                        PointerButton::Primary => 1,
                        PointerButton::Secondary => 2,
                        PointerButton::Middle => 4,
                        PointerButton::Extra1 => 8,
                        PointerButton::Extra2 => 16,
                    };

                    // A menu or tab shortcut can consume the press before we see the release.
                    if (*pressed && !interactive) || (!*pressed && self.buttons & bit == 0) {
                        continue;
                    }

                    mouse.kind = u8::from(!pressed);
                    mouse.button = bit;
                    mouse.modifiers = *modifiers;
                    mouse.position = *pos;
                    self.position = Some(*pos);

                    if *pressed {
                        self.buttons |= bit;
                        self.clicks = if self.last_click.is_some_and(|(time, p, b)| {
                            b == bit && input.time - time < 0.45 && p.distance(*pos) < 5.
                        }) {
                            self.clicks % 3 + 1
                        } else {
                            1
                        };
                        self.last_click = Some((input.time, *pos, bit));
                    } else {
                        self.buttons &= !bit;
                    }
                }
                _ if !interactive => continue,
                Event::PointerMoved(pos) if rect.contains(*pos) || self.buttons != 0 => {
                    mouse.position = *pos;
                    self.position = Some(*pos);
                }
                Event::PointerMoved(_) | Event::PointerGone => {
                    self.leave(engine, view, rect, input);
                    continue;
                }
                Event::MouseWheel {
                    delta,
                    unit,
                    modifiers,
                    ..
                } if input
                    .pointer
                    .hover_pos()
                    .is_some_and(|pos| rect.contains(pos)) =>
                {
                    if modifiers.command {
                        engine.act(
                            view,
                            if delta.y > 0. {
                                Action::ZoomIn
                            } else {
                                Action::ZoomOut
                            },
                        );
                        continue;
                    }

                    mouse.position = input.pointer.hover_pos().unwrap();
                    mouse.kind = 5;
                    mouse.modifiers = *modifiers;
                    mouse.precise = *unit == MouseWheelUnit::Point;
                    mouse.delta = -*delta
                        * match unit {
                            MouseWheelUnit::Point => 1.,
                            MouseWheelUnit::Line => 120.,
                            MouseWheelUnit::Page => rect.height(),
                        };
                }
                _ if !keyboard => continue,
                Event::Key {
                    key,
                    physical_key,
                    pressed,
                    repeat,
                    modifiers: mods,
                } => {
                    if *pressed && mods.command && *key == Key::A {
                        engine.act(view, Action::SelectAll);
                        continue;
                    }

                    if *pressed
                        && *key == Key::V
                        && mods.matches_exact(Modifiers::COMMAND | Modifiers::SHIFT)
                    {
                        engine.paste(view, PasteMode::PlainText);
                        continue;
                    }

                    // winit supplies the text of a key just after its down event.
                    let text = match events.peek() {
                        Some(Event::Text(s)) if *pressed && s.chars().count() == 1 => {
                            let ch = s.chars().next();
                            events.next();

                            ch
                        }
                        _ if *key == Key::Enter => Some('\n'),
                        _ => None,
                    };

                    let event = KeyEvent {
                        key: *key,
                        physical_key: physical_key.unwrap_or(*key),
                        pressed: *pressed,
                        modifiers: *mods,
                        text,
                        repeat: *repeat,
                    };
                    self.send_key(engine, view, event);
                    continue;
                }
                Event::Copy => {
                    engine.act(view, Action::Copy);
                    continue;
                }
                Event::Cut => {
                    engine.act(view, Action::Cut);
                    continue;
                }
                Event::Paste(text) | Event::Text(text) | Event::Ime(ImeEvent::Commit(text)) => {
                    if text.len() < 30_000 {
                        engine.view(server::COMMIT_TEXT_FROM_INPUT_METHOD, view, |b| {
                            wire::put_utf16(b, text);
                            b.put(0i32);
                            b.put(0i32);
                        });
                    }
                    continue;
                }
                Event::Ime(ImeEvent::Preedit { text, .. }) => {
                    engine.view(server::SET_MARKED_TEXT_FROM_INPUT_METHOD, view, |b| {
                        wire::put_utf16(b, text)
                    });
                    continue;
                }
                _ => continue,
            }

            self.send_mouse(engine, view, rect, scale, mouse);
        }
    }
}

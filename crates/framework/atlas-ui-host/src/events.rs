//! Platform events to interface events.
//!
//! Positions arrive in physical pixels and leave in logical ones (divided by the scale factor).
//! A wheel line is [`WHEEL_LINE_PX`] logical pixels whatever the scale, and the platform sign
//! (a positive line is "up") is flipped because the interface offset grows downwards. Modifier
//! keys are tracked here, since platform key events carry none.

use atlas_platform::{ButtonState, Key as PKey, MouseButton, PlatformEvent};
use atlas_ui::input::{Button, InputEvent, Key, KeyEvent, Modifiers, PointerEvent, PointerKind};

/// Logical pixels of one wheel line.
pub const WHEEL_LINE_PX: f32 = 40.0; // fixed: the line size of the interface input rule

/// What one platform event means to the host.
#[derive(Clone, Debug, PartialEq)]
pub enum Mapped {
    /// An event for the input router.
    Input(InputEvent),
    /// The drawable has a new size in physical pixels (zero in either axis: minimised).
    Resized {
        /// Width in physical pixels.
        width: u32,
        /// Height in physical pixels.
        height: u32,
    },
    /// The scale factor changed (already applied to the mapper).
    Scale(f64),
    /// The user asked to close the window.
    Close,
    /// Not an interface event.
    Ignored,
}

/// The state the mapping needs: scale, modifiers, pointer position and the input clock.
#[derive(Clone, Debug)]
pub struct EventMapper {
    scale: f64,
    mods: Modifiers,
    pos: [f32; 2],
    time_ms: u64,
}

fn valid_scale(scale: f64) -> bool {
    scale.is_finite() && scale > 0.0
}

fn modifier(key: PKey) -> Option<Modifiers> {
    Some(match key {
        PKey::Shift => Modifiers::SHIFT,
        PKey::Control => Modifiers::CTRL,
        PKey::Alt => Modifiers::ALT,
        PKey::Super => Modifiers::META,
        _ => return None,
    })
}

/// The keys without their own platform variant that the interface reads as the character of
/// their place on a US keyboard: the decimal marks, the minus and the slash of the main block (the
/// slash's place is the minus of a Spanish keyboard), and the keypad's digits, decimal key and
/// minus (studio-ux-v2 4.1: typed values read by place, never needing `Shift`), the keypad's
/// plus (the Studio's gizmo size, TT-6) and the equals key beside the minus (the Studio's zoom,
/// CU-2: the inverted exclamation mark of a Spanish keyboard).
const PLACED: [(&str, char); 19] = [
    ("Period", '.'),
    ("Comma", ','),
    ("Minus", '-'),
    ("Equal", '='),
    ("Slash", '/'),
    ("NumpadDecimal", '.'),
    ("NumpadComma", ','),
    ("NumpadSubtract", '-'),
    ("NumpadAdd", '+'),
    ("Numpad0", '0'),
    ("Numpad1", '1'),
    ("Numpad2", '2'),
    ("Numpad3", '3'),
    ("Numpad4", '4'),
    ("Numpad5", '5'),
    ("Numpad6", '6'),
    ("Numpad7", '7'),
    ("Numpad8", '8'),
    ("Numpad9", '9'),
]; // fixed: the places typed values read

fn placed(key: PKey) -> Option<Key> {
    PLACED
        .iter()
        .find(|(name, _)| PKey::named(name) == key)
        .map(|(_, c)| Key::Char(*c))
}

fn key_of(key: PKey) -> Option<Key> {
    Some(match key {
        PKey::Other(_) => return placed(key),
        PKey::Char(c) => Key::Char(c.to_lowercase().next().unwrap_or(c)),
        PKey::Space => Key::Space,
        PKey::Enter => Key::Enter,
        PKey::Escape => Key::Escape,
        PKey::Tab => Key::Tab,
        PKey::Backspace => Key::Backspace,
        PKey::Delete => Key::Delete,
        PKey::Home => Key::Home,
        PKey::End => Key::End,
        PKey::PageUp => Key::PageUp,
        PKey::PageDown => Key::PageDown,
        PKey::Left => Key::Left,
        PKey::Right => Key::Right,
        PKey::Up => Key::Up,
        PKey::Down => Key::Down,
        PKey::F(n) => Key::F(n),
        _ => return None,
    })
}

fn button_of(button: MouseButton) -> Button {
    match button {
        MouseButton::Left => Button::Left,
        MouseButton::Right => Button::Right,
        MouseButton::Middle => Button::Middle,
        MouseButton::Back => Button::Other(3), // fixed: platform index of the back button
        MouseButton::Forward => Button::Other(4), // fixed: platform index of the forward button
        MouseButton::Other(n) => Button::Other(u8::try_from(n).unwrap_or(u8::MAX)),
    }
}

impl EventMapper {
    /// A mapper at this scale factor (one when it is not a positive number).
    #[must_use]
    pub fn new(scale: f64) -> Self {
        Self {
            scale: if valid_scale(scale) { scale } else { 1.0 },
            mods: Modifiers::NONE,
            pos: [0.0; 2],
            time_ms: 0,
        }
    }

    /// The scale factor.
    #[must_use]
    pub fn scale(&self) -> f64 {
        self.scale
    }

    /// Sets the scale factor; a value that is not a positive number changes nothing.
    pub fn set_scale(&mut self, scale: f64) {
        if valid_scale(scale) {
            self.scale = scale;
        }
    }

    /// Sets the input clock used for the events that follow.
    pub fn set_time(&mut self, ms: u64) {
        self.time_ms = ms;
    }

    /// The last pointer position, in logical pixels.
    #[must_use]
    pub fn position(&self) -> [f32; 2] {
        self.pos
    }

    fn pointer(&self, kind: PointerKind) -> PointerEvent {
        PointerEvent::new(kind, self.pos, self.time_ms).modifiers(self.mods)
    }

    /// Maps one event, updating the tracked state.
    pub fn map(&mut self, event: &PlatformEvent) -> Mapped {
        match event {
            PlatformEvent::Key { key, state, repeat } => {
                let pressed = *state == ButtonState::Pressed;
                if let Some(bit) = modifier(*key) {
                    self.mods = if pressed {
                        self.mods.with(bit)
                    } else {
                        self.without(bit)
                    };
                    return Mapped::Ignored;
                }
                let Some(key) = key_of(*key) else {
                    return Mapped::Ignored;
                };
                let mut e = KeyEvent::press(key).modifiers(self.mods);
                e.pressed = pressed;
                e.repeat = *repeat;
                Mapped::Input(InputEvent::Key(e))
            }
            PlatformEvent::Text(text) => {
                if text.chars().all(char::is_control) {
                    Mapped::Ignored
                } else {
                    Mapped::Input(InputEvent::Text(text.clone()))
                }
            }
            PlatformEvent::MouseMove { x, y } => {
                if !(x.is_finite() && y.is_finite()) {
                    return Mapped::Ignored;
                }
                self.pos = [(x / self.scale) as f32, (y / self.scale) as f32];
                Mapped::Input(InputEvent::Pointer(self.pointer(PointerKind::Move)))
            }
            PlatformEvent::MouseButton { button, state } => {
                let kind = if *state == ButtonState::Pressed {
                    PointerKind::Down
                } else {
                    PointerKind::Up
                };
                let e = self.pointer(kind).button(button_of(*button));
                Mapped::Input(InputEvent::Pointer(e))
            }
            PlatformEvent::Scroll { dx, dy } => {
                if !(dx.is_finite() && dy.is_finite()) {
                    return Mapped::Ignored;
                }
                let wheel = [-(*dx as f32) * WHEEL_LINE_PX, -(*dy as f32) * WHEEL_LINE_PX];
                let e = self.pointer(PointerKind::Wheel).wheel(wheel);
                Mapped::Input(InputEvent::Pointer(e))
            }
            PlatformEvent::FocusLost => {
                self.mods = Modifiers::NONE;
                Mapped::Input(InputEvent::Pointer(self.pointer(PointerKind::Cancel)))
            }
            PlatformEvent::Resized { width, height } => Mapped::Resized {
                width: *width,
                height: *height,
            },
            PlatformEvent::ScaleChanged(scale) => {
                if valid_scale(*scale) {
                    self.scale = *scale;
                    Mapped::Scale(*scale)
                } else {
                    Mapped::Ignored
                }
            }
            PlatformEvent::CloseRequested => Mapped::Close,
            _ => Mapped::Ignored,
        }
    }

    /// The held modifiers without `bit` (the type has no removal).
    fn without(&self, bit: Modifiers) -> Modifiers {
        [
            Modifiers::SHIFT,
            Modifiers::CTRL,
            Modifiers::ALT,
            Modifiers::META,
        ]
        .into_iter()
        .filter(|m| *m != bit && self.mods.contains(*m))
        .fold(Modifiers::NONE, Modifiers::with)
    }
}

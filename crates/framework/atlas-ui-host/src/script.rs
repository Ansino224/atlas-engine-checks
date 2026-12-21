//! Interaction scripts (`atlas_ui::input::harness` text) as platform events, one frame per
//! statement, so a script drives the same path a real window does.

use atlas_platform::{ButtonState, Key as PKey, MouseButton, PlatformEvent};
use atlas_ui::input::harness::{parse, ScriptError, Step};
use atlas_ui::input::{Button, Key, Modifiers};

use crate::events::WHEEL_LINE_PX;

/// The events of one frame of a script and the time that passes before it.
#[derive(Clone, Debug, PartialEq)]
pub struct ScriptFrame {
    /// Milliseconds the frame clock advances (a `wait` statement).
    pub wait_ms: u64,
    /// The platform events of the frame.
    pub events: Vec<PlatformEvent>,
}

fn unsupported(step: &Step, reason: &'static str) -> ScriptError {
    ScriptError {
        statement: step.to_string(),
        reason,
    }
}

fn mouse(button: Button) -> MouseButton {
    match button {
        Button::Left => MouseButton::Left,
        Button::Right => MouseButton::Right,
        Button::Middle => MouseButton::Middle,
        Button::Other(3) => MouseButton::Back,
        Button::Other(4) => MouseButton::Forward,
        Button::Other(n) => MouseButton::Other(u16::from(n)),
    }
}

fn platform_key(key: Key) -> PKey {
    match key {
        Key::Char(c) => PKey::Char(c.to_ascii_uppercase()),
        Key::Tab => PKey::Tab,
        Key::Enter => PKey::Enter,
        Key::Space => PKey::Space,
        Key::Escape => PKey::Escape,
        Key::Up => PKey::Up,
        Key::Down => PKey::Down,
        Key::Left => PKey::Left,
        Key::Right => PKey::Right,
        Key::Home => PKey::Home,
        Key::End => PKey::End,
        Key::PageUp => PKey::PageUp,
        Key::PageDown => PKey::PageDown,
        Key::Backspace => PKey::Backspace,
        Key::Delete => PKey::Delete,
        Key::F(n) => PKey::F(n),
    }
}

fn key_event(key: PKey, pressed: bool) -> PlatformEvent {
    PlatformEvent::Key {
        key,
        state: if pressed {
            ButtonState::Pressed
        } else {
            ButtonState::Released
        },
        repeat: false,
    }
}

fn frame(step: &Step, scale: f64) -> Result<ScriptFrame, ScriptError> {
    let button = |b: Button, state| PlatformEvent::MouseButton {
        button: mouse(b),
        state,
    };
    let events = match step {
        Step::Move(p) => vec![PlatformEvent::MouseMove {
            x: f64::from(p[0]) * scale,
            y: f64::from(p[1]) * scale,
        }],
        Step::Down(b) => vec![button(*b, ButtonState::Pressed)],
        Step::Up(b) => vec![button(*b, ButtonState::Released)],
        Step::Wheel(d) => vec![PlatformEvent::Scroll {
            dx: -f64::from(d[0] / WHEEL_LINE_PX),
            dy: -f64::from(d[1] / WHEEL_LINE_PX),
        }],
        Step::Cancel => vec![PlatformEvent::FocusLost],
        Step::Text(t) => vec![PlatformEvent::Text(t.clone())],
        Step::Key {
            key,
            modifiers,
            pressed,
        } => {
            let key = platform_key(*key);
            let held: Vec<PKey> = [
                (Modifiers::SHIFT, PKey::Shift),
                (Modifiers::CTRL, PKey::Control),
                (Modifiers::ALT, PKey::Alt),
                (Modifiers::META, PKey::Super),
            ]
            .into_iter()
            .filter(|(m, _)| modifiers.contains(*m))
            .map(|(_, k)| k)
            .collect();
            let mut out: Vec<PlatformEvent> = held.iter().map(|k| key_event(*k, true)).collect();
            out.push(key_event(key, *pressed));
            if *pressed {
                out.push(key_event(key, false));
            }
            out.extend(held.iter().rev().map(|k| key_event(*k, false)));
            out
        }
        Step::Wait(ms) => {
            return Ok(ScriptFrame {
                wait_ms: *ms,
                events: Vec::new(),
            })
        }
        Step::Time(_) | Step::Focus(_) | Step::PushScope(_) | Step::PopScope | Step::Expect(_) => {
            return Err(unsupported(step, "not available without a named tree"));
        }
    };
    Ok(ScriptFrame { wait_ms: 0, events })
}

/// Reads a script and turns each statement into one frame of platform events at `scale`.
///
/// # Errors
/// A statement that is not part of the format, or one that needs names (`focus`, `push`, `pop`)
/// or sets the clock (`time`).
pub fn frames(text: &str, scale: f64) -> Result<Vec<ScriptFrame>, ScriptError> {
    parse(text)?.iter().map(|s| frame(s, scale)).collect()
}

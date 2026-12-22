//! Bindings as text, so an input map is project data: `kind:name`, with a scale after `*` for
//! the kinds that have one.
//!
//! | Text | Binding |
//! |---|---|
//! | `key:W`, `key:Space`, `key:F5`, `key:Backquote`, `key:#57` | [`Binding::Key`] (a letter, a digit, a named key, a place name, a platform code) |
//! | `key:Alt+Enter` | [`Binding::Chord`] (one modifier: `Shift`, `Control`, `Alt`, `Super`) |
//! | `keys:A/D` | [`Binding::KeyPair`] (negative, then positive) |
//! | `mouse:Left` | [`Binding::Mouse`] |
//! | `motion:x*0.5`, `scroll:y` | [`Binding::MouseMotion`], [`Binding::Scroll`] (scale 1 when left out) |
//! | `pad:South` | [`Binding::GamepadButton`] |
//! | `pad_axis:LeftX`, `pad_axis:LeftY*-1` | [`Binding::GamepadAxis`] |
//! | `pad_axis:LeftY+`, `pad_axis:LeftY-` | [`Binding::GamepadHalfAxis`] (the push up, the push down) |
//! | `pad:unplugged` | [`Binding::GamepadLost`] |
//! | `pads:DPadLeft/DPadRight` | [`Binding::GamepadButtonPair`] |

use std::fmt;

use atlas_core::{err, Result};
use atlas_platform::{GamepadAxis, GamepadButton, Key, MouseButton};

use crate::action::{Axis, Binding};
use crate::errors::BAD_BINDING;

/// The keys with a name (letters, digits, `F1` to `F24` and platform codes are spelled apart).
const NAMED_KEYS: [Key; 19] = [
    Key::Space,
    Key::Enter,
    Key::Escape,
    Key::Tab,
    Key::Backspace,
    Key::Delete,
    Key::Insert,
    Key::Home,
    Key::End,
    Key::PageUp,
    Key::PageDown,
    Key::Left,
    Key::Right,
    Key::Up,
    Key::Down,
    Key::Shift,
    Key::Control,
    Key::Alt,
    Key::Super,
]; // fixed: every variant of `Key` that has a name

/// The modifiers a chord may hold.
const MODIFIERS: [Key; 4] = [Key::Shift, Key::Control, Key::Alt, Key::Super]; // fixed: the modifier variants of `Key`

/// Keys without a variant of their own, spelled by their place on the keyboard: the names the
/// window gives them, each read as `Key::named(name)`.
const PLACE_KEYS: [&str; 12] = [
    "Backquote",
    "Minus",
    "Equal",
    "BracketLeft",
    "BracketRight",
    "Backslash",
    "Semicolon",
    "Quote",
    "Comma",
    "Period",
    "Slash",
    "CapsLock",
]; // fixed: the punctuation keys of a US layout and Caps Lock; others keep the `#code` form

/// The mouse buttons with a name.
const MOUSE_BUTTONS: [MouseButton; 5] = [
    MouseButton::Left,
    MouseButton::Right,
    MouseButton::Middle,
    MouseButton::Back,
    MouseButton::Forward,
]; // fixed: every named variant of `MouseButton`

/// Every controller button.
const PAD_BUTTONS: [GamepadButton; 15] = [
    GamepadButton::South,
    GamepadButton::East,
    GamepadButton::West,
    GamepadButton::North,
    GamepadButton::LeftBumper,
    GamepadButton::RightBumper,
    GamepadButton::Back,
    GamepadButton::Start,
    GamepadButton::Guide,
    GamepadButton::LeftStick,
    GamepadButton::RightStick,
    GamepadButton::DPadUp,
    GamepadButton::DPadDown,
    GamepadButton::DPadLeft,
    GamepadButton::DPadRight,
]; // fixed: every variant of `GamepadButton`

/// What a `pad:` binding says for a controller that leaves.
const UNPLUGGED: &str = "unplugged"; // fixed: the text of `Binding::GamepadLost`, no button's name

/// Every controller axis.
const PAD_AXES: [GamepadAxis; 6] = [
    GamepadAxis::LeftX,
    GamepadAxis::LeftY,
    GamepadAxis::RightX,
    GamepadAxis::RightY,
    GamepadAxis::LeftTrigger,
    GamepadAxis::RightTrigger,
]; // fixed: every variant of `GamepadAxis`

fn bad(text: &str, reason: &str) -> atlas_core::AtlasError {
    err!(BAD_BINDING, text = text, reason = reason)
}

/// The variant of `table` whose `Debug` spelling is `name`.
fn by_name<T: Copy + fmt::Debug>(table: &[T], name: &str) -> Option<T> {
    table.iter().copied().find(|v| format!("{v:?}") == name)
}

fn key_name(key: Key) -> String {
    match key {
        Key::Char(c) => c.to_string(),
        Key::F(n) => format!("F{n}"),
        Key::Other(code) => PLACE_KEYS
            .iter()
            .find(|name| Key::named(name) == key)
            .map_or_else(|| format!("#{code}"), |name| (*name).to_owned()),
        named => format!("{named:?}"),
    }
}

fn parse_key(name: &str) -> Option<Key> {
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        return (c.is_ascii_uppercase() || c.is_ascii_digit()).then_some(Key::Char(c));
    }
    if let Some(code) = name.strip_prefix('#') {
        return code.parse().ok().map(Key::Other);
    }
    if let Some(n) = name.strip_prefix('F').and_then(|n| n.parse::<u8>().ok()) {
        return (1..=24).contains(&n).then_some(Key::F(n));
    }
    by_name(&NAMED_KEYS, name).or_else(|| PLACE_KEYS.contains(&name).then(|| Key::named(name)))
}

/// `Modifier+Key`: one modifier, then a key that is not one.
fn chord(text: &str, rest: &str) -> Result<Binding> {
    let (modifier, key) = rest
        .split_once('+')
        .ok_or_else(|| bad(text, "a chord is `Modifier+Key`"))?;
    if key.contains('+') {
        return Err(bad(text, "a chord has one modifier"));
    }
    let modifier = parse_key(modifier)
        .filter(|m| MODIFIERS.contains(m))
        .ok_or_else(|| bad(text, "the modifier is one of Shift, Control, Alt, Super"))?;
    let key = parse_key(key)
        .filter(|k| !MODIFIERS.contains(k))
        .ok_or_else(|| {
            bad(
                text,
                &format!("`{key}` is not a key that a modifier can hold"),
            )
        })?;
    Ok(Binding::Chord { modifier, key })
}

fn mouse_name(button: MouseButton) -> String {
    match button {
        MouseButton::Other(code) => format!("#{code}"),
        named => format!("{named:?}"),
    }
}

fn parse_mouse(name: &str) -> Option<MouseButton> {
    match name.strip_prefix('#') {
        Some(code) => code.parse().ok().map(MouseButton::Other),
        None => by_name(&MOUSE_BUTTONS, name),
    }
}

fn parse_axis(name: &str) -> Option<Axis> {
    match name {
        "x" => Some(Axis::X),
        "y" => Some(Axis::Y),
        _ => None,
    }
}

/// `name` and its scale (`name*scale`, scale 1 when left out).
fn scaled<'a>(text: &str, rest: &'a str) -> Result<(&'a str, f64)> {
    let Some((name, scale)) = rest.split_once('*') else {
        return Ok((rest, 1.0));
    };
    match scale.parse::<f64>() {
        Ok(scale) if scale.is_finite() => Ok((name, scale)),
        _ => Err(bad(text, "the scale after `*` must be a finite number")),
    }
}

/// `negative/positive`.
fn pair<'a>(text: &str, rest: &'a str) -> Result<(&'a str, &'a str)> {
    rest.split_once('/')
        .ok_or_else(|| bad(text, "a pair is two names joined by `/`"))
}

impl Binding {
    /// Reads a binding from its text (see the [module](self) table).
    ///
    /// # Errors
    /// `ATL-INPUT-0004` naming the text and what is wrong with it.
    pub fn parse(text: &str) -> Result<Self> {
        let (kind, rest) = text
            .split_once(':')
            .ok_or_else(|| bad(text, "a binding is `kind:name`"))?;
        let unknown = |what: &str| bad(text, &format!("`{rest}` is not a {what}"));
        let binding = match kind {
            "key" if rest.contains('+') => chord(text, rest)?,
            "key" => Self::Key(parse_key(rest).ok_or_else(|| unknown("key"))?),
            "keys" => {
                let (negative, positive) = pair(text, rest)?;
                Self::KeyPair {
                    negative: parse_key(negative).ok_or_else(|| unknown("pair of keys"))?,
                    positive: parse_key(positive).ok_or_else(|| unknown("pair of keys"))?,
                }
            }
            "mouse" => Self::Mouse(parse_mouse(rest).ok_or_else(|| unknown("mouse button"))?),
            "motion" | "scroll" => {
                let (name, scale) = scaled(text, rest)?;
                let axis = parse_axis(name).ok_or_else(|| unknown("pointer axis (x or y)"))?;
                if kind == "motion" {
                    Self::MouseMotion { axis, scale }
                } else {
                    Self::Scroll { axis, scale }
                }
            }
            "pad" if rest == UNPLUGGED => Self::GamepadLost,
            "pad" => Self::GamepadButton(
                by_name(&PAD_BUTTONS, rest).ok_or_else(|| unknown("controller button"))?,
            ),
            "pad_axis" => {
                let (name, scale) = scaled(text, rest)?;
                let half = match name.as_bytes().last() {
                    Some(b'+') => Some(true),
                    Some(b'-') => Some(false),
                    _ => None,
                };
                let name = if half.is_some() {
                    &name[..name.len() - 1]
                } else {
                    name
                };
                let axis = by_name(&PAD_AXES, name).ok_or_else(|| unknown("controller axis"))?;
                match half {
                    Some(positive) => Self::GamepadHalfAxis {
                        axis,
                        positive,
                        scale,
                    },
                    None => Self::GamepadAxis { axis, scale },
                }
            }
            "pads" => {
                let (negative, positive) = pair(text, rest)?;
                let button = |name| {
                    by_name(&PAD_BUTTONS, name).ok_or_else(|| unknown("pair of controller buttons"))
                };
                Self::GamepadButtonPair {
                    negative: button(negative)?,
                    positive: button(positive)?,
                }
            }
            _ => {
                return Err(bad(
                    text,
                    "the kind is one of key, keys, mouse, motion, scroll, pad, pad_axis, pads",
                ))
            }
        };
        Ok(binding)
    }
}

fn axis_name(axis: Axis) -> &'static str {
    match axis {
        Axis::X => "x",
        Axis::Y => "y",
    }
}

/// `*scale` unless the scale is 1.
fn scale_text(scale: f64) -> String {
    if scale.to_bits() == 1.0_f64.to_bits() {
        String::new()
    } else {
        format!("*{scale:?}")
    }
}

/// The text [`Binding::parse`] reads back to the same binding.
impl fmt::Display for Binding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Key(key) => write!(f, "key:{}", key_name(key)),
            Self::Chord { modifier, key } => {
                write!(f, "key:{}+{}", key_name(modifier), key_name(key))
            }
            Self::KeyPair { negative, positive } => {
                write!(f, "keys:{}/{}", key_name(negative), key_name(positive))
            }
            Self::Mouse(button) => write!(f, "mouse:{}", mouse_name(button)),
            Self::MouseMotion { axis, scale } => {
                write!(f, "motion:{}{}", axis_name(axis), scale_text(scale))
            }
            Self::Scroll { axis, scale } => {
                write!(f, "scroll:{}{}", axis_name(axis), scale_text(scale))
            }
            Self::GamepadLost => write!(f, "pad:{UNPLUGGED}"),
            Self::GamepadButton(button) => write!(f, "pad:{button:?}"),
            Self::GamepadAxis { axis, scale } => {
                write!(f, "pad_axis:{axis:?}{}", scale_text(scale))
            }
            Self::GamepadHalfAxis {
                axis,
                positive,
                scale,
            } => {
                let half = if positive { '+' } else { '-' };
                write!(f, "pad_axis:{axis:?}{half}{}", scale_text(scale))
            }
            Self::GamepadButtonPair { negative, positive } => {
                write!(f, "pads:{negative:?}/{positive:?}")
            }
        }
    }
}

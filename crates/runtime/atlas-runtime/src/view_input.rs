//! The input the Studio's Game view sends a run (studio-ux-v2 section 3.2, PT-4): while the game
//! has the keyboard and mouse, the Studio sends each event as one text line on the view channel
//! ([`ViewMessage::Input`](crate::view_channel::ViewMessage::Input)) and the run applies it to its
//! input state as an event of its own window, so its input map reads it unchanged.
//!
//! | Line | Event |
//! |---|---|
//! | `key <name> down\|up\|repeat` | a key (`A` to `Z`, `0` to `9`, any other one character, `U+<hex>` for a blank or control character, `F1` to `F24`, `#<code>`, or a named key such as `Space`, `PageDown`, `Shift`) |
//! | `button <name> down\|up` | a mouse button (`Left`, `Right`, `Middle`, `Back`, `Forward`, `#<code>`) |
//! | `move <x> <y>` | the pointer, in pixels of the frame from its top-left corner |
//! | `delta <dx> <dy>` | raw pointer motion |
//! | `scroll <dx> <dy>` | the wheel, in lines |
//! | `text <hex>` | typed text, its UTF-8 bytes as hex (at most [`TEXT_MAX`] bytes) |
//! | `focus on\|off` | the game got or lost the input (`off` releases what it held) |
//! | `pad <n> on\|off` | controller `n` was plugged in or unplugged (`off` releases what it held) |
//! | `pad <n> button <name> down\|up` | a controller button (`South`, `East`, `West`, `North`, `LeftBumper`, `RightBumper`, `Back`, `Start`, `Guide`, `LeftStick`, `RightStick`, `DPadUp`, `DPadDown`, `DPadLeft`, `DPadRight`) |
//! | `pad <n> axis <name> <value>` | a controller axis at `-1..=1` (`LeftX`, `LeftY`, `RightX`, `RightY`, `LeftTrigger`, `RightTrigger`) |
//!
//! The Studio reads controllers only while the game has the input (L-studio-124). Every number is
//! finite and within [`COORD_MAX`]; a line outside this table is ignored, so an
//! older run reads none of these lines and a newer Studio needs no new header version. The run
//! applies at most [`INPUT_PER_FRAME`] messages a frame and leaves the rest for the next one.

use atlas_platform::{
    ButtonState, GamepadAxis, GamepadButton, GamepadId, Key, MouseButton, PlatformEvent,
};

/// The largest coordinate or motion a line carries.
pub const COORD_MAX: f64 = 1_048_576.0; // fixed: 2^20, far above any frame (the cap is 4M pixels)
/// The longest text of one line in bytes (its hex then fits the line cap of the channel).
pub const TEXT_MAX: usize = 96; // fixed: 192 hex digits, under the 256-byte line cap
/// Messages the run applies in one frame at most.
pub const INPUT_PER_FRAME: usize = 256; // fixed: far above a person's events in a frame

/// Keys with a name of their own, spelled as their variant.
const NAMED: [(Key, &str); 19] = [
    (Key::Space, "Space"),
    (Key::Enter, "Enter"),
    (Key::Escape, "Escape"),
    (Key::Tab, "Tab"),
    (Key::Backspace, "Backspace"),
    (Key::Delete, "Delete"),
    (Key::Insert, "Insert"),
    (Key::Home, "Home"),
    (Key::End, "End"),
    (Key::PageUp, "PageUp"),
    (Key::PageDown, "PageDown"),
    (Key::Left, "Left"),
    (Key::Right, "Right"),
    (Key::Up, "Up"),
    (Key::Down, "Down"),
    (Key::Shift, "Shift"),
    (Key::Control, "Control"),
    (Key::Alt, "Alt"),
    (Key::Super, "Super"),
]; // fixed: every named variant of `Key`

/// Mouse buttons with a name of their own.
const BUTTONS: [(MouseButton, &str); 5] = [
    (MouseButton::Left, "Left"),
    (MouseButton::Right, "Right"),
    (MouseButton::Middle, "Middle"),
    (MouseButton::Back, "Back"),
    (MouseButton::Forward, "Forward"),
]; // fixed: every named variant of `MouseButton`

/// Controller buttons by name, spelled as their variant.
const PAD_BUTTONS: [(GamepadButton, &str); 15] = [
    (GamepadButton::South, "South"),
    (GamepadButton::East, "East"),
    (GamepadButton::West, "West"),
    (GamepadButton::North, "North"),
    (GamepadButton::LeftBumper, "LeftBumper"),
    (GamepadButton::RightBumper, "RightBumper"),
    (GamepadButton::Back, "Back"),
    (GamepadButton::Start, "Start"),
    (GamepadButton::Guide, "Guide"),
    (GamepadButton::LeftStick, "LeftStick"),
    (GamepadButton::RightStick, "RightStick"),
    (GamepadButton::DPadUp, "DPadUp"),
    (GamepadButton::DPadDown, "DPadDown"),
    (GamepadButton::DPadLeft, "DPadLeft"),
    (GamepadButton::DPadRight, "DPadRight"),
]; // fixed: every variant of `GamepadButton`

/// Controller axes by name, spelled as their variant.
const PAD_AXES: [(GamepadAxis, &str); 6] = [
    (GamepadAxis::LeftX, "LeftX"),
    (GamepadAxis::LeftY, "LeftY"),
    (GamepadAxis::RightX, "RightX"),
    (GamepadAxis::RightY, "RightY"),
    (GamepadAxis::LeftTrigger, "LeftTrigger"),
    (GamepadAxis::RightTrigger, "RightTrigger"),
]; // fixed: every variant of `GamepadAxis`

/// One input event of the Game view.
#[derive(Clone, Debug, PartialEq)]
pub enum ViewInput {
    /// A key changed state (`repeat` only with `Pressed`).
    Key {
        /// The physical key.
        key: Key,
        /// Down or up.
        state: ButtonState,
        /// An auto-repeat of a held key.
        repeat: bool,
    },
    /// A mouse button changed state.
    Button {
        /// The button.
        button: MouseButton,
        /// Down or up.
        state: ButtonState,
    },
    /// The pointer moved to a position in frame pixels.
    Move {
        /// From the left edge.
        x: f64,
        /// From the top edge.
        y: f64,
    },
    /// Raw pointer motion.
    Delta {
        /// Horizontal.
        dx: f64,
        /// Vertical.
        dy: f64,
    },
    /// Wheel motion in lines.
    Scroll {
        /// Horizontal.
        dx: f64,
        /// Vertical.
        dy: f64,
    },
    /// Typed text (at most [`TEXT_MAX`] bytes).
    Text(String),
    /// The game got (`true`) or lost the input.
    Focus(bool),
    /// A controller was plugged in.
    PadOn(GamepadId),
    /// A controller was unplugged: what it held is released.
    PadOff(GamepadId),
    /// A controller button changed state.
    PadButton {
        /// Which controller.
        id: GamepadId,
        /// Which button.
        button: GamepadButton,
        /// Down or up.
        state: ButtonState,
    },
    /// A controller axis moved to `value`, within `-1..=1`.
    PadAxis {
        /// Which controller.
        id: GamepadId,
        /// Which axis.
        axis: GamepadAxis,
        /// Where it is.
        value: f64,
    },
}

impl ViewInput {
    /// The input of a window event: keys, buttons, pointer, wheel, text (cut to [`TEXT_MAX`]
    /// bytes at a character boundary) and focus; `None` for any other event or empty text.
    #[must_use]
    pub fn from_event(event: &PlatformEvent) -> Option<Self> {
        Some(match event {
            PlatformEvent::Key { key, state, repeat } => Self::Key {
                key: *key,
                state: *state,
                repeat: *repeat && *state == ButtonState::Pressed,
            },
            PlatformEvent::MouseButton { button, state } => Self::Button {
                button: *button,
                state: *state,
            },
            PlatformEvent::MouseMove { x, y } => Self::Move { x: *x, y: *y },
            PlatformEvent::MouseDelta { dx, dy } => Self::Delta { dx: *dx, dy: *dy },
            PlatformEvent::Scroll { dx, dy } => Self::Scroll { dx: *dx, dy: *dy },
            PlatformEvent::Text(text) => {
                let mut end = text.len().min(TEXT_MAX);
                while !text.is_char_boundary(end) {
                    end -= 1;
                }
                if end == 0 {
                    return None;
                }
                Self::Text(text[..end].to_owned())
            }
            PlatformEvent::FocusGained => Self::Focus(true),
            PlatformEvent::FocusLost => Self::Focus(false),
            PlatformEvent::GamepadConnected(id) => Self::PadOn(*id),
            PlatformEvent::GamepadDisconnected(id) => Self::PadOff(*id),
            PlatformEvent::GamepadButton { id, button, state } => Self::PadButton {
                id: *id,
                button: *button,
                state: *state,
            },
            // As the input state reads it: out of range is the end, no number is the rest.
            PlatformEvent::GamepadAxis { id, axis, value } => Self::PadAxis {
                id: *id,
                axis: *axis,
                value: if value.is_finite() {
                    value.clamp(-1.0, 1.0)
                } else {
                    0.0
                },
            },
            _ => return None,
        })
    }

    /// The window event the run applies.
    #[must_use]
    pub fn event(&self) -> PlatformEvent {
        match self {
            Self::Key { key, state, repeat } => PlatformEvent::Key {
                key: *key,
                state: *state,
                repeat: *repeat,
            },
            Self::Button { button, state } => PlatformEvent::MouseButton {
                button: *button,
                state: *state,
            },
            Self::Move { x, y } => PlatformEvent::MouseMove { x: *x, y: *y },
            Self::Delta { dx, dy } => PlatformEvent::MouseDelta { dx: *dx, dy: *dy },
            Self::Scroll { dx, dy } => PlatformEvent::Scroll { dx: *dx, dy: *dy },
            Self::Text(text) => PlatformEvent::Text(text.clone()),
            Self::Focus(true) => PlatformEvent::FocusGained,
            Self::Focus(false) => PlatformEvent::FocusLost,
            Self::PadOn(id) => PlatformEvent::GamepadConnected(*id),
            Self::PadOff(id) => PlatformEvent::GamepadDisconnected(*id),
            Self::PadButton { id, button, state } => PlatformEvent::GamepadButton {
                id: *id,
                button: *button,
                state: *state,
            },
            Self::PadAxis { id, axis, value } => PlatformEvent::GamepadAxis {
                id: *id,
                axis: *axis,
                value: *value,
            },
        }
    }

    /// The line the Studio sends (numbers in the shortest exponent form, so a line stays short).
    #[must_use]
    pub fn line(&self) -> String {
        let pressed = |s: &ButtonState| match s {
            ButtonState::Pressed => "down",
            ButtonState::Released => "up",
        };
        match self {
            Self::Key { key, state, repeat } => {
                let how = if *repeat { "repeat" } else { pressed(state) };
                format!("key {} {how}", key_name(*key))
            }
            Self::Button { button, state } => {
                format!("button {} {}", button_name(*button), pressed(state))
            }
            Self::Move { x, y } => format!("move {x:e} {y:e}"),
            Self::Delta { dx, dy } => format!("delta {dx:e} {dy:e}"),
            Self::Scroll { dx, dy } => format!("scroll {dx:e} {dy:e}"),
            Self::Text(text) => format!("text {}", hex(text.as_bytes())),
            Self::Focus(on) => format!("focus {}", if *on { "on" } else { "off" }),
            Self::PadOn(id) => format!("pad {} on", id.0),
            Self::PadOff(id) => format!("pad {} off", id.0),
            Self::PadButton { id, button, state } => {
                let name = named(&PAD_BUTTONS, button);
                format!("pad {} button {name} {}", id.0, pressed(state))
            }
            Self::PadAxis { id, axis, value } => {
                format!("pad {} axis {} {value:e}", id.0, named(&PAD_AXES, axis))
            }
        }
    }

    /// Reads the words of an input line after its first word `kind`; `None` for a line it does
    /// not know, a number that is not finite or is over [`COORD_MAX`], or text that is not hex
    /// of UTF-8 within [`TEXT_MAX`] bytes. The caller checks that no word is left.
    pub(crate) fn parse<'a>(kind: &str, words: &mut impl Iterator<Item = &'a str>) -> Option<Self> {
        Some(match kind {
            "key" => {
                let key = parse_key(words.next()?)?;
                let (state, repeat) = match words.next()? {
                    "down" => (ButtonState::Pressed, false),
                    "up" => (ButtonState::Released, false),
                    "repeat" => (ButtonState::Pressed, true),
                    _ => return None,
                };
                Self::Key { key, state, repeat }
            }
            "button" => {
                let button = parse_button(words.next()?)?;
                let state = match words.next()? {
                    "down" => ButtonState::Pressed,
                    "up" => ButtonState::Released,
                    _ => return None,
                };
                Self::Button { button, state }
            }
            "move" => {
                let (x, y) = pair(words)?;
                Self::Move { x, y }
            }
            "delta" => {
                let (dx, dy) = pair(words)?;
                Self::Delta { dx, dy }
            }
            "scroll" => {
                let (dx, dy) = pair(words)?;
                Self::Scroll { dx, dy }
            }
            "text" => Self::Text(unhex(words.next()?)?),
            "focus" => match words.next()? {
                "on" => Self::Focus(true),
                "off" => Self::Focus(false),
                _ => return None,
            },
            "pad" => parse_pad(words)?,
            _ => return None,
        })
    }
}

fn parse_pad<'a>(words: &mut impl Iterator<Item = &'a str>) -> Option<ViewInput> {
    let id = GamepadId(words.next()?.parse().ok()?);
    Some(match words.next()? {
        "on" => ViewInput::PadOn(id),
        "off" => ViewInput::PadOff(id),
        "button" => {
            let button = by_name(&PAD_BUTTONS, words.next()?)?;
            let state = match words.next()? {
                "down" => ButtonState::Pressed,
                "up" => ButtonState::Released,
                _ => return None,
            };
            ViewInput::PadButton { id, button, state }
        }
        "axis" => {
            let axis = by_name(&PAD_AXES, words.next()?)?;
            // NaN fails the comparison and an infinity is over the range.
            let value = words
                .next()?
                .parse::<f64>()
                .ok()
                .filter(|v| v.abs() <= 1.0)?;
            ViewInput::PadAxis { id, axis, value }
        }
        _ => return None,
    })
}

/// The name of `value` in `names`, which has every value.
fn named<T: PartialEq>(names: &[(T, &'static str)], value: &T) -> &'static str {
    names
        .iter()
        .find(|(v, _)| v == value)
        .map_or("", |(_, n)| n)
}

fn by_name<T: Copy>(names: &[(T, &str)], name: &str) -> Option<T> {
    names.iter().find(|(_, n)| *n == name).map(|(v, _)| *v)
}

fn pair<'a>(words: &mut impl Iterator<Item = &'a str>) -> Option<(f64, f64)> {
    Some((coord(words.next()?)?, coord(words.next()?)?))
}

fn coord(word: &str) -> Option<f64> {
    let v: f64 = word.parse().ok()?;
    // NaN fails the comparison and an infinity is over the cap.
    (v.abs() <= COORD_MAX).then_some(v)
}

fn key_name(key: Key) -> String {
    match key {
        Key::Char(c) if c.is_whitespace() || c.is_control() => format!("U+{:X}", u32::from(c)),
        Key::Char(c) => c.to_string(),
        Key::F(n) => format!("F{n}"),
        Key::Other(code) => format!("#{code}"),
        named => NAMED
            .iter()
            .find(|(k, _)| *k == named)
            .map_or_else(String::new, |(_, n)| (*n).to_owned()),
    }
}

fn parse_key(name: &str) -> Option<Key> {
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        return Some(Key::Char(c));
    }
    if let Some(code) = name.strip_prefix("U+") {
        return char::from_u32(u32::from_str_radix(code, 16).ok()?).map(Key::Char);
    }
    if let Some(code) = name.strip_prefix('#') {
        return code.parse().ok().map(Key::Other);
    }
    if let Some(n) = name.strip_prefix('F').and_then(|n| n.parse::<u8>().ok()) {
        return (1..=24).contains(&n).then_some(Key::F(n));
    }
    NAMED.iter().find(|(_, n)| *n == name).map(|(k, _)| *k)
}

fn button_name(button: MouseButton) -> String {
    match button {
        MouseButton::Other(code) => format!("#{code}"),
        named => BUTTONS
            .iter()
            .find(|(b, _)| *b == named)
            .map_or_else(String::new, |(_, n)| (*n).to_owned()),
    }
}

fn parse_button(name: &str) -> Option<MouseButton> {
    match name.strip_prefix('#') {
        Some(code) => code.parse().ok().map(MouseButton::Other),
        None => BUTTONS.iter().find(|(_, n)| *n == name).map(|(b, _)| *b),
    }
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef"; // fixed: lowercase hex
    bytes
        .iter()
        .flat_map(|b| [DIGITS[usize::from(b >> 4)], DIGITS[usize::from(b & 15)]])
        .map(char::from)
        .collect()
}

fn unhex(word: &str) -> Option<String> {
    let digits = word.as_bytes();
    if digits.is_empty() || !digits.len().is_multiple_of(2) || digits.len() > TEXT_MAX * 2 {
        return None;
    }
    let value = |d: u8| {
        char::from(d)
            .to_digit(16)
            .and_then(|v| u8::try_from(v).ok())
    };
    let bytes = digits
        .chunks_exact(2)
        .map(|pair| Some(value(pair[0])? << 4 | value(pair[1])?))
        .collect::<Option<Vec<u8>>>()?;
    String::from_utf8(bytes).ok()
}

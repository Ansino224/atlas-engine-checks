//! Key chords and sequences: `Ctrl+Shift+P`, `Ctrl+K Ctrl+S`. A chord is modifiers plus one key;
//! characters compare without case (`Shift` is a modifier of the chord), and a host that knows
//! the physical key codes gives a [`CodeMap`] so a chord matches by the key's place on the
//! keyboard first and by the typed character as the fallback.

use std::collections::BTreeMap;
use std::fmt;

use atlas_core::{err, Result};

use crate::errors::CHORD_INVALID;
use crate::input::{Key, KeyEvent, Modifiers};

/// The most chords of one sequence.
pub const MAX_STEPS: usize = 2; // fixed: the design's two-step chords (`Ctrl+K Ctrl+S`)

/// The highest function key named.
const MAX_FUNCTION_KEY: u8 = 24; // fixed: F1 to F24

const MODIFIER_NAMES: [(&str, Modifiers); 4] = [
    ("Ctrl", Modifiers::CTRL),
    ("Alt", Modifiers::ALT),
    ("Shift", Modifiers::SHIFT),
    ("Meta", Modifiers::META),
]; // fixed: canonical modifier order and names

const MODIFIER_ALIASES: [(&str, Modifiers); 8] = [
    ("ctrl", Modifiers::CTRL),
    ("control", Modifiers::CTRL),
    ("alt", Modifiers::ALT),
    ("option", Modifiers::ALT),
    ("shift", Modifiers::SHIFT),
    ("meta", Modifiers::META),
    ("cmd", Modifiers::META),
    ("super", Modifiers::META),
]; // fixed: accepted spellings

const KEY_NAMES: [(&str, Key); 14] = [
    ("Tab", Key::Tab),
    ("Enter", Key::Enter),
    ("Space", Key::Space),
    ("Escape", Key::Escape),
    ("Up", Key::Up),
    ("Down", Key::Down),
    ("Left", Key::Left),
    ("Right", Key::Right),
    ("Home", Key::Home),
    ("End", Key::End),
    ("PageUp", Key::PageUp),
    ("PageDown", Key::PageDown),
    ("Backspace", Key::Backspace),
    ("Delete", Key::Delete),
]; // fixed: named keys; the plus key is `Plus`

/// The place of keys on the keyboard: physical code to the key of the standard layout.
pub type CodeMap = BTreeMap<u32, Key>;

/// Modifiers plus one key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Chord {
    /// The modifiers held.
    pub modifiers: Modifiers,
    /// The key; characters are lower case.
    pub key: Key,
}

fn normalise(key: Key) -> Key {
    match key {
        Key::Char(' ') => Key::Space,
        Key::Char(c) => Key::Char(c.to_lowercase().next().unwrap_or(c)),
        other => other,
    }
}

fn bad(text: &str, reason: &'static str) -> atlas_core::AtlasError {
    err!(CHORD_INVALID, text = text, reason = reason)
}

fn key_from_name(name: &str) -> Option<Key> {
    if let Some((_, k)) = KEY_NAMES.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)) {
        return Some(*k);
    }
    if name.eq_ignore_ascii_case("plus") {
        return Some(Key::Char('+'));
    }
    if let Some(n) = name
        .strip_prefix(['F', 'f'])
        .and_then(|n| n.parse::<u8>().ok())
    {
        return (1..=MAX_FUNCTION_KEY).contains(&n).then_some(Key::F(n));
    }
    let mut chars = name.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if c != '+' && !c.is_whitespace() => Some(normalise(Key::Char(c))),
        _ => None,
    }
}

impl Chord {
    /// Reads one chord.
    ///
    /// # Errors
    /// `ATL-UI-0014` for text that is not a chord.
    pub fn parse(text: &str) -> Result<Self> {
        let mut modifiers = Modifiers::NONE;
        let mut parts: Vec<&str> = text.split('+').collect();
        let key = parts.pop().unwrap_or("");
        for part in parts {
            let (_, m) = MODIFIER_ALIASES
                .iter()
                .find(|(n, _)| n.eq_ignore_ascii_case(part))
                .ok_or_else(|| bad(text, "unknown modifier"))?;
            modifiers = modifiers.with(*m);
        }
        let key = key_from_name(key).ok_or_else(|| bad(text, "unknown key"))?;
        Ok(Self { modifiers, key })
    }

    /// The chord of a key event, resolving the physical code first.
    #[must_use]
    pub fn from_event(event: &KeyEvent, codes: &CodeMap) -> Self {
        let key = if event.code == 0 {
            event.key
        } else {
            codes.get(&event.code).copied().unwrap_or(event.key)
        };
        Self {
            modifiers: event.modifiers,
            key: normalise(key),
        }
    }
}

impl fmt::Display for Chord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (n, m) in MODIFIER_NAMES {
            if self.modifiers.contains(m) {
                write!(f, "{n}+")?;
            }
        }
        match self.key {
            Key::F(n) => write!(f, "F{n}"),
            Key::Char('+') => f.write_str("Plus"),
            Key::Char(c) => write!(f, "{}", c.to_uppercase()),
            k => f.write_str(
                KEY_NAMES
                    .iter()
                    .find(|(_, x)| *x == k)
                    .map_or("", |(n, _)| n),
            ),
        }
    }
}

/// One or two chords pressed one after the other.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Sequence(Vec<Chord>);

impl Sequence {
    /// Reads chords separated by spaces.
    ///
    /// # Errors
    /// `ATL-UI-0014` for an empty text, a bad chord or more than two chords.
    pub fn parse(text: &str) -> Result<Self> {
        let chords = text
            .split_whitespace()
            .map(Chord::parse)
            .collect::<Result<Vec<_>>>()?;
        if chords.is_empty() {
            return Err(bad(text, "no chord"));
        }
        if chords.len() > MAX_STEPS {
            return Err(bad(text, "more than two chords"));
        }
        Ok(Self(chords))
    }

    /// The sequence of one chord.
    #[must_use]
    pub fn single(chord: Chord) -> Self {
        Self(vec![chord])
    }

    /// The chords in order.
    #[must_use]
    pub fn chords(&self) -> &[Chord] {
        &self.0
    }

    /// How many chords.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Never true: a sequence has at least one chord.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Display for Sequence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, c) in self.0.iter().enumerate() {
            if i > 0 {
                f.write_str(" ")?;
            }
            write!(f, "{c}")?;
        }
        Ok(())
    }
}

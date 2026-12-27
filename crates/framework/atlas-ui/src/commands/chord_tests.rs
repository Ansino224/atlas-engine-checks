//! Key chords: text form, aliases, refusals and matching of key events.

use super::chord::{Chord, CodeMap, Sequence};
use crate::errors::CHORD_INVALID;
use crate::input::{Key, KeyEvent, Modifiers};

#[test]
fn chords_print_in_canonical_order_and_read_back() {
    for (text, canon) in [
        ("Ctrl+Shift+P", "Ctrl+Shift+P"),
        ("shift+ctrl+p", "Ctrl+Shift+P"),
        ("Alt+Enter", "Alt+Enter"),
        ("Cmd+S", "Meta+S"),
        ("Ctrl+Plus", "Ctrl+Plus"),
        ("F12", "F12"),
        ("Ctrl+Space", "Ctrl+Space"),
        ("Escape", "Escape"),
        ("Ctrl+/", "Ctrl+/"),
        ("Ctrl+Alt+Shift+Meta+Delete", "Ctrl+Alt+Shift+Meta+Delete"),
    ] {
        let chord = Chord::parse(text).unwrap();
        assert_eq!(chord.to_string(), canon, "{text}");
        assert_eq!(Chord::parse(canon).unwrap(), chord);
    }
}

#[test]
fn sequences_hold_one_or_two_chords() {
    let s = Sequence::parse("Ctrl+K  Ctrl+S").unwrap();
    assert_eq!(s.len(), 2);
    assert_eq!(s.to_string(), "Ctrl+K Ctrl+S");
    assert_eq!(Sequence::parse("Ctrl+P").unwrap().len(), 1);
}

#[test]
fn bad_chords_are_refused_with_the_coded_error() {
    for text in [
        "",
        "Ctrl+",
        "Ctrl+Shift",
        "Hyper+P",
        "Ctrl+PP",
        "F99",
        "Ctrl+K Ctrl+S Ctrl+D",
        "+",
    ] {
        let err = Sequence::parse(text).unwrap_err();
        assert_eq!(err.code(), CHORD_INVALID.code, "{text:?}");
    }
}

fn event(key: Key, mods: Modifiers, code: u32) -> KeyEvent {
    let mut e = KeyEvent::press(key).modifiers(mods);
    e.code = code;
    e
}

#[test]
fn an_event_matches_by_character_ignoring_case() {
    let codes = CodeMap::new();
    let want = Chord::parse("Ctrl+Shift+P").unwrap();
    let mods = Modifiers::CTRL.with(Modifiers::SHIFT);
    assert_eq!(
        Chord::from_event(&event(Key::Char('P'), mods, 0), &codes),
        want
    );
    assert_eq!(
        Chord::from_event(&event(Key::Char('p'), mods, 0), &codes),
        want
    );
    assert_ne!(
        Chord::from_event(&event(Key::Char('p'), Modifiers::CTRL, 0), &codes),
        want
    );
}

#[test]
fn the_physical_code_wins_over_the_layout_character() {
    let mut codes = CodeMap::new();
    codes.insert(30, Key::Char('a'));
    let want = Chord::parse("Ctrl+A").unwrap();
    // A layout where the same physical key types another character.
    assert_eq!(
        Chord::from_event(&event(Key::Char('q'), Modifiers::CTRL, 30), &codes),
        want
    );
    // An unknown code falls back to the character.
    assert_eq!(
        Chord::from_event(&event(Key::Char('a'), Modifiers::CTRL, 99), &codes),
        want
    );
}

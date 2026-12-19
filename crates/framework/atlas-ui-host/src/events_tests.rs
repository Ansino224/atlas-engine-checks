//! Every platform event with the expected UI event, at scale 1.0 and 2.0.

#![expect(
    clippy::float_cmp,
    reason = "the expected numbers are exact products of small values"
)]

use atlas_platform::{ButtonState, GamepadId, Key as PKey, MouseButton, PlatformEvent};
use atlas_ui::input::{Button, InputEvent, Key, Modifiers, PointerEvent, PointerKind};

use crate::events::{EventMapper, Mapped, WHEEL_LINE_PX};

fn input(m: &mut EventMapper, e: &PlatformEvent) -> InputEvent {
    match m.map(e) {
        Mapped::Input(i) => i,
        other => panic!("expected an input event for {e:?}, got {other:?}"),
    }
}

fn pointer(m: &mut EventMapper, e: &PlatformEvent) -> PointerEvent {
    match input(m, e) {
        InputEvent::Pointer(p) => p,
        other => panic!("expected a pointer event, got {other:?}"),
    }
}

#[test]
fn a_cursor_move_is_physical_over_scale_in_logical_pixels() {
    for (scale, want) in [(1.0, [30.0, 20.0]), (2.0, [15.0, 10.0])] {
        let mut m = EventMapper::new(scale);
        let p = pointer(&mut m, &PlatformEvent::MouseMove { x: 30.0, y: 20.0 });
        assert_eq!(p.kind, PointerKind::Move);
        assert_eq!(p.position, want, "scale {scale}");
        assert_eq!(m.position(), want);
    }
}

#[test]
fn buttons_go_down_and_up_at_the_last_position_with_the_time_of_the_clock() {
    let mut m = EventMapper::new(2.0);
    pointer(&mut m, &PlatformEvent::MouseMove { x: 40.0, y: 60.0 });
    m.set_time(7);
    for (button, want) in [
        (MouseButton::Left, Button::Left),
        (MouseButton::Right, Button::Right),
        (MouseButton::Middle, Button::Middle),
        (MouseButton::Back, Button::Other(3)),
        (MouseButton::Forward, Button::Other(4)),
        (MouseButton::Other(9), Button::Other(9)),
    ] {
        let down = pointer(
            &mut m,
            &PlatformEvent::MouseButton {
                button,
                state: ButtonState::Pressed,
            },
        );
        assert_eq!(
            (down.kind, down.button, down.position, down.time_ms),
            (PointerKind::Down, Some(want), [20.0, 30.0], 7)
        );
        let up = pointer(
            &mut m,
            &PlatformEvent::MouseButton {
                button,
                state: ButtonState::Released,
            },
        );
        assert_eq!((up.kind, up.button), (PointerKind::Up, Some(want)));
    }
}

#[test]
fn a_wheel_line_is_forty_logical_pixels_and_scrolling_down_moves_the_offset_up() {
    assert_eq!(WHEEL_LINE_PX, 40.0);
    for scale in [1.0, 2.0] {
        let mut m = EventMapper::new(scale);
        // The platform reports a line down as a negative y; the content offset grows.
        let p = pointer(&mut m, &PlatformEvent::Scroll { dx: 0.0, dy: -1.0 });
        assert_eq!((p.kind, p.wheel), (PointerKind::Wheel, [0.0, 40.0]));
        let p = pointer(&mut m, &PlatformEvent::Scroll { dx: 2.0, dy: 0.5 });
        assert_eq!(
            p.wheel,
            [-80.0, -20.0],
            "the line size does not depend on the scale"
        );
    }
}

#[test]
fn modifier_keys_set_the_modifiers_of_the_next_events_and_make_none_themselves() {
    let mut m = EventMapper::new(1.0);
    for key in [PKey::Shift, PKey::Control, PKey::Alt, PKey::Super] {
        let e = PlatformEvent::Key {
            key,
            state: ButtonState::Pressed,
            repeat: false,
        };
        assert_eq!(m.map(&e), Mapped::Ignored, "{key:?}");
    }
    let InputEvent::Key(k) = input(
        &mut m,
        &PlatformEvent::Key {
            key: PKey::Tab,
            state: ButtonState::Pressed,
            repeat: true,
        },
    ) else {
        panic!("a key event")
    };
    let all = Modifiers::SHIFT
        .with(Modifiers::CTRL)
        .with(Modifiers::ALT)
        .with(Modifiers::META);
    assert_eq!(
        (k.key, k.modifiers, k.pressed, k.repeat),
        (Key::Tab, all, true, true)
    );
    m.map(&PlatformEvent::Key {
        key: PKey::Shift,
        state: ButtonState::Released,
        repeat: false,
    });
    let p = pointer(&mut m, &PlatformEvent::MouseMove { x: 1.0, y: 1.0 });
    assert!(!p.modifiers.contains(Modifiers::SHIFT) && p.modifiers.contains(Modifiers::CTRL));
}

#[test]
fn every_named_key_maps_and_letters_are_lower_case() {
    let mut m = EventMapper::new(1.0);
    let table = [
        (PKey::Char('A'), Key::Char('a')),
        (PKey::Char('7'), Key::Char('7')),
        (PKey::Space, Key::Space),
        (PKey::Enter, Key::Enter),
        (PKey::Escape, Key::Escape),
        (PKey::Tab, Key::Tab),
        (PKey::Backspace, Key::Backspace),
        (PKey::Delete, Key::Delete),
        (PKey::Home, Key::Home),
        (PKey::End, Key::End),
        (PKey::PageUp, Key::PageUp),
        (PKey::PageDown, Key::PageDown),
        (PKey::Left, Key::Left),
        (PKey::Right, Key::Right),
        (PKey::Up, Key::Up),
        (PKey::Down, Key::Down),
        (PKey::F(5), Key::F(5)),
    ];
    for (from, want) in table {
        for (state, pressed) in [(ButtonState::Pressed, true), (ButtonState::Released, false)] {
            let e = PlatformEvent::Key {
                key: from,
                state,
                repeat: false,
            };
            let InputEvent::Key(k) = input(&mut m, &e) else {
                panic!("a key event")
            };
            assert_eq!((k.key, k.pressed), (want, pressed), "{from:?}");
        }
    }
    for dropped in [PKey::Insert, PKey::Other(99)] {
        let e = PlatformEvent::Key {
            key: dropped,
            state: ButtonState::Pressed,
            repeat: false,
        };
        assert_eq!(m.map(&e), Mapped::Ignored);
    }
}

#[test]
fn text_passes_through_and_control_characters_do_not() {
    let mut m = EventMapper::new(1.0);
    assert_eq!(
        input(&mut m, &PlatformEvent::Text("ab".into())),
        InputEvent::Text("ab".into())
    );
    for control in ["\t", "\r", "\u{8}", ""] {
        assert_eq!(m.map(&PlatformEvent::Text(control.into())), Mapped::Ignored);
    }
}

#[test]
fn focus_lost_cancels_the_pointer_and_clears_the_modifiers() {
    let mut m = EventMapper::new(1.0);
    m.map(&PlatformEvent::Key {
        key: PKey::Control,
        state: ButtonState::Pressed,
        repeat: false,
    });
    let p = pointer(&mut m, &PlatformEvent::FocusLost);
    assert_eq!(p.kind, PointerKind::Cancel);
    let p = pointer(&mut m, &PlatformEvent::MouseMove { x: 0.0, y: 0.0 });
    assert_eq!(p.modifiers, Modifiers::NONE);
    assert_eq!(m.map(&PlatformEvent::FocusGained), Mapped::Ignored);
}

#[test]
fn window_facts_are_reported_and_the_scale_applies_to_what_follows() {
    let mut m = EventMapper::new(1.0);
    assert_eq!(
        m.map(&PlatformEvent::Resized {
            width: 640,
            height: 480
        }),
        Mapped::Resized {
            width: 640,
            height: 480
        }
    );
    assert_eq!(m.map(&PlatformEvent::ScaleChanged(2.0)), Mapped::Scale(2.0));
    let p = pointer(&mut m, &PlatformEvent::MouseMove { x: 10.0, y: 10.0 });
    assert_eq!(p.position, [5.0, 5.0]);
    assert_eq!(m.map(&PlatformEvent::CloseRequested), Mapped::Close);
}

#[test]
fn a_scale_that_is_not_a_positive_number_is_refused_and_changes_nothing() {
    let mut m = EventMapper::new(2.0);
    for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert_eq!(m.map(&PlatformEvent::ScaleChanged(bad)), Mapped::Ignored);
    }
    assert_eq!(m.scale(), 2.0);
    for bad in [f64::NAN, f64::INFINITY] {
        assert_eq!(
            m.map(&PlatformEvent::MouseMove { x: bad, y: 0.0 }),
            Mapped::Ignored
        );
    }
}

#[test]
fn raw_deltas_and_controllers_are_not_interface_events() {
    let mut m = EventMapper::new(1.0);
    for e in [
        PlatformEvent::MouseDelta { dx: 1.0, dy: 1.0 },
        PlatformEvent::GamepadConnected(GamepadId(1)),
        PlatformEvent::GamepadDisconnected(GamepadId(1)),
    ] {
        assert_eq!(m.map(&e), Mapped::Ignored, "{e:?}");
    }
}

#[test]
fn the_decimal_marks_minus_and_keypad_digits_arrive_as_characters_by_their_place() {
    let mut m = EventMapper::new(1.0);
    let table = [
        ("Period", '.'),
        ("Comma", ','),
        ("Minus", '-'),
        ("Slash", '/'),
        ("NumpadDecimal", '.'),
        ("NumpadComma", ','),
        ("NumpadSubtract", '-'),
        ("NumpadAdd", '+'),
        ("Numpad0", '0'),
        ("Numpad5", '5'),
        ("Numpad9", '9'),
    ];
    for (name, want) in table {
        let e = PlatformEvent::Key {
            key: PKey::named(name),
            state: ButtonState::Pressed,
            repeat: false,
        };
        let InputEvent::Key(k) = input(&mut m, &e) else {
            panic!("a key event for {name}")
        };
        assert_eq!(k.key, Key::Char(want), "{name}");
    }
    // Other unnamed keys are still not interface keys.
    let e = PlatformEvent::Key {
        key: PKey::named("AudioVolumeUp"),
        state: ButtonState::Pressed,
        repeat: false,
    };
    assert_eq!(m.map(&e), Mapped::Ignored);
}

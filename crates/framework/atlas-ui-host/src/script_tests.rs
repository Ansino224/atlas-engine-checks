//! Interaction scripts become platform events (the screenshot command line uses them).

use atlas_platform::{ButtonState, Key, MouseButton, PlatformEvent};

use crate::script::{frames, ScriptFrame};

fn run(text: &str, scale: f64) -> Vec<ScriptFrame> {
    frames(text, scale).unwrap()
}

#[test]
fn a_move_and_a_click_are_physical_events_one_frame_per_statement() {
    let f = run("move 100 40; down left; up left", 2.0);
    assert_eq!(f.len(), 3);
    assert_eq!(
        f[0].events,
        [PlatformEvent::MouseMove { x: 200.0, y: 80.0 }]
    );
    assert_eq!(
        f[1].events,
        [PlatformEvent::MouseButton {
            button: MouseButton::Left,
            state: ButtonState::Pressed
        }]
    );
    assert_eq!(
        f[2].events,
        [PlatformEvent::MouseButton {
            button: MouseButton::Left,
            state: ButtonState::Released
        }]
    );
}

#[test]
fn a_wheel_is_in_lines_with_the_platform_sign() {
    let f = run("wheel 0 80", 1.0);
    assert_eq!(f[0].events, [PlatformEvent::Scroll { dx: 0.0, dy: -2.0 }]);
}

#[test]
fn a_key_with_modifiers_presses_them_around_the_key() {
    let f = run("key ctrl+t", 1.0);
    let key = |key, state| PlatformEvent::Key {
        key,
        state,
        repeat: false,
    };
    assert_eq!(
        f[0].events,
        [
            key(Key::Control, ButtonState::Pressed),
            key(Key::Char('T'), ButtonState::Pressed),
            key(Key::Char('T'), ButtonState::Released),
            key(Key::Control, ButtonState::Released),
        ]
    );
}

#[test]
fn a_wait_advances_the_clock_without_events() {
    let f = run("wait 600", 1.0);
    assert_eq!((f[0].events.len(), f[0].wait_ms), (0, 600));
}

#[test]
fn text_and_cancel_map_and_names_are_refused() {
    let f = run("text hi; cancel", 1.0);
    assert_eq!(f[0].events, [PlatformEvent::Text("hi".into())]);
    assert_eq!(f[1].events, [PlatformEvent::FocusLost]);
    assert!(frames("focus a", 1.0).is_err());
    assert!(frames("jump", 1.0).is_err());
}

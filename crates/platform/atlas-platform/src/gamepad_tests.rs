//! Gamepads in the raw input state: connection, button edges, axes, focus and disconnection.

use crate::{ButtonState, GamepadAxis, GamepadButton, GamepadId, InputState, Key, PlatformEvent};

const PAD: GamepadId = GamepadId(1);
const OTHER: GamepadId = GamepadId(2);

fn connect(id: GamepadId) -> PlatformEvent {
    PlatformEvent::GamepadConnected(id)
}

fn button(id: GamepadId, button: GamepadButton, state: ButtonState) -> PlatformEvent {
    PlatformEvent::GamepadButton { id, button, state }
}

fn axis(id: GamepadId, axis: GamepadAxis, value: f64) -> PlatformEvent {
    PlatformEvent::GamepadAxis { id, axis, value }
}

fn frame(state: &mut InputState, events: &[PlatformEvent]) {
    state.begin_frame();
    for event in events {
        state.apply(event);
    }
}

#[test]
fn a_connected_pad_is_listed_until_it_is_disconnected_and_the_frame_after() {
    let mut s = InputState::default();
    frame(&mut s, &[connect(PAD), connect(OTHER)]);
    assert_eq!(s.gamepads(), [PAD, OTHER], "in id order");
    assert!(s.gamepad_connected(PAD));
    frame(&mut s, &[PlatformEvent::GamepadDisconnected(PAD)]);
    assert_eq!(s.gamepads(), [OTHER]);
    assert!(!s.gamepad_connected(PAD));
    frame(&mut s, &[]);
    assert_eq!(s.gamepads(), [OTHER]);
}

#[test]
fn button_edges_last_one_frame_and_a_repeated_press_is_not_a_new_press() {
    let mut s = InputState::default();
    frame(
        &mut s,
        &[
            connect(PAD),
            button(PAD, GamepadButton::South, ButtonState::Pressed),
        ],
    );
    assert!(s.gamepad_button_down(PAD, GamepadButton::South));
    assert!(s.gamepad_button_just_pressed(PAD, GamepadButton::South));
    frame(
        &mut s,
        &[button(PAD, GamepadButton::South, ButtonState::Pressed)],
    );
    assert!(s.gamepad_button_down(PAD, GamepadButton::South));
    assert!(
        !s.gamepad_button_just_pressed(PAD, GamepadButton::South),
        "already down"
    );
    frame(
        &mut s,
        &[button(PAD, GamepadButton::South, ButtonState::Released)],
    );
    assert!(!s.gamepad_button_down(PAD, GamepadButton::South));
    assert!(s.gamepad_button_just_released(PAD, GamepadButton::South));
    frame(&mut s, &[]);
    assert!(!s.gamepad_button_just_released(PAD, GamepadButton::South));
    frame(
        &mut s,
        &[button(PAD, GamepadButton::East, ButtonState::Released)],
    );
    assert!(
        !s.gamepad_button_just_released(PAD, GamepadButton::East),
        "it was not down"
    );
}

#[test]
fn axes_keep_their_last_value_and_are_made_safe() {
    let mut s = InputState::default();
    frame(&mut s, &[connect(PAD), axis(PAD, GamepadAxis::LeftX, 0.5)]);
    assert!((s.gamepad_axis(PAD, GamepadAxis::LeftX) - 0.5).abs() < f64::EPSILON);
    frame(&mut s, &[]);
    assert!(
        (s.gamepad_axis(PAD, GamepadAxis::LeftX) - 0.5).abs() < f64::EPSILON,
        "a held stick stays"
    );
    frame(
        &mut s,
        &[
            axis(PAD, GamepadAxis::LeftX, 7.0),
            axis(PAD, GamepadAxis::LeftY, -3.0),
        ],
    );
    assert!(
        (s.gamepad_axis(PAD, GamepadAxis::LeftX) - 1.0).abs() < f64::EPSILON,
        "clamped"
    );
    assert!((s.gamepad_axis(PAD, GamepadAxis::LeftY) + 1.0).abs() < f64::EPSILON);
    frame(
        &mut s,
        &[
            axis(PAD, GamepadAxis::RightX, f64::NAN),
            axis(PAD, GamepadAxis::RightY, f64::INFINITY),
        ],
    );
    assert!(
        s.gamepad_axis(PAD, GamepadAxis::RightX).abs() < f64::EPSILON,
        "NaN is no push"
    );
    assert!(
        s.gamepad_axis(PAD, GamepadAxis::RightY).abs() < f64::EPSILON,
        "infinity is no push"
    );
    assert!(
        s.gamepad_axis(GamepadId(9), GamepadAxis::LeftX).abs() < f64::EPSILON,
        "no such pad"
    );
}

#[test]
fn pads_are_independent() {
    let mut s = InputState::default();
    frame(
        &mut s,
        &[
            connect(PAD),
            connect(OTHER),
            button(PAD, GamepadButton::North, ButtonState::Pressed),
            axis(OTHER, GamepadAxis::LeftTrigger, 0.75),
        ],
    );
    assert!(s.gamepad_button_down(PAD, GamepadButton::North));
    assert!(!s.gamepad_button_down(OTHER, GamepadButton::North));
    assert!(s.gamepad_axis(PAD, GamepadAxis::LeftTrigger).abs() < f64::EPSILON);
    assert!((s.gamepad_axis(OTHER, GamepadAxis::LeftTrigger) - 0.75).abs() < f64::EPSILON);
}

#[test]
fn an_event_from_a_pad_that_was_never_announced_registers_it() {
    let mut s = InputState::default();
    frame(
        &mut s,
        &[button(PAD, GamepadButton::Start, ButtonState::Pressed)],
    );
    assert_eq!(s.gamepads(), [PAD]);
    assert!(s.gamepad_button_just_pressed(PAD, GamepadButton::Start));
    frame(&mut s, &[axis(OTHER, GamepadAxis::RightX, 0.2)]);
    assert_eq!(s.gamepads(), [PAD, OTHER]);
}

#[test]
fn disconnecting_releases_what_was_held_and_centres_the_sticks() {
    let mut s = InputState::default();
    frame(
        &mut s,
        &[
            connect(PAD),
            button(PAD, GamepadButton::South, ButtonState::Pressed),
            axis(PAD, GamepadAxis::LeftX, 1.0),
        ],
    );
    frame(&mut s, &[PlatformEvent::GamepadDisconnected(PAD)]);
    assert!(!s.gamepad_button_down(PAD, GamepadButton::South));
    assert!(
        s.gamepad_button_just_released(PAD, GamepadButton::South),
        "consumers see the release"
    );
    assert!(s.gamepad_axis(PAD, GamepadAxis::LeftX).abs() < f64::EPSILON);
    frame(&mut s, &[]);
    assert!(!s.gamepad_button_just_released(PAD, GamepadButton::South));
    assert!(s.gamepads().is_empty());
    // It can come back.
    frame(&mut s, &[connect(PAD)]);
    assert_eq!(s.gamepads(), [PAD]);
    assert!(!s.gamepad_button_down(PAD, GamepadButton::South));
}

#[test]
fn losing_focus_releases_pad_buttons_like_keys_but_not_the_axes() {
    let mut s = InputState::default();
    frame(
        &mut s,
        &[
            connect(PAD),
            button(PAD, GamepadButton::LeftBumper, ButtonState::Pressed),
            axis(PAD, GamepadAxis::LeftY, 0.8),
            PlatformEvent::Key {
                key: Key::Space,
                state: ButtonState::Pressed,
                repeat: false,
            },
        ],
    );
    frame(&mut s, &[PlatformEvent::FocusLost]);
    assert!(!s.gamepad_button_down(PAD, GamepadButton::LeftBumper));
    assert!(s.gamepad_button_just_released(PAD, GamepadButton::LeftBumper));
    assert!(s.gamepad_connected(PAD), "the pad is still there");
    assert!(
        (s.gamepad_axis(PAD, GamepadAxis::LeftY) - 0.8).abs() < f64::EPSILON,
        "axes are absolute readings"
    );
    assert!(!s.key_down(Key::Space));
}

#[test]
fn a_pad_that_is_unplugged_and_plugged_in_again_inside_one_frame_stays_connected() {
    let mut s = InputState::default();
    frame(&mut s, &[connect(PAD)]);
    frame(
        &mut s,
        &[PlatformEvent::GamepadDisconnected(PAD), connect(PAD)],
    );
    assert!(s.gamepad_connected(PAD));
    assert_eq!(s.gamepads(), [PAD]);
    frame(&mut s, &[]);
    assert!(
        s.gamepad_connected(PAD),
        "it is not dropped at the next frame"
    );
    assert!(s.gamepads_lost().is_empty(), "nobody has to pause");
}

#[test]
fn an_event_from_a_pad_that_was_dropped_registers_it_again_with_a_clean_state() {
    let mut s = InputState::default();
    frame(
        &mut s,
        &[
            connect(PAD),
            button(PAD, GamepadButton::South, ButtonState::Pressed),
        ],
    );
    frame(&mut s, &[PlatformEvent::GamepadDisconnected(PAD)]);
    frame(&mut s, &[]); // the pad is dropped here
    frame(
        &mut s,
        &[button(PAD, GamepadButton::North, ButtonState::Pressed)],
    );
    assert_eq!(s.gamepads(), [PAD]);
    assert!(s.gamepad_button_down(PAD, GamepadButton::North));
    assert!(
        !s.gamepad_button_down(PAD, GamepadButton::South),
        "what it held before is gone"
    );
}

#[test]
fn an_unplugged_pad_releases_its_buttons() {
    let mut s = InputState::default();
    let held = [
        connect(PAD),
        connect(OTHER),
        button(PAD, GamepadButton::South, ButtonState::Pressed),
        button(OTHER, GamepadButton::South, ButtonState::Pressed),
        axis(PAD, GamepadAxis::LeftX, -1.0),
        axis(PAD, GamepadAxis::RightTrigger, 1.0),
        axis(OTHER, GamepadAxis::LeftX, 0.5),
    ];
    frame(&mut s, &held);
    assert!(s.gamepads_lost().is_empty());
    frame(&mut s, &[PlatformEvent::GamepadDisconnected(PAD)]);
    assert!(!s.gamepad_button_down(PAD, GamepadButton::South));
    assert!(s.gamepad_button_just_released(PAD, GamepadButton::South));
    for at_rest in [GamepadAxis::LeftX, GamepadAxis::RightTrigger] {
        assert!(s.gamepad_axis(PAD, at_rest).abs() < f64::EPSILON);
    }
    assert_eq!(s.gamepads_lost(), [PAD], "in the same frame");
    // The other one still holds what it held.
    assert!(s.gamepad_button_down(OTHER, GamepadButton::South));
    assert!((s.gamepad_axis(OTHER, GamepadAxis::LeftX) - 0.5).abs() < f64::EPSILON);
    frame(&mut s, &[]);
    assert!(s.gamepads_lost().is_empty(), "said once");
}

#[test]
fn a_pad_unplugged_while_the_window_has_no_focus_holds_nothing_after() {
    let mut s = InputState::default();
    frame(
        &mut s,
        &[
            connect(PAD),
            button(PAD, GamepadButton::East, ButtonState::Pressed),
            axis(PAD, GamepadAxis::LeftY, 1.0),
        ],
    );
    frame(&mut s, &[PlatformEvent::FocusLost]);
    frame(&mut s, &[PlatformEvent::GamepadDisconnected(PAD)]);
    assert_eq!(s.gamepads_lost(), [PAD]);
    assert!(s.gamepad_axis(PAD, GamepadAxis::LeftY).abs() < f64::EPSILON);
    frame(&mut s, &[PlatformEvent::FocusGained]);
    assert!(s.gamepads().is_empty());
    frame(&mut s, &[connect(PAD)]);
    assert!(!s.gamepad_button_down(PAD, GamepadButton::East));
    assert!(s.gamepad_axis(PAD, GamepadAxis::LeftY).abs() < f64::EPSILON);
}

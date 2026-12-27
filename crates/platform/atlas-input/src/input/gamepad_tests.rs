//! Gamepad bindings: buttons, axes with dead zones and scale, pairs, several pads, disconnection.

use atlas_platform::{
    ButtonState, GamepadAxis, GamepadButton, GamepadId, InputState, Key, PlatformEvent,
};

use super::{Input, InputBuilder};
use crate::{ActionMap, Binding};

const PAD: GamepadId = GamepadId(1);
const OTHER: GamepadId = GamepadId(2);

struct Rig {
    raw: InputState,
    input: Input,
}

impl Rig {
    fn new(map: ActionMap) -> Self {
        let mut input = InputBuilder::new()
            .context("play", map, false)
            .build()
            .unwrap();
        input.activate("play").unwrap();
        Self {
            raw: InputState::default(),
            input,
        }
    }

    fn frame(&mut self, events: &[PlatformEvent]) {
        self.raw.begin_frame();
        for event in events {
            self.raw.apply(event);
        }
        self.input.update(&self.raw);
    }

    fn value(&self, name: &str) -> f64 {
        self.input.value(self.input.id(name).unwrap())
    }

    fn down(&self, name: &str) -> bool {
        self.input.down(self.input.id(name).unwrap())
    }
}

fn press(id: GamepadId, button: GamepadButton) -> PlatformEvent {
    PlatformEvent::GamepadButton {
        id,
        button,
        state: ButtonState::Pressed,
    }
}

fn release(id: GamepadId, button: GamepadButton) -> PlatformEvent {
    PlatformEvent::GamepadButton {
        id,
        button,
        state: ButtonState::Released,
    }
}

fn stick(id: GamepadId, axis: GamepadAxis, value: f64) -> PlatformEvent {
    PlatformEvent::GamepadAxis { id, axis, value }
}

#[test]
fn a_pad_button_drives_an_action_with_the_usual_edges() {
    let map = ActionMap::new().bind("jump", Binding::GamepadButton(GamepadButton::South));
    let mut rig = Rig::new(map);
    let jump = rig.input.id("jump").unwrap();
    rig.frame(&[PlatformEvent::GamepadConnected(PAD)]);
    assert!(!rig.down("jump"));
    rig.frame(&[press(PAD, GamepadButton::South)]);
    assert!(rig.input.down(jump) && rig.input.just_pressed(jump));
    rig.frame(&[]);
    assert!(rig.input.down(jump) && !rig.input.just_pressed(jump));
    rig.frame(&[release(PAD, GamepadButton::South)]);
    assert!(!rig.input.down(jump) && rig.input.just_released(jump));
}

#[test]
fn the_fixed_step_sees_a_pad_press_once_even_when_the_frame_ran_no_tick() {
    let map = ActionMap::new().bind("jump", Binding::GamepadButton(GamepadButton::South));
    let mut rig = Rig::new(map);
    let jump = rig.input.id("jump").unwrap();
    rig.frame(&[press(PAD, GamepadButton::South)]);
    rig.frame(&[]); // two frames and no fixed tick yet
    rig.input.begin_fixed_tick();
    assert!(
        rig.input.fixed_just_pressed(jump),
        "the first tick after the press sees it"
    );
    rig.input.begin_fixed_tick();
    assert!(
        !rig.input.fixed_just_pressed(jump),
        "and no other tick does"
    );
}

#[test]
fn an_axis_gives_its_value_scaled_with_the_dead_zone_applied() {
    let map = ActionMap::new()
        .bind(
            "move_x",
            Binding::GamepadAxis {
                axis: GamepadAxis::LeftX,
                scale: 1.0,
            },
        )
        .deadzone("move_x", 0.2)
        .bind(
            "look_y",
            Binding::GamepadAxis {
                axis: GamepadAxis::RightY,
                scale: -2.0,
            },
        );
    let mut rig = Rig::new(map);
    rig.frame(&[
        stick(PAD, GamepadAxis::LeftX, 0.1),
        stick(PAD, GamepadAxis::RightY, 0.25),
    ]);
    assert!(rig.value("move_x").abs() < 1e-12, "inside the dead zone");
    assert!(
        (rig.value("look_y") + 0.5).abs() < 1e-12,
        "scaled and inverted"
    );
    rig.frame(&[stick(PAD, GamepadAxis::LeftX, 0.6)]);
    assert!(
        (rig.value("move_x") - 0.5).abs() < 1e-12,
        "(0.6 - 0.2) / 0.8"
    );
    rig.frame(&[stick(PAD, GamepadAxis::LeftX, 1.0)]);
    assert!((rig.value("move_x") - 1.0).abs() < 1e-12);
}

#[test]
fn an_axis_counts_as_down_from_its_threshold_like_a_button() {
    let map = ActionMap::new()
        .bind(
            "aim",
            Binding::GamepadAxis {
                axis: GamepadAxis::LeftTrigger,
                scale: 1.0,
            },
        )
        .threshold("aim", 0.6);
    let mut rig = Rig::new(map);
    rig.frame(&[stick(PAD, GamepadAxis::LeftTrigger, 0.5)]);
    assert!(!rig.down("aim"));
    rig.frame(&[stick(PAD, GamepadAxis::LeftTrigger, 0.7)]);
    assert!(rig.down("aim"));
}

#[test]
fn two_buttons_make_an_axis() {
    let map = ActionMap::new().bind(
        "move_x",
        Binding::GamepadButtonPair {
            negative: GamepadButton::DPadLeft,
            positive: GamepadButton::DPadRight,
        },
    );
    let mut rig = Rig::new(map);
    rig.frame(&[press(PAD, GamepadButton::DPadLeft)]);
    assert!((rig.value("move_x") + 1.0).abs() < f64::EPSILON);
    rig.frame(&[press(PAD, GamepadButton::DPadRight)]);
    assert!(rig.value("move_x").abs() < f64::EPSILON, "both cancel");
    rig.frame(&[release(PAD, GamepadButton::DPadLeft)]);
    assert!((rig.value("move_x") - 1.0).abs() < f64::EPSILON);
}

#[test]
fn with_two_pads_the_strongest_push_decides_and_releasing_one_does_not_release_the_action() {
    let map = ActionMap::new()
        .bind("fire", Binding::GamepadButton(GamepadButton::West))
        .bind(
            "move_x",
            Binding::GamepadAxis {
                axis: GamepadAxis::LeftX,
                scale: 1.0,
            },
        );
    let mut rig = Rig::new(map);
    rig.frame(&[
        press(PAD, GamepadButton::West),
        press(OTHER, GamepadButton::West),
        stick(PAD, GamepadAxis::LeftX, 0.3),
        stick(OTHER, GamepadAxis::LeftX, -0.8),
    ]);
    assert!(
        (rig.value("move_x") + 0.8).abs() < 1e-12,
        "the stronger push, with its sign"
    );
    rig.frame(&[release(PAD, GamepadButton::West)]);
    assert!(rig.down("fire"), "the other pad still holds it");
    rig.frame(&[release(OTHER, GamepadButton::West)]);
    assert!(!rig.down("fire"));
}

#[test]
fn a_half_axis_reads_only_its_side_from_the_pad_pushed_furthest_that_way() {
    let half = |positive| Binding::GamepadHalfAxis {
        axis: GamepadAxis::LeftY,
        positive,
        scale: 2.0,
    };
    let map = ActionMap::new()
        .bind("up", half(true))
        .bind("down", half(false))
        .deadzone("up", 0.2);
    let mut rig = Rig::new(map);
    rig.frame(&[stick(PAD, GamepadAxis::LeftY, 0.6)]);
    assert!(
        (rig.value("up") - 1.25).abs() < 1e-12,
        "scaled, then (1.2 - 0.2) / 0.8"
    );
    assert!(rig.value("down").abs() < f64::EPSILON && !rig.down("down"));
    rig.frame(&[stick(PAD, GamepadAxis::LeftY, -0.3)]);
    assert!(rig.value("up").abs() < f64::EPSILON && !rig.down("up"));
    assert!((rig.value("down") - 0.6).abs() < 1e-12 && rig.down("down"));
    rig.frame(&[
        stick(PAD, GamepadAxis::LeftY, 0.2),
        stick(OTHER, GamepadAxis::LeftY, -0.9),
    ]);
    assert!(
        (rig.value("down") - 1.8).abs() < 1e-12,
        "the other pad pushes down further"
    );
    assert!(
        rig.value("up") > 0.0 && rig.value("up") < 0.5,
        "and the first pad's small push up still reads up"
    );
}

#[test]
fn disconnecting_a_pad_releases_its_actions_and_centres_its_sticks() {
    let map = ActionMap::new()
        .bind("fire", Binding::GamepadButton(GamepadButton::West))
        .bind(
            "move_x",
            Binding::GamepadAxis {
                axis: GamepadAxis::LeftX,
                scale: 1.0,
            },
        );
    let mut rig = Rig::new(map);
    let fire = rig.input.id("fire").unwrap();
    rig.frame(&[
        press(PAD, GamepadButton::West),
        stick(PAD, GamepadAxis::LeftX, 1.0),
    ]);
    assert!(rig.down("fire"));
    rig.frame(&[PlatformEvent::GamepadDisconnected(PAD)]);
    assert!(!rig.down("fire") && rig.input.just_released(fire));
    assert!(rig.value("move_x").abs() < f64::EPSILON);
}

#[test]
fn keyboard_and_pad_bindings_share_an_action() {
    let map = ActionMap::new()
        .bind("jump", Binding::Key(Key::Space))
        .bind("jump", Binding::GamepadButton(GamepadButton::South));
    let mut rig = Rig::new(map);
    rig.frame(&[
        PlatformEvent::Key {
            key: Key::Space,
            state: ButtonState::Pressed,
            repeat: false,
        },
        press(PAD, GamepadButton::South),
    ]);
    assert!(rig.down("jump"));
    rig.frame(&[release(PAD, GamepadButton::South)]);
    assert!(rig.down("jump"), "the key still holds it");
}

#[test]
fn a_pad_tap_inside_one_frame_is_still_a_press_and_then_a_release() {
    let map = ActionMap::new().bind("jump", Binding::GamepadButton(GamepadButton::South));
    let mut rig = Rig::new(map);
    let jump = rig.input.id("jump").unwrap();
    rig.frame(&[
        press(PAD, GamepadButton::South),
        release(PAD, GamepadButton::South),
    ]);
    assert!(
        rig.input.just_pressed(jump) && rig.input.down(jump),
        "the tap is not lost"
    );
    rig.frame(&[]);
    assert!(rig.input.just_released(jump) && !rig.input.down(jump));
}

#[test]
fn an_action_says_that_a_pad_was_unplugged_once() {
    let map = ActionMap::new()
        .bind("pause", Binding::GamepadLost)
        .bind("pause", Binding::Key(Key::Escape));
    let mut rig = Rig::new(map);
    let pause = rig.input.id("pause").unwrap();
    rig.frame(&[
        PlatformEvent::GamepadConnected(PAD),
        PlatformEvent::GamepadConnected(OTHER),
    ]);
    assert!(!rig.down("pause"));
    rig.frame(&[PlatformEvent::GamepadDisconnected(PAD)]);
    assert!(rig.input.just_pressed(pause));
    rig.frame(&[]);
    assert!(!rig.down("pause") && rig.input.just_released(pause));
    rig.frame(&[PlatformEvent::GamepadDisconnected(OTHER)]);
    assert!(rig.input.just_pressed(pause), "each pad that leaves");
}

#[test]
fn the_first_pad_that_leaves_does_not_release_what_the_second_holds() {
    let map = ActionMap::new().bind("fire", Binding::GamepadButton(GamepadButton::West));
    let mut rig = Rig::new(map);
    let fire = rig.input.id("fire").unwrap();
    rig.frame(&[
        press(PAD, GamepadButton::West),
        press(OTHER, GamepadButton::West),
    ]);
    rig.frame(&[PlatformEvent::GamepadDisconnected(PAD)]);
    assert!(rig.down("fire") && !rig.input.just_released(fire));
    rig.frame(&[PlatformEvent::GamepadDisconnected(OTHER)]);
    assert!(rig.input.just_released(fire));
}

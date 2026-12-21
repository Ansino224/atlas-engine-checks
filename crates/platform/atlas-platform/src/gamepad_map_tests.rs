//! The mapping from the operating system's controller events to Atlas events. It needs no
//! controller: the events are made here.

use gilrs::{Axis, Button};

use crate::gamepad::{map_axis, map_button, translate, Places, Raw};
use crate::{ButtonState, GamepadAxis, GamepadButton, GamepadId, PlatformEvent};

const PAD: GamepadId = GamepadId(4);

#[test]
fn every_button_of_the_standard_layout_has_its_own_atlas_button() {
    let pairs = [
        (Button::South, GamepadButton::South),
        (Button::East, GamepadButton::East),
        (Button::West, GamepadButton::West),
        (Button::North, GamepadButton::North),
        (Button::LeftTrigger, GamepadButton::LeftBumper),
        (Button::RightTrigger, GamepadButton::RightBumper),
        (Button::Select, GamepadButton::Back),
        (Button::Start, GamepadButton::Start),
        (Button::Mode, GamepadButton::Guide),
        (Button::LeftThumb, GamepadButton::LeftStick),
        (Button::RightThumb, GamepadButton::RightStick),
        (Button::DPadUp, GamepadButton::DPadUp),
        (Button::DPadDown, GamepadButton::DPadDown),
        (Button::DPadLeft, GamepadButton::DPadLeft),
        (Button::DPadRight, GamepadButton::DPadRight),
    ];
    for (from, to) in pairs {
        assert_eq!(map_button(from), Some(to), "{from:?}");
    }
    let mut seen: Vec<GamepadButton> = pairs.iter().map(|p| p.1).collect();
    seen.sort();
    seen.dedup();
    assert_eq!(seen.len(), pairs.len(), "no two buttons share a target");
    for unnamed in [
        Button::LeftTrigger2,
        Button::RightTrigger2,
        Button::C,
        Button::Z,
        Button::Unknown,
    ] {
        assert_eq!(map_button(unnamed), None, "{unnamed:?}");
    }
}

#[test]
fn the_four_stick_axes_map_and_everything_else_does_not() {
    assert_eq!(map_axis(Axis::LeftStickX), Some(GamepadAxis::LeftX));
    assert_eq!(map_axis(Axis::LeftStickY), Some(GamepadAxis::LeftY));
    assert_eq!(map_axis(Axis::RightStickX), Some(GamepadAxis::RightX));
    assert_eq!(map_axis(Axis::RightStickY), Some(GamepadAxis::RightY));
    for other in [
        Axis::LeftZ,
        Axis::RightZ,
        Axis::DPadX,
        Axis::DPadY,
        Axis::Unknown,
    ] {
        assert_eq!(map_axis(other), None, "{other:?}");
    }
}

#[test]
fn connection_buttons_and_axes_become_atlas_events_with_the_pad_id() {
    assert_eq!(
        translate(PAD, Raw::Connected),
        Some(PlatformEvent::GamepadConnected(PAD))
    );
    assert_eq!(
        translate(PAD, Raw::Disconnected),
        Some(PlatformEvent::GamepadDisconnected(PAD))
    );
    assert_eq!(
        translate(PAD, Raw::Pressed(Button::South)),
        Some(PlatformEvent::GamepadButton {
            id: PAD,
            button: GamepadButton::South,
            state: ButtonState::Pressed
        })
    );
    assert_eq!(
        translate(PAD, Raw::Released(Button::Start)),
        Some(PlatformEvent::GamepadButton {
            id: PAD,
            button: GamepadButton::Start,
            state: ButtonState::Released
        })
    );
    assert_eq!(
        translate(PAD, Raw::Axis(Axis::LeftStickY, 0.25)),
        Some(PlatformEvent::GamepadAxis {
            id: PAD,
            axis: GamepadAxis::LeftY,
            value: 0.25
        })
    );
}

#[test]
fn the_analogue_triggers_are_axes_and_their_digital_clicks_are_dropped() {
    assert_eq!(
        translate(PAD, Raw::Changed(Button::LeftTrigger2, 0.5)),
        Some(PlatformEvent::GamepadAxis {
            id: PAD,
            axis: GamepadAxis::LeftTrigger,
            value: 0.5
        })
    );
    assert_eq!(
        translate(PAD, Raw::Changed(Button::RightTrigger2, 1.0)),
        Some(PlatformEvent::GamepadAxis {
            id: PAD,
            axis: GamepadAxis::RightTrigger,
            value: 1.0
        })
    );
    assert_eq!(translate(PAD, Raw::Pressed(Button::LeftTrigger2)), None);
    assert_eq!(translate(PAD, Raw::Released(Button::RightTrigger2)), None);
    assert_eq!(
        translate(PAD, Raw::Changed(Button::South, 1.0)),
        None,
        "face buttons use press and release"
    );
}

#[test]
fn events_that_carry_nothing_new_are_dropped() {
    assert_eq!(translate(PAD, Raw::Other), None);
    assert_eq!(translate(PAD, Raw::Other), None);
    assert_eq!(translate(PAD, Raw::Axis(Axis::DPadX, 1.0)), None);
}

#[test]
fn a_machine_without_controllers_opens_the_backend_and_reports_nothing() {
    let Ok(mut backend) = crate::GamepadBackend::new() else {
        eprintln!("skipping: the controller service cannot be opened here");
        return;
    };
    let mut events = Vec::new();
    backend.poll(&mut events);
    // Whatever is plugged in shows up as connections; nothing else can happen untouched.
    assert!(
        events
            .iter()
            .all(|e| matches!(e, PlatformEvent::GamepadConnected(_))),
        "{events:?}"
    );
}

/// Connects `pad`; the place it got.
fn plug(places: &mut Places, pad: usize) -> u32 {
    let event = places.event(pad, Raw::Connected);
    let Some(PlatformEvent::GamepadConnected(GamepadId(place))) = event else {
        assert_eq!(event, None, "not a connection");
        return u32::MAX;
    };
    place
}

fn unplug(places: &mut Places, pad: usize) -> Option<PlatformEvent> {
    places.event(pad, Raw::Disconnected)
}

#[test]
fn a_returning_pad_takes_its_old_slot() {
    let mut places = Places::default();
    assert_eq!((plug(&mut places, 7), plug(&mut places, 3)), (0, 1));
    let gone = PlatformEvent::GamepadDisconnected(GamepadId(0));
    assert_eq!(unplug(&mut places, 7), Some(gone));
    // The second one keeps its place when the first leaves.
    let south = PlatformEvent::GamepadButton {
        id: GamepadId(1),
        button: GamepadButton::South,
        state: ButtonState::Pressed,
    };
    assert_eq!(places.event(3, Raw::Pressed(Button::South)), Some(south));
    assert_eq!(plug(&mut places, 7), 0);
    // Both gone, they come back in the other order.
    unplug(&mut places, 7);
    unplug(&mut places, 3);
    assert_eq!((plug(&mut places, 3), plug(&mut places, 7)), (1, 0));
}

#[test]
fn a_pad_whose_place_was_taken_gets_the_lowest_free_one() {
    let mut places = Places::default();
    plug(&mut places, 0);
    plug(&mut places, 1);
    unplug(&mut places, 0);
    assert_eq!(plug(&mut places, 2), 0, "a new pad fills the gap");
    assert_eq!(
        plug(&mut places, 0),
        2,
        "nobody is moved for a pad that returns"
    );
    // Pads that come and go for ever do not use more places.
    for pad in 3..1000 {
        unplug(&mut places, if pad == 3 { 2 } else { pad - 1 });
        assert_eq!(plug(&mut places, pad), 0);
    }
}

/// The thread that reads a controller may report it once more after the system said it is gone.
#[test]
fn what_an_unplugged_pad_says_late_is_not_a_new_pad() {
    let mut places = Places::default();
    plug(&mut places, 0);
    unplug(&mut places, 0);
    for late in [
        Raw::Axis(Axis::LeftStickX, -1.0),
        Raw::Pressed(Button::South),
        Raw::Released(Button::South),
        Raw::Changed(Button::LeftTrigger2, 1.0),
        Raw::Disconnected,
        Raw::Other,
    ] {
        assert_eq!(places.event(0, late), None, "{late:?}");
    }
    assert_eq!(places.event(9, Raw::Pressed(Button::South)), None);
}

#[test]
fn a_pad_reported_twice_is_connected_once() {
    let mut places = Places::default();
    assert_eq!(plug(&mut places, 0), 0);
    assert_eq!(places.event(0, Raw::Connected), None);
    assert_eq!(plug(&mut places, 1), 1);
}

//! Controllers in the Game panel (L-studio-124): the window reads them only while the game has
//! the input, and their events go to the run as those of its own window; giving the input back
//! lets go of what the run was told is held, sticks and triggers included.

use atlas_platform::{
    ButtonState, GamepadAxis, GamepadButton, GamepadId, Key as PKey, PlatformEvent,
};
use atlas_runtime::ViewInput;

use super::game_input_tests::{capture, inputs, play_with_frame, rig, state};
use crate::play::PlayState;
use crate::studio_support::SHIFT;

const PAD: GamepadId = GamepadId(0);

fn south(state: ButtonState) -> PlatformEvent {
    PlatformEvent::GamepadButton {
        id: PAD,
        button: GamepadButton::South,
        state,
    }
}

fn stick(axis: GamepadAxis, value: f64) -> PlatformEvent {
    PlatformEvent::GamepadAxis {
        id: PAD,
        axis,
        value,
    }
}

#[test]
fn a_controller_reaches_the_game_only_while_it_has_the_input() {
    let (mut r, fake) = rig("game-pad-input");
    // Nothing plays: the window reads no controller.
    assert!(!r.studio().game_has_input());
    play_with_frame(&mut r, &fake);
    assert!(!r.studio().game_has_input(), "a run without the input");
    r.events(&[south(ButtonState::Pressed)]);
    assert!(inputs(&fake).is_empty(), "{:?}", inputs(&fake));
    capture(&mut r);
    assert!(r.studio().game_has_input());
    fake.borrow_mut().inputs.clear();
    r.events(&[
        PlatformEvent::GamepadConnected(PAD),
        south(ButtonState::Pressed),
        stick(GamepadAxis::LeftX, 0.5),
        stick(GamepadAxis::RightTrigger, 1.0),
        stick(GamepadAxis::LeftY, 0.0),
    ]);
    assert_eq!(
        inputs(&fake),
        [
            ViewInput::PadOn(PAD),
            ViewInput::PadButton {
                id: PAD,
                button: GamepadButton::South,
                state: ButtonState::Pressed,
            },
            ViewInput::PadAxis {
                id: PAD,
                axis: GamepadAxis::LeftX,
                value: 0.5,
            },
            ViewInput::PadAxis {
                id: PAD,
                axis: GamepadAxis::RightTrigger,
                value: 1.0,
            },
            ViewInput::PadAxis {
                id: PAD,
                axis: GamepadAxis::LeftY,
                value: 0.0,
            },
        ]
    );
    // Shift+F1 gives the input back: the run loses the focus (its buttons are let go) and the
    // sticks and triggers it was told are moved come back to rest.
    fake.borrow_mut().inputs.clear();
    r.key(PKey::F(1), &[SHIFT]);
    let back = inputs(&fake);
    assert!(back.contains(&ViewInput::Focus(false)), "{back:?}");
    for axis in [GamepadAxis::LeftX, GamepadAxis::RightTrigger] {
        let rest = ViewInput::PadAxis {
            id: PAD,
            axis,
            value: 0.0,
        };
        assert_eq!(back.iter().filter(|i| **i == rest).count(), 1, "{back:?}");
    }
    assert!(!r.studio().game_has_input());
    fake.borrow_mut().inputs.clear();
    r.events(&[south(ButtonState::Released)]);
    assert!(inputs(&fake).is_empty(), "{:?}", inputs(&fake));
}

#[test]
fn an_unplugged_controller_and_a_stopped_run_leave_nothing_held() {
    let (mut r, fake) = rig("game-pad-gone");
    play_with_frame(&mut r, &fake);
    capture(&mut r);
    r.events(&[stick(GamepadAxis::LeftX, -1.0)]);
    fake.borrow_mut().inputs.clear();
    // The controller is unplugged: the run is told, and the stick it held is no longer one to
    // bring back to rest.
    r.events(&[PlatformEvent::GamepadDisconnected(PAD)]);
    assert_eq!(inputs(&fake), [ViewInput::PadOff(PAD)]);
    fake.borrow_mut().inputs.clear();
    r.key(PKey::F(1), &[SHIFT]);
    let back = inputs(&fake);
    assert!(back.contains(&ViewInput::Focus(false)), "{back:?}");
    let rests = back
        .iter()
        .filter(|i| matches!(i, ViewInput::PadAxis { .. }));
    assert_eq!(rests.count(), 0, "{back:?}");
    // A run stopped while the game has the input reads no controller after it.
    capture(&mut r);
    assert!(r.studio().game_has_input());
    r.key(PKey::F(5), &[SHIFT]);
    r.settle();
    assert_ne!(state(&r), PlayState::Running);
    assert!(!r.studio().game_has_input());
}

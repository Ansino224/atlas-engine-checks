//! The keys and buttons kept from the game ([`KeptKeys`]) while the in-game console is open (feature
//! `debug-overlay`) and after a block of the window's thread (RR-21).

use atlas_platform::{
    ButtonState, GamepadAxis, GamepadButton, InputState, Key, MouseButton, PlatformEvent,
};

/// Every mouse button with a name of its own.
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

/// Every controller axis.
const PAD_AXES: [GamepadAxis; 6] = [
    GamepadAxis::LeftX,
    GamepadAxis::LeftY,
    GamepadAxis::RightX,
    GamepadAxis::RightY,
    GamepadAxis::LeftTrigger,
    GamepadAxis::RightTrigger,
]; // fixed: every variant of `GamepadAxis`

/// Whether `button` is held on any connected controller.
fn pad_down(raw: &InputState, button: GamepadButton) -> bool {
    raw.gamepads()
        .into_iter()
        .any(|id| raw.gamepad_button_down(id, button))
}

/// The keys and buttons kept from the game until they are released. The open console keeps them
/// (feature `debug-overlay`; design console-commands section 7.4 "Capture"): while it has the keys
/// the game reads an idle input, and what was held then stays away. The loop of a window keeps
/// what was held through a block of its thread (RR-21), also until it is pressed again: the
/// system may have swallowed the release.
#[derive(Debug, Default)]
pub(crate) struct KeptKeys {
    keys: Vec<Key>,
    buttons: Vec<MouseButton>,
    pads: Vec<GamepadButton>,
}

impl KeptKeys {
    /// The first frame of `raw` after a block of the window's thread: what was held before it is
    /// kept, and the way the pointer went meanwhile and what was typed are not the game's.
    pub(crate) fn after_block(&mut self, raw: &InputState) -> InputState {
        *self = Self {
            keys: raw
                .active_keys()
                .filter(|k| raw.key_down(*k) && !raw.key_just_pressed(*k))
                .collect(),
            buttons: MOUSE_BUTTONS
                .into_iter()
                .filter(|b| raw.mouse_down(*b) && !raw.mouse_just_pressed(*b))
                .collect(),
            pads: PAD_BUTTONS
                .into_iter()
                .filter(|b| pad_down(raw, *b) && !pad_pressed(raw, *b))
                .collect(),
        };
        self.without_kept(raw, false)
    }

    /// Gives back what the `events` of a frame press again: a key repeats or is pressed only
    /// while a hand is on it.
    pub(crate) fn pressed_again(&mut self, events: &[PlatformEvent]) {
        for event in events {
            match event {
                PlatformEvent::Key {
                    key,
                    state: ButtonState::Pressed,
                    ..
                } => self.keys.retain(|k| k != key),
                PlatformEvent::MouseButton {
                    button,
                    state: ButtonState::Pressed,
                } => self.buttons.retain(|b| b != button),
                PlatformEvent::GamepadButton {
                    button,
                    state: ButtonState::Pressed,
                    ..
                } => self.pads.retain(|b| b != button),
                _ => {}
            }
        }
    }

    /// The input the game reads in a frame of `raw` (`captured`: the console has the keys in
    /// this frame); `None` when it is `raw` as it is.
    pub(crate) fn game_input(&mut self, captured: bool, raw: &InputState) -> Option<InputState> {
        if captured {
            for key in raw.active_keys().filter(|k| raw.key_down(*k)) {
                if !self.keys.contains(&key) {
                    self.keys.push(key);
                }
            }
            for button in MOUSE_BUTTONS.into_iter().filter(|b| raw.mouse_down(*b)) {
                if !self.buttons.contains(&button) {
                    self.buttons.push(button);
                }
            }
            for button in PAD_BUTTONS.into_iter().filter(|b| pad_down(raw, *b)) {
                if !self.pads.contains(&button) {
                    self.pads.push(button);
                }
            }
            return Some(lost_pads(raw));
        }
        self.keys.retain(|k| raw.key_down(*k));
        self.buttons.retain(|b| raw.mouse_down(*b));
        self.pads.retain(|b| pad_down(raw, *b));
        if self.keys.is_empty() && self.buttons.is_empty() && self.pads.is_empty() {
            return None;
        }
        Some(self.without_kept(raw, true))
    }

    /// `raw` without the kept keys and buttons, as the action map reads it (held, or pressed
    /// and released inside the frame); the motion, the scroll and the text only with `motion`.
    fn without_kept(&self, raw: &InputState, motion: bool) -> InputState {
        let mut game = lost_pads(raw);
        let (x, y) = raw.mouse_position();
        game.apply(&PlatformEvent::MouseMove { x, y });
        if motion {
            let (dx, dy) = raw.mouse_delta();
            game.apply(&PlatformEvent::MouseDelta { dx, dy });
            let (dx, dy) = raw.scroll();
            game.apply(&PlatformEvent::Scroll { dx, dy });
            game.apply(&PlatformEvent::Text(raw.text().to_owned()));
        }
        for key in raw.active_keys().filter(|k| !self.keys.contains(k)) {
            let event = |state| PlatformEvent::Key {
                key,
                state,
                repeat: false,
            };
            press(
                &mut game,
                raw.key_down(key),
                raw.key_just_pressed(key),
                event,
            );
        }
        for button in MOUSE_BUTTONS
            .into_iter()
            .filter(|b| !self.buttons.contains(b))
        {
            let event = |state| PlatformEvent::MouseButton { button, state };
            press(
                &mut game,
                raw.mouse_down(button),
                raw.mouse_just_pressed(button),
                event,
            );
        }
        for id in raw.gamepads() {
            game.apply(&PlatformEvent::GamepadConnected(id));
            for button in PAD_BUTTONS.into_iter().filter(|b| !self.pads.contains(b)) {
                let event = |state| PlatformEvent::GamepadButton { id, button, state };
                press(
                    &mut game,
                    raw.gamepad_button_down(id, button),
                    raw.gamepad_button_just_pressed(id, button),
                    event,
                );
            }
            for axis in PAD_AXES {
                let value = raw.gamepad_axis(id, axis);
                game.apply(&PlatformEvent::GamepadAxis { id, axis, value });
            }
        }
        game
    }
}

/// Whether `button` went down this frame on a connected controller.
fn pad_pressed(raw: &InputState, button: GamepadButton) -> bool {
    raw.gamepads()
        .into_iter()
        .any(|id| raw.gamepad_button_just_pressed(id, button))
}

/// An idle input in which the controllers unplugged this frame leave: a game that pauses on it
/// does so under the open console too.
fn lost_pads(raw: &InputState) -> InputState {
    let mut game = InputState::default();
    for id in raw.gamepads_lost() {
        game.apply(&PlatformEvent::GamepadConnected(id));
        game.apply(&PlatformEvent::GamepadDisconnected(id));
    }
    game
}

/// Gives `game` a key or button that is `down`, or was pressed and released in the frame.
fn press(
    game: &mut InputState,
    down: bool,
    tapped: bool,
    event: impl Fn(ButtonState) -> PlatformEvent,
) {
    if down || tapped {
        game.apply(&event(ButtonState::Pressed));
    }
    if !down && tapped {
        game.apply(&event(ButtonState::Released));
    }
}

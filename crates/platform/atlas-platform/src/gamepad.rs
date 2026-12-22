//! Controllers from the operating system, as Atlas events (feature `gamepad`).
//!
//! [`GamepadBackend::poll`] drains what the system reported since the last call and appends the
//! matching [`PlatformEvent`]s, so a controller feeds exactly the same event stream as the
//! keyboard and the mouse. The mapping is the standard layout by position: the two shoulder
//! buttons are bumpers, the two analogue triggers are axes (`0` to `1`), the sticks are axes
//! (`-1` to `1`, up is positive), and the directional pad is four buttons.

use std::collections::BTreeMap;

use atlas_core::{err, Result};
use gilrs::{Axis, Button, Event, EventType, Gilrs};

use crate::errors::GAMEPAD_FAILED;
use crate::{ButtonState, GamepadAxis, GamepadButton, GamepadId, PlatformEvent};

/// A button of the standard layout, or `None` for the analogue triggers (they are axes here) and
/// for buttons the layout does not name.
pub(crate) fn map_button(button: Button) -> Option<GamepadButton> {
    Some(match button {
        Button::South => GamepadButton::South,
        Button::East => GamepadButton::East,
        Button::West => GamepadButton::West,
        Button::North => GamepadButton::North,
        Button::LeftTrigger => GamepadButton::LeftBumper,
        Button::RightTrigger => GamepadButton::RightBumper,
        Button::Select => GamepadButton::Back,
        Button::Start => GamepadButton::Start,
        Button::Mode => GamepadButton::Guide,
        Button::LeftThumb => GamepadButton::LeftStick,
        Button::RightThumb => GamepadButton::RightStick,
        Button::DPadUp => GamepadButton::DPadUp,
        Button::DPadDown => GamepadButton::DPadDown,
        Button::DPadLeft => GamepadButton::DPadLeft,
        Button::DPadRight => GamepadButton::DPadRight,
        _ => return None,
    })
}

/// A stick axis of the standard layout, or `None` for anything else.
pub(crate) fn map_axis(axis: Axis) -> Option<GamepadAxis> {
    Some(match axis {
        Axis::LeftStickX => GamepadAxis::LeftX,
        Axis::LeftStickY => GamepadAxis::LeftY,
        Axis::RightStickX => GamepadAxis::RightX,
        Axis::RightStickY => GamepadAxis::RightY,
        _ => return None,
    })
}

/// What the engine needs to know about a system controller event: the same shape as the
/// library's event without its device-specific codes (which cannot be made outside the library,
/// so the mapping below can be tested without a controller).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Raw {
    Connected,
    Disconnected,
    Pressed(Button),
    Released(Button),
    Changed(Button, f32),
    Axis(Axis, f32),
    Other,
}

/// The library event reduced to what the engine reads.
pub(crate) fn raw_of(event: &EventType) -> Raw {
    match event {
        EventType::Connected => Raw::Connected,
        EventType::Disconnected => Raw::Disconnected,
        EventType::ButtonPressed(button, _) => Raw::Pressed(*button),
        EventType::ButtonReleased(button, _) => Raw::Released(*button),
        EventType::ButtonChanged(button, value, _) => Raw::Changed(*button, *value),
        EventType::AxisChanged(axis, value, _) => Raw::Axis(*axis, *value),
        _ => Raw::Other,
    }
}

/// The Atlas event for one system event of controller `id`, if it means anything to the engine.
pub(crate) fn translate(id: GamepadId, event: Raw) -> Option<PlatformEvent> {
    let pad = |button, state| PlatformEvent::GamepadButton { id, button, state };
    match event {
        Raw::Connected => Some(PlatformEvent::GamepadConnected(id)),
        Raw::Disconnected => Some(PlatformEvent::GamepadDisconnected(id)),
        Raw::Pressed(button) => map_button(button).map(|b| pad(b, ButtonState::Pressed)),
        Raw::Released(button) => map_button(button).map(|b| pad(b, ButtonState::Released)),
        Raw::Changed(button, value) => {
            let axis = match button {
                Button::LeftTrigger2 => GamepadAxis::LeftTrigger,
                Button::RightTrigger2 => GamepadAxis::RightTrigger,
                _ => return None,
            };
            Some(PlatformEvent::GamepadAxis {
                id,
                axis,
                value: f64::from(value),
            })
        }
        Raw::Axis(axis, value) => map_axis(axis).map(|axis| PlatformEvent::GamepadAxis {
            id,
            axis,
            value: f64::from(value),
        }),
        // Repeats, drops and force-feedback bookkeeping carry nothing new.
        Raw::Other => None,
    }
}

/// The place of each controller, its [`GamepadId`]: the lowest free one for a new controller,
/// and for one that comes back the place it had, when nobody took it meanwhile.
#[derive(Debug, Default)]
pub(crate) struct Places {
    /// The system's number of the controller in each place, `None` for an empty one.
    taken: Vec<Option<usize>>,
    /// The last place of each controller seen.
    last: BTreeMap<usize, usize>,
}

impl Places {
    /// The Atlas event for one system event of its controller number `pad`. An event of a
    /// controller that is not connected is dropped: the thread that reads a controller may
    /// still report its last reading after it was unplugged, which held a stick for ever.
    pub(crate) fn event(&mut self, pad: usize, event: Raw) -> Option<PlatformEvent> {
        let here = self.taken.iter().position(|t| *t == Some(pad));
        let place = match (here, event) {
            // The system reports a controller that was there at the start twice.
            (Some(_), Raw::Connected) => return None,
            (None, Raw::Connected) => self.sit(pad),
            (Some(place), Raw::Disconnected) => {
                self.taken[place] = None;
                place
            }
            (place, _) => place?,
        };
        let id = GamepadId(u32::try_from(place).unwrap_or(u32::MAX));
        translate(id, event)
    }

    /// Gives `pad` a place.
    fn sit(&mut self, pad: usize) -> usize {
        let free = |place: &usize| self.taken.get(*place).is_some_and(Option::is_none);
        let old = self.last.get(&pad).copied().filter(free);
        let place = old
            .or_else(|| self.taken.iter().position(Option::is_none))
            .unwrap_or(self.taken.len());
        if place == self.taken.len() {
            self.taken.push(None);
        }
        self.taken[place] = Some(pad);
        self.last.insert(pad, place);
        place
    }
}

/// Reads the controllers of the machine.
pub struct GamepadBackend {
    gilrs: Gilrs,
    places: Places,
}

impl std::fmt::Debug for GamepadBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GamepadBackend").finish_non_exhaustive()
    }
}

impl GamepadBackend {
    /// Opens the controller API of the operating system. A machine with no controller connected
    /// is fine: the backend then reports nothing until one is plugged in.
    ///
    /// # Errors
    /// `ATL-PLATFORM-0003` if the system API cannot be opened.
    pub fn new() -> Result<Self> {
        Gilrs::new()
            .map(|gilrs| Self {
                gilrs,
                places: Places::default(),
            })
            .map_err(|e| err!(GAMEPAD_FAILED, reason = e))
    }

    /// Appends the events that happened since the last call, in order. The controllers that are
    /// already connected when the backend is made are reported as connected by the first call.
    pub fn poll(&mut self, out: &mut Vec<PlatformEvent>) {
        while let Some(Event { id, event, .. }) = self.gilrs.next_event() {
            out.extend(self.places.event(usize::from(id), raw_of(&event)));
        }
    }
}

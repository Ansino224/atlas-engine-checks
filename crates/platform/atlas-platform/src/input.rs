//! Per-frame input state derived from platform events.

use std::collections::{BTreeMap, HashSet};

use crate::{ButtonState, GamepadAxis, GamepadButton, GamepadId, Key, MouseButton, PlatformEvent};

/// One controller: what is held, what changed this frame and where its axes are.
#[derive(Clone, Debug, Default)]
struct Pad {
    down: HashSet<GamepadButton>,
    pressed: HashSet<GamepadButton>,
    released: HashSet<GamepadButton>,
    axes: BTreeMap<GamepadAxis, f64>,
    /// Disconnected this frame: kept until the next frame so its releases can be seen.
    gone: bool,
}

/// What is held and what changed this frame. Call [`InputState::begin_frame`], then
/// [`InputState::apply`] each event of the frame.
///
/// This is raw device state; remappable actions are built on top of it by `atlas-input`.
#[derive(Clone, Debug, Default)]
pub struct InputState {
    keys_down: HashSet<Key>,
    keys_pressed: HashSet<Key>,
    keys_released: HashSet<Key>,
    buttons_down: HashSet<MouseButton>,
    buttons_pressed: HashSet<MouseButton>,
    buttons_released: HashSet<MouseButton>,
    position: (f64, f64),
    delta: (f64, f64),
    scroll: (f64, f64),
    text: String,
    pads: BTreeMap<GamepadId, Pad>,
}

impl InputState {
    /// Clears everything that is only valid for one frame (presses, releases, deltas, scroll,
    /// typed text). Held keys, held buttons and the pointer position persist.
    pub fn begin_frame(&mut self) {
        self.keys_pressed.clear();
        self.keys_released.clear();
        self.buttons_pressed.clear();
        self.buttons_released.clear();
        self.delta = (0.0, 0.0);
        self.scroll = (0.0, 0.0);
        self.text.clear();
        self.pads.retain(|_, pad| !pad.gone);
        for pad in self.pads.values_mut() {
            pad.pressed.clear();
            pad.released.clear();
        }
    }

    /// Updates the state with one event.
    pub fn apply(&mut self, event: &PlatformEvent) {
        match event {
            PlatformEvent::Key { key, state, .. } => match state {
                // Auto-repeat of a held key finds it already down, so it is not a new press.
                ButtonState::Pressed => {
                    if self.keys_down.insert(*key) {
                        self.keys_pressed.insert(*key);
                    }
                }
                ButtonState::Released => {
                    if self.keys_down.remove(key) {
                        self.keys_released.insert(*key);
                    }
                }
            },
            PlatformEvent::MouseButton { button, state } => match state {
                ButtonState::Pressed => {
                    if self.buttons_down.insert(*button) {
                        self.buttons_pressed.insert(*button);
                    }
                }
                ButtonState::Released => {
                    if self.buttons_down.remove(button) {
                        self.buttons_released.insert(*button);
                    }
                }
            },
            PlatformEvent::MouseMove { x, y } => self.position = (*x, *y),
            PlatformEvent::MouseDelta { dx, dy } => {
                self.delta.0 += dx;
                self.delta.1 += dy;
            }
            PlatformEvent::Scroll { dx, dy } => {
                self.scroll.0 += dx;
                self.scroll.1 += dy;
            }
            PlatformEvent::Text(text) => self.text.push_str(text),
            PlatformEvent::FocusLost => self.release_all(),
            PlatformEvent::GamepadConnected(id) => {
                let pad = self.pads.entry(*id).or_default();
                pad.gone = false;
            }
            PlatformEvent::GamepadDisconnected(id) => {
                if let Some(pad) = self.pads.get_mut(id) {
                    pad.released.extend(pad.down.drain());
                    pad.axes.clear();
                    pad.gone = true;
                }
            }
            PlatformEvent::GamepadButton { id, button, state } => {
                // An event from a pad that was never announced registers it.
                let pad = self.pads.entry(*id).or_default();
                match state {
                    ButtonState::Pressed => {
                        if pad.down.insert(*button) {
                            pad.pressed.insert(*button);
                        }
                    }
                    ButtonState::Released => {
                        if pad.down.remove(button) {
                            pad.released.insert(*button);
                        }
                    }
                }
            }
            PlatformEvent::GamepadAxis { id, axis, value } => {
                let value = if value.is_finite() {
                    value.clamp(-1.0, 1.0)
                } else {
                    0.0
                };
                self.pads.entry(*id).or_default().axes.insert(*axis, value);
            }
            PlatformEvent::FocusGained
            | PlatformEvent::Resized { .. }
            | PlatformEvent::ScaleChanged(_)
            | PlatformEvent::CloseRequested => {}
        }
    }

    /// Releases everything held, so keys do not stay stuck when the window loses focus (or a
    /// modal operating-system loop swallows the release events). Consumers see ordinary releases.
    fn release_all(&mut self) {
        self.keys_released.extend(self.keys_down.drain());
        self.buttons_released.extend(self.buttons_down.drain());
        for pad in self.pads.values_mut() {
            pad.released.extend(pad.down.drain());
        }
    }

    /// Returns whether the key is held.
    #[must_use]
    pub fn key_down(&self, key: Key) -> bool {
        self.keys_down.contains(&key)
    }

    /// Returns whether the key went down this frame.
    #[must_use]
    pub fn key_just_pressed(&self, key: Key) -> bool {
        self.keys_pressed.contains(&key)
    }

    /// Returns whether the key went up this frame.
    #[must_use]
    pub fn key_just_released(&self, key: Key) -> bool {
        self.keys_released.contains(&key)
    }

    /// The keys held, and the keys pressed this frame (a press and release inside the frame
    /// included), each once, in no fixed order: what an action map can read this frame.
    pub fn active_keys(&self) -> impl Iterator<Item = Key> + '_ {
        self.keys_down.iter().copied().chain(
            self.keys_pressed
                .iter()
                .copied()
                .filter(|key| !self.keys_down.contains(key)),
        )
    }

    /// Returns whether the mouse button is held.
    #[must_use]
    pub fn mouse_down(&self, button: MouseButton) -> bool {
        self.buttons_down.contains(&button)
    }

    /// Returns whether the mouse button went down this frame.
    #[must_use]
    pub fn mouse_just_pressed(&self, button: MouseButton) -> bool {
        self.buttons_pressed.contains(&button)
    }

    /// Returns whether the mouse button went up this frame.
    #[must_use]
    pub fn mouse_just_released(&self, button: MouseButton) -> bool {
        self.buttons_released.contains(&button)
    }

    /// Returns the last known pointer position in physical pixels.
    #[must_use]
    pub fn mouse_position(&self) -> (f64, f64) {
        self.position
    }

    /// The same state with the pointer measured from the point (`x`, `y`) of the window instead
    /// of its top left corner: the input of a picture that starts there.
    #[must_use]
    pub fn seen_from(&self, x: f64, y: f64) -> Self {
        let mut seen = self.clone();
        seen.position = (self.position.0 - x, self.position.1 - y);
        seen
    }

    /// Returns the raw pointer motion accumulated this frame.
    #[must_use]
    pub fn mouse_delta(&self) -> (f64, f64) {
        self.delta
    }

    /// Returns the scrolling accumulated this frame.
    #[must_use]
    pub fn scroll(&self) -> (f64, f64) {
        self.scroll
    }

    /// The connected controllers, in id order.
    #[must_use]
    pub fn gamepads(&self) -> Vec<GamepadId> {
        self.pads
            .iter()
            .filter(|(_, pad)| !pad.gone)
            .map(|(id, _)| *id)
            .collect()
    }

    /// Whether the controller is connected.
    #[must_use]
    pub fn gamepad_connected(&self, id: GamepadId) -> bool {
        self.pads.get(&id).is_some_and(|pad| !pad.gone)
    }

    /// The controllers unplugged this frame, in id order (one plugged in again in the same frame
    /// is not among them).
    #[must_use]
    pub fn gamepads_lost(&self) -> Vec<GamepadId> {
        self.pads
            .iter()
            .filter(|(_, pad)| pad.gone)
            .map(|(id, _)| *id)
            .collect()
    }

    /// Whether the button of the controller is held.
    #[must_use]
    pub fn gamepad_button_down(&self, id: GamepadId, button: GamepadButton) -> bool {
        self.pads
            .get(&id)
            .is_some_and(|pad| pad.down.contains(&button))
    }

    /// Whether the button went down this frame.
    #[must_use]
    pub fn gamepad_button_just_pressed(&self, id: GamepadId, button: GamepadButton) -> bool {
        self.pads
            .get(&id)
            .is_some_and(|pad| pad.pressed.contains(&button))
    }

    /// Whether the button went up this frame (also when the controller was disconnected or the
    /// window lost focus while it was held).
    #[must_use]
    pub fn gamepad_button_just_released(&self, id: GamepadId, button: GamepadButton) -> bool {
        self.pads
            .get(&id)
            .is_some_and(|pad| pad.released.contains(&button))
    }

    /// The position of an axis of the controller (`0` for an unknown controller or an axis that
    /// has not moved).
    #[must_use]
    pub fn gamepad_axis(&self, id: GamepadId, axis: GamepadAxis) -> f64 {
        self.pads
            .get(&id)
            .and_then(|pad| pad.axes.get(&axis))
            .copied()
            .unwrap_or(0.0)
    }

    /// Returns the text typed this frame, in order.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }
}

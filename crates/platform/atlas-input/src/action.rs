//! Actions, bindings and the maps that connect them.

use std::collections::BTreeMap;

use atlas_platform::{GamepadAxis, GamepadButton, Key, MouseButton};

/// Dense number of an action inside an [`crate::Input`]; ids follow the alphabetical order of
/// the action names, so they are the same on every run and every machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ActionId(pub(crate) u16);

impl ActionId {
    /// Position of the action in name order (usable as an index into per-action arrays).
    #[must_use]
    pub fn index(self) -> usize {
        usize::from(self.0)
    }
}

/// A pointer axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    /// Horizontal.
    X,
    /// Vertical.
    Y,
}

/// A device input that can drive an action.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Binding {
    /// A keyboard key: value 1 while held.
    Key(Key),
    /// A key pressed while one modifier is held (`key:Alt+Enter`): value 1 from the frame the
    /// key goes down with `modifier` held while both stay held. From that press until the key
    /// is released, no plain binding ([`Binding::Key`], [`Binding::KeyPair`]) reads that key.
    Chord {
        /// The modifier: [`Key::Shift`], [`Key::Control`], [`Key::Alt`] or [`Key::Super`].
        modifier: Key,
        /// The key, not a modifier.
        key: Key,
    },
    /// A mouse button: value 1 while held.
    Mouse(MouseButton),
    /// Two keys making one axis: `-1` while only `negative` is held, `+1` while only
    /// `positive` is held, `0` when neither or both.
    KeyPair {
        /// Key that pushes the value towards `-1`.
        negative: Key,
        /// Key that pushes the value towards `+1`.
        positive: Key,
    },
    /// Raw pointer motion of this frame along an axis, times `scale`.
    MouseMotion {
        /// Which axis.
        axis: Axis,
        /// Multiplier (sensitivity, and the sign to invert).
        scale: f64,
    },
    /// Scrolling of this frame along an axis, times `scale`.
    Scroll {
        /// Which axis.
        axis: Axis,
        /// Multiplier.
        scale: f64,
    },
    /// A controller button: value 1 while held on any connected controller.
    GamepadButton(GamepadButton),
    /// A controller axis times `scale` (use a negative scale to invert it); with several
    /// controllers connected, the one pushed furthest decides. The dead zone of the action
    /// applies.
    GamepadAxis {
        /// Which axis.
        axis: GamepadAxis,
        /// Multiplier.
        scale: f64,
    },
    /// One half of a controller axis, times `scale`: the push towards `+1` (`positive`) or
    /// towards `-1`, read as a value from 0 up, and 0 while the axis is on the other side. Two
    /// directions bound to the two halves never both read a push, so a stick that springs back
    /// past the centre does not press the opposite direction (L-ui-runtime-11). With several
    /// controllers, the one pushed furthest that way decides.
    GamepadHalfAxis {
        /// Which axis.
        axis: GamepadAxis,
        /// The half: towards `+1` when set, towards `-1` otherwise.
        positive: bool,
        /// Multiplier.
        scale: f64,
    },
    /// A controller was unplugged: value 1 in the frame it leaves, 0 in every other. An action a
    /// game pauses on.
    GamepadLost,
    /// Two controller buttons making one axis, like [`Binding::KeyPair`].
    GamepadButtonPair {
        /// Button that pushes the value towards `-1`.
        negative: GamepadButton,
        /// Button that pushes the value towards `+1`.
        positive: GamepadButton,
    },
}

/// Definition of one action inside a context.
#[derive(Clone, Debug, PartialEq)]
pub struct ActionDef {
    /// Values with a magnitude up to this are treated as zero (see [`crate::deadzone`]).
    pub deadzone: f64,
    /// The action counts as *down* when its value magnitude reaches this (default 0.5).
    pub threshold: f64,
    /// Every binding that can drive the action; the strongest one decides the value.
    pub bindings: Vec<Binding>,
}

impl Default for ActionDef {
    fn default() -> Self {
        Self {
            deadzone: 0.0,
            threshold: 0.5,
            bindings: Vec::new(),
        }
    }
}

/// The actions of one context and what drives them. Built by chaining; kept in name order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ActionMap {
    pub(crate) actions: BTreeMap<String, ActionDef>,
}

impl ActionMap {
    /// Creates an empty map.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a binding to an action, creating the action if needed. An action can have any
    /// number of bindings.
    #[must_use]
    pub fn bind(mut self, action: &str, binding: Binding) -> Self {
        self.actions
            .entry(action.to_owned())
            .or_default()
            .bindings
            .push(binding);
        self
    }

    /// Sets the dead zone of an action (creating it if needed).
    #[must_use]
    pub fn deadzone(mut self, action: &str, deadzone: f64) -> Self {
        self.actions.entry(action.to_owned()).or_default().deadzone = deadzone;
        self
    }

    /// Sets the value at which an action counts as down (creating it if needed).
    #[must_use]
    pub fn threshold(mut self, action: &str, threshold: f64) -> Self {
        self.actions.entry(action.to_owned()).or_default().threshold = threshold;
        self
    }

    /// The definition of an action, if this map has it.
    #[must_use]
    pub fn get(&self, action: &str) -> Option<&ActionDef> {
        self.actions.get(action)
    }

    /// Names of the actions defined here, in order.
    pub fn names(&self) -> impl Iterator<Item = &str> + '_ {
        self.actions.keys().map(String::as_str)
    }
}

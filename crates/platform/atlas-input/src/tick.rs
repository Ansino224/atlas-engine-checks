//! What the systems of a simulation read: the actions sampled once at the start of a fixed tick.

use std::collections::BTreeMap;

/// One action as a fixed tick sees it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ActionSample {
    /// Value after the dead zone (keys 0 or 1, pairs `-1`, `0` or `1`, axes their reading).
    pub value: f64,
    /// Whether the action is held.
    pub down: bool,
    /// Whether it went down at least once since the previous tick.
    pub pressed: bool,
    /// Whether it went up at least once since the previous tick.
    pub released: bool,
}

impl ActionSample {
    /// Whether the action is at rest: no value, not held, no edge (what an action no device
    /// touches reads as, and what a [`TickInput`] leaves out).
    #[must_use]
    pub fn is_rest(&self) -> bool {
        self.value == 0.0 && !self.down && !self.pressed && !self.released
    }
}

/// The input of one fixed tick: every action that is not at rest, and every two-axis value
/// that is not zero, by name. It is plain data in name order, so the same events give the same
/// value on every machine, and a recording of it replays the tick exactly. An action or a vector
/// it does not hold reads as at rest.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TickInput {
    /// The tick the input belongs to.
    pub tick: u64,
    /// The actions that are not at rest.
    pub actions: BTreeMap<String, ActionSample>,
    /// The two-axis values that are not zero, as `[x, y]`.
    pub vectors: BTreeMap<String, [f64; 2]>,
}

impl TickInput {
    /// The input of `tick` with every action at rest.
    #[must_use]
    pub fn new(tick: u64) -> Self {
        Self {
            tick,
            ..Self::default()
        }
    }

    /// Whether every action is at rest and every vector zero.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.actions.is_empty() && self.vectors.is_empty()
    }

    /// The action named `name` (at rest when it is not held here).
    #[must_use]
    pub fn action(&self, name: &str) -> ActionSample {
        self.actions.get(name).copied().unwrap_or_default()
    }

    /// The value of the action.
    #[must_use]
    pub fn value(&self, name: &str) -> f64 {
        self.action(name).value
    }

    /// Whether the action is held.
    #[must_use]
    pub fn down(&self, name: &str) -> bool {
        self.action(name).down
    }

    /// Whether the action went down since the previous tick.
    #[must_use]
    pub fn pressed(&self, name: &str) -> bool {
        self.action(name).pressed
    }

    /// Whether the action went up since the previous tick.
    #[must_use]
    pub fn released(&self, name: &str) -> bool {
        self.action(name).released
    }

    /// The two-axis value named `name` (`[0, 0]` when it is not held here).
    #[must_use]
    pub fn vector(&self, name: &str) -> [f64; 2] {
        self.vectors.get(name).copied().unwrap_or_default()
    }
}

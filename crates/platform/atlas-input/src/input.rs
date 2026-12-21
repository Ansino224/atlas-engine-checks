//! The runtime: contexts, per-frame action state and the fixed-step view of edges.

use atlas_core::{err, Result};
use atlas_platform::{GamepadAxis, GamepadButton, InputState, Key};

use crate::action::{ActionDef, ActionId, ActionMap, Axis, Binding};
use crate::deadzone;
use crate::errors::{DUPLICATE_CONTEXT, UNKNOWN_CONTEXT, UNKNOWN_VECTOR_ACTION};
use crate::map::VectorDef;

pub(crate) struct ContextEntry {
    pub(crate) name: String,
    pub(crate) map: ActionMap,
    blocks_lower: bool,
}

/// A press and a release seen in some span of time.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Edges {
    pub(crate) pressed: bool,
    pub(crate) released: bool,
}

/// What is known about one action right now.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ActionState {
    pub(crate) value: f64,
    pub(crate) down: bool,
    /// Edges of the current rendered frame.
    frame: Edges,
    /// Edges seen by `update` and not yet handed to a fixed tick.
    pending: Edges,
    /// Edges handed to the current fixed tick.
    pub(crate) fixed: Edges,
}

/// Collects the contexts of an input setup, then fixes the set of actions.
#[derive(Default)]
pub struct InputBuilder {
    contexts: Vec<ContextEntry>,
    vectors: Vec<VectorDef>,
}

impl InputBuilder {
    /// Starts an empty setup.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a context. When `blocks_lower` is true, an action this context does not define is
    /// not available from the contexts below it while this one is active (a menu that swallows
    /// the gameplay actions); otherwise lower contexts still supply the actions it leaves out.
    #[must_use]
    pub fn context(mut self, name: &str, map: ActionMap, blocks_lower: bool) -> Self {
        self.contexts.push(ContextEntry {
            name: name.to_owned(),
            map,
            blocks_lower,
        });
        self
    }

    /// Adds a two-axis value `name` made of the actions `x` and `y` with a circular dead zone;
    /// each fixed tick samples it (see [`Input::sample_tick`]).
    #[must_use]
    pub fn vector(mut self, name: &str, x: &str, y: &str, deadzone: f64) -> Self {
        self.vectors.push(VectorDef {
            name: name.to_owned(),
            x: x.to_owned(),
            y: y.to_owned(),
            deadzone,
        });
        self
    }

    /// Fixes the actions (every name used by any context, in alphabetical order) and returns
    /// the input with no context active.
    ///
    /// # Errors
    /// `ATL-INPUT-0001` if two contexts share a name; `ATL-INPUT-0005` if a vector names an
    /// action no context defines.
    pub fn build(self) -> Result<Input> {
        for (i, context) in self.contexts.iter().enumerate() {
            if self.contexts[..i].iter().any(|c| c.name == context.name) {
                return Err(err!(DUPLICATE_CONTEXT, name = context.name.as_str()));
            }
        }
        let mut names: Vec<String> = self
            .contexts
            .iter()
            .flat_map(|c| c.map.names().map(str::to_owned))
            .collect();
        names.sort();
        names.dedup();
        for vector in &self.vectors {
            for action in [&vector.x, &vector.y] {
                if names.binary_search(action).is_err() {
                    return Err(err!(
                        UNKNOWN_VECTOR_ACTION,
                        vector = vector.name.as_str(),
                        action = action.as_str()
                    ));
                }
            }
        }
        let count = names.len();
        Ok(Input {
            names,
            vectors: self.vectors,
            contexts: self.contexts,
            stack: Vec::new(),
            active: vec![None; count],
            state: vec![ActionState::default(); count],
            claimed: Vec::new(),
        })
    }
}

/// Action values and edges, updated once per rendered frame.
pub struct Input {
    pub(crate) names: Vec<String>,
    pub(crate) vectors: Vec<VectorDef>,
    pub(crate) contexts: Vec<ContextEntry>,
    /// Active contexts, bottom first (indices into `contexts`).
    stack: Vec<usize>,
    /// For each action, the definition the active contexts resolve it to (`None` when no active
    /// context supplies it or a context above blocks it).
    active: Vec<Option<ActionDef>>,
    pub(crate) state: Vec<ActionState>,
    /// The `(modifier, key)` of each chord that took its key, until the key is released.
    claimed: Vec<(Key, Key)>,
}

fn axis_of(pair: (f64, f64), axis: Axis) -> f64 {
    match axis {
        Axis::X => pair.0,
        Axis::Y => pair.1,
    }
}

fn pressed(condition: bool) -> f64 {
    if condition {
        1.0
    } else {
        0.0
    }
}

/// Whether the button is held on any connected controller. A press and release inside one
/// frame still counts, so a quick tap is never lost.
fn pad_button_held(raw: &InputState, button: GamepadButton) -> bool {
    raw.gamepads().into_iter().any(|id| {
        raw.gamepad_button_down(id, button) || raw.gamepad_button_just_pressed(id, button)
    })
}

/// The reading of an axis on the controller that is pushed furthest (with its sign), or 0.
fn strongest_axis(raw: &InputState, axis: GamepadAxis) -> f64 {
    raw.gamepads()
        .into_iter()
        .map(|id| raw.gamepad_axis(id, axis))
        .fold(0.0, |best: f64, value| {
            if value.abs() > best.abs() {
                value
            } else {
                best
            }
        })
}

/// The push of an axis towards `+1` (`positive`) or `-1`, from 0 up, on the controller pushed
/// furthest that way; 0 when no controller is on that side.
fn strongest_half(raw: &InputState, axis: GamepadAxis, positive: bool) -> f64 {
    raw.gamepads()
        .into_iter()
        .map(|id| raw.gamepad_axis(id, axis))
        .map(|value| if positive { value } else { -value })
        .fold(0.0, f64::max)
}

/// Whether the key is held, or went down this frame (a tap inside the frame counts).
fn key_held(raw: &InputState, key: Key) -> bool {
    raw.key_down(key) || raw.key_just_pressed(key)
}

/// Value of one binding for this frame. A key pressed and released inside the frame still
/// counts as active, so a quick tap is never lost. `claimed` holds the `(modifier, key)` of each
/// chord whose key went down under its modifier and is not yet released: those keys are the
/// chords', so the plain bindings do not read them.
fn binding_value(binding: &Binding, raw: &InputState, claimed: &[(Key, Key)]) -> f64 {
    let plain = |key| key_held(raw, key) && !claimed.iter().any(|&(_, k)| k == key);
    match *binding {
        Binding::Key(key) => pressed(plain(key)),
        Binding::Chord { modifier, key } => pressed(
            claimed.contains(&(modifier, key)) && key_held(raw, modifier) && key_held(raw, key),
        ),
        Binding::Mouse(button) => pressed(raw.mouse_down(button) || raw.mouse_just_pressed(button)),
        Binding::KeyPair { negative, positive } => {
            pressed(plain(positive)) - pressed(plain(negative))
        }
        Binding::MouseMotion { axis, scale } => axis_of(raw.mouse_delta(), axis) * scale,
        Binding::Scroll { axis, scale } => axis_of(raw.scroll(), axis) * scale,
        Binding::GamepadButton(button) => pressed(pad_button_held(raw, button)),
        Binding::GamepadAxis { axis, scale } => strongest_axis(raw, axis) * scale,
        Binding::GamepadHalfAxis {
            axis,
            positive,
            scale,
        } => strongest_half(raw, axis, positive) * scale,
        Binding::GamepadLost => pressed(!raw.gamepads_lost().is_empty()),
        Binding::GamepadButtonPair { negative, positive } => {
            pressed(pad_button_held(raw, positive)) - pressed(pad_button_held(raw, negative))
        }
    }
}

impl Input {
    /// Returns the id of an action, if any context defines it.
    #[must_use]
    pub fn id(&self, name: &str) -> Option<ActionId> {
        self.names
            .binary_search_by(|n| n.as_str().cmp(name))
            .ok()
            .and_then(|i| u16::try_from(i).ok())
            .map(ActionId)
    }

    /// Name of an action.
    #[must_use]
    pub fn name(&self, id: ActionId) -> Option<&str> {
        self.names.get(id.index()).map(String::as_str)
    }

    /// Number of actions.
    #[must_use]
    pub fn len(&self) -> usize {
        self.names.len()
    }

    /// Returns whether there are no actions.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    pub(crate) fn context_index(&self, name: &str) -> Result<usize> {
        self.contexts
            .iter()
            .position(|c| c.name == name)
            .ok_or_else(|| err!(UNKNOWN_CONTEXT, name = name))
    }

    /// Puts a context on top of the stack (moving it there if it was already active).
    ///
    /// # Errors
    /// `ATL-INPUT-0002` if no context has that name.
    pub fn activate(&mut self, name: &str) -> Result<()> {
        let index = self.context_index(name)?;
        self.stack.retain(|&i| i != index);
        self.stack.push(index);
        self.resolve();
        Ok(())
    }

    /// Takes a context off the stack (nothing happens if it was not active).
    ///
    /// # Errors
    /// `ATL-INPUT-0002` if no context has that name.
    pub fn deactivate(&mut self, name: &str) -> Result<()> {
        let index = self.context_index(name)?;
        self.stack.retain(|&i| i != index);
        self.resolve();
        Ok(())
    }

    /// Names of the active contexts, bottom first.
    pub fn active_contexts(&self) -> impl Iterator<Item = &str> + '_ {
        self.stack.iter().map(|&i| self.contexts[i].name.as_str())
    }

    /// Resolves every action against the active contexts: the topmost context that defines it
    /// wins, and a blocking context hides the actions it does not define from those below.
    pub(crate) fn resolve(&mut self) {
        for (name, slot) in self.names.iter().zip(&mut self.active) {
            *slot = None;
            for &index in self.stack.iter().rev() {
                let context = &self.contexts[index];
                if let Some(def) = context.map.actions.get(name) {
                    *slot = Some(def.clone());
                    break;
                }
                if context.blocks_lower {
                    break;
                }
            }
        }
    }

    /// Drops the chord keys that were released, then takes the key of every chord of the
    /// active actions that went down this frame while its modifier was held.
    fn claim_chord_keys(&mut self, raw: &InputState) {
        self.claimed.retain(|&(_, key)| key_held(raw, key));
        let chords = self.active.iter().flatten().flat_map(|def| &def.bindings);
        for binding in chords {
            if let Binding::Chord { modifier, key } = *binding {
                let taken = raw.key_just_pressed(key) && key_held(raw, modifier);
                if taken && !self.claimed.contains(&(modifier, key)) {
                    self.claimed.push((modifier, key));
                }
            }
        }
    }

    /// Reads the raw state of a new rendered frame and recomputes every action. An action is
    /// down while any of its bindings is active; its value is that of the strongest binding
    /// (the first one on a tie) after the dead zone.
    pub fn update(&mut self, raw: &InputState) {
        self.claim_chord_keys(raw);
        for (def, state) in self.active.iter().zip(&mut self.state) {
            let value = def.as_ref().map_or(0.0, |def| {
                let mut best = 0.0_f64;
                for binding in &def.bindings {
                    let candidate = binding_value(binding, raw, &self.claimed);
                    if candidate.abs() > best.abs() {
                        best = candidate;
                    }
                }
                deadzone::linear(best, def.deadzone)
            });
            let threshold = def
                .as_ref()
                .map_or(0.5, |def| def.threshold)
                .max(f64::MIN_POSITIVE);
            let down = value.abs() >= threshold;
            state.frame = Edges {
                pressed: down && !state.down,
                released: !down && state.down,
            };
            state.pending.pressed |= state.frame.pressed;
            state.pending.released |= state.frame.released;
            state.value = value;
            state.down = down;
        }
    }

    /// Starts a fixed simulation tick: the edges seen since the previous tick become visible
    /// to [`Input::fixed_just_pressed`] and [`Input::fixed_just_released`] for this tick only.
    /// Call it once at the start of every fixed tick (not at all in a frame that runs none).
    pub fn begin_fixed_tick(&mut self) {
        for state in &mut self.state {
            state.fixed = std::mem::take(&mut state.pending);
        }
    }

    fn state(&self, id: ActionId) -> ActionState {
        self.state.get(id.index()).copied().unwrap_or_default()
    }

    /// Value of the action this frame (0 when inactive; keys give 0 or 1, pairs `-1`, `0` or
    /// `1`, motion and scroll the amount times their scale).
    #[must_use]
    pub fn value(&self, id: ActionId) -> f64 {
        self.state(id).value
    }

    /// Returns whether the action is down this frame.
    #[must_use]
    pub fn down(&self, id: ActionId) -> bool {
        self.state(id).down
    }

    /// Returns whether the action went down in this rendered frame.
    #[must_use]
    pub fn just_pressed(&self, id: ActionId) -> bool {
        self.state(id).frame.pressed
    }

    /// Returns whether the action went up in this rendered frame.
    #[must_use]
    pub fn just_released(&self, id: ActionId) -> bool {
        self.state(id).frame.released
    }

    /// Returns whether the action went down at least once since the previous fixed tick. It is
    /// true on the first tick after a press and never again for that press; when several
    /// edges fall between two ticks (press, release, press) they collapse into this flag and
    /// [`Input::fixed_just_released`], whose order is not kept, but none is lost.
    #[must_use]
    pub fn fixed_just_pressed(&self, id: ActionId) -> bool {
        self.state(id).fixed.pressed
    }

    /// Returns whether the action went up at least once since the previous fixed tick (see
    /// [`Input::fixed_just_pressed`] for how edges between two ticks collapse).
    #[must_use]
    pub fn fixed_just_released(&self, id: ActionId) -> bool {
        self.state(id).fixed.released
    }

    /// Two-axis value from four actions (`neg_x`, `pos_x`, `neg_y`, `pos_y`) with a circular
    /// dead zone: the strengths are combined into a vector and limited to the unit circle.
    #[must_use]
    pub fn vector(
        &self,
        neg_x: ActionId,
        pos_x: ActionId,
        neg_y: ActionId,
        pos_y: ActionId,
        dead_zone: f64,
    ) -> (f64, f64) {
        let strength = |id| self.value(id).max(0.0);
        deadzone::circular(
            strength(pos_x) - strength(neg_x),
            strength(pos_y) - strength(neg_y),
            dead_zone,
        )
    }
}

#[cfg(test)]
mod gamepad_tests;
#[cfg(test)]
mod tests;

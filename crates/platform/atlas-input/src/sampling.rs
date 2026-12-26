//! The fixed-tick sample of an [`Input`] and run-time remapping.

use atlas_core::{err, Result};

use crate::action::Binding;
use crate::deadzone;
use crate::errors::UNKNOWN_ACTION;
use crate::input::Input;
use crate::tick::{ActionSample, TickInput};

impl Input {
    /// Starts fixed tick `tick` (as [`Input::begin_fixed_tick`]) and returns what its systems
    /// read: every action that is not at rest, with its value, whether it is held and the edges
    /// since the previous tick, and every vector that is not zero. Call it once per tick; the
    /// result depends only on the frames given to [`Input::update`] since the previous call.
    pub fn sample_tick(&mut self, tick: u64) -> TickInput {
        self.begin_fixed_tick();
        let mut out = TickInput::new(tick);
        for (name, state) in self.names.iter().zip(&self.state) {
            let sample = ActionSample {
                value: state.value,
                down: state.down,
                pressed: state.fixed.pressed,
                released: state.fixed.released,
            };
            if !sample.is_rest() {
                out.actions.insert(name.clone(), sample);
            }
        }
        for vector in &self.vectors {
            let (x, y) =
                deadzone::circular(out.value(&vector.x), out.value(&vector.y), vector.deadzone);
            if x != 0.0 || y != 0.0 {
                out.vectors.insert(vector.name.clone(), [x, y]);
            }
        }
        out
    }

    /// The bindings of `action` in `context`, or `None` when the context does not define it.
    ///
    /// # Errors
    /// `ATL-INPUT-0002` if no context has that name.
    pub fn bindings(&self, context: &str, action: &str) -> Result<Option<&[Binding]>> {
        let index = self.context_index(context)?;
        Ok(self.contexts[index]
            .map
            .actions
            .get(action)
            .map(|def| def.bindings.as_slice()))
    }

    /// Replaces the bindings of `action` in `context` (remapping at run time). The set of
    /// actions and their ids do not change; the new bindings count from the next
    /// [`Input::update`].
    ///
    /// # Errors
    /// `ATL-INPUT-0002` if no context has that name; `ATL-INPUT-0003` if the context does not
    /// define the action.
    pub fn rebind(&mut self, context: &str, action: &str, bindings: Vec<Binding>) -> Result<()> {
        let index = self.context_index(context)?;
        let entry = &mut self.contexts[index];
        let Some(def) = entry.map.actions.get_mut(action) else {
            return Err(err!(UNKNOWN_ACTION, context = context, action = action));
        };
        def.bindings = bindings;
        self.resolve();
        Ok(())
    }
}

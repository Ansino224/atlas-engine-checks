//! The state of a script for a saved game (SV-2, save-games design 19.4): its module variables
//! that are not `const`, by name.

use std::collections::BTreeMap;

use atlas_core::Result;
use atlas_lang::Value;
use atlas_vm::{GlobalCarry, Globals, Limits, Machine};

use super::{internal, ScriptSystem};

impl ScriptSystem {
    /// The module variables that are not `const`, in declaration order.
    ///
    /// # Errors
    /// `Internal` when the state of the script was lost (a call panicked inside the VM).
    pub fn state(&self) -> Result<Vec<(&str, Value)>> {
        let globals = self.code.globals.as_ref();
        let globals =
            globals.ok_or_else(|| internal("the module variables were lost".to_owned()))?;
        Ok(globals
            .values(&self.code.program)
            .filter(|(name, _)| !self.code.constants.contains(*name))
            .collect())
    }

    /// The module variables a load gives this script: its initialiser runs again, and each
    /// variable that `saved` holds under its name and with its type takes that value. Says what
    /// happened to each name; the script does not change until it is given them
    /// ([`put_state`](Self::put_state)).
    ///
    /// # Errors
    /// The refusals of the initialiser (none for a script that loaded).
    pub fn restored(&self, saved: &BTreeMap<String, Value>) -> Result<(Globals, GlobalCarry)> {
        let mut machine = Machine::new(&self.code.program, Limits::default())?;
        let carry = machine.restore_globals(saved, &self.code.constants);
        Ok((machine.into_globals(), carry))
    }

    /// Puts the module variables [`restored`](Self::restored) made of this script in place.
    pub fn put_state(&mut self, globals: Globals) {
        self.code.globals = Some(globals);
    }
}

//! The state of a script for a saved game (SV-2, save-games design 19.4): its module variables
//! that are not `const`, by name.

use std::collections::{BTreeMap, BTreeSet};
use std::marker::PhantomData;

use atlas_core::Result;
use atlas_lang::Value;
use atlas_vm::{GlobalCarry, Globals, Limits, Machine, SLOT_BYTES};

use super::{internal, Part, ProgramLanguage, ProgramSystem};
use crate::{ENTRY, PAUSED_ENTRY};

/// The names of the numbers of each variable that has several (`at.x` is `x` of `at`).
fn parts_by_variable<'a>(
    names: impl Iterator<Item = &'a str>,
) -> BTreeMap<&'a str, BTreeSet<&'a str>> {
    let mut variables: BTreeMap<_, BTreeSet<_>> = BTreeMap::new();
    for (name, part) in names.filter_map(|name| name.split_once('.')) {
        variables.entry(name).or_default().insert(part);
    }
    variables
}

impl<L: ProgramLanguage> ProgramSystem<L> {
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

    /// Gives each number of a value of several (`at.x`) of `saved` a type no such number has when
    /// this script's variable `at` is a value of another type, so that nothing of it is kept: a
    /// `Vec3` made of the numbers of a `Vec2` and a new one is a value nobody wrote.
    fn whole_or_none(&self, saved: &mut BTreeMap<String, Value>) {
        let globals = self.code.globals.as_ref();
        let own = globals
            .into_iter()
            .flat_map(|g| g.values(&self.code.program));
        let own = parts_by_variable(own.map(|(name, _)| name));
        let changed: Vec<String> = parts_by_variable(saved.keys().map(String::as_str))
            .iter()
            .filter(|(name, parts)| own.get(*name).is_some_and(|own| own != *parts))
            .flat_map(|(name, parts)| parts.iter().map(move |part| format!("{name}.{part}")))
            .collect();
        for name in changed {
            saved.insert(name, Value::Bool(false));
        }
    }

    /// The [`state`](Self::state) of another script, as this one takes it.
    pub(super) fn carried(&self, state: Vec<(&str, Value)>) -> BTreeMap<String, Value> {
        let values = state.into_iter().map(|(name, v)| (name.to_owned(), v));
        let mut values = values.collect();
        self.whole_or_none(&mut values);
        values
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
        let mut saved = saved.clone();
        self.whole_or_none(&mut saved);
        let carry = machine.restore_globals(&saved, &self.code.constants);
        Ok((machine.into_globals(), carry))
    }

    /// Puts the module variables [`restored`](Self::restored) made of this script in place.
    pub fn put_state(&mut self, globals: Globals) {
        self.code.globals = Some(globals);
    }

    /// Another script of the same program, with the same module variables and budgets.
    pub(crate) fn copy(&self) -> Self {
        Self {
            file: self.file.clone(),
            code: self.code.clone(),
            parts: self.parts.iter().map(Part::copy).collect(),
            exported: self.exported.clone(),
            behaviour: self.behaviour,
            language: PhantomData,
        }
    }

    /// The states of the pause the script has units for: `tick` and `tick_paused`.
    pub(crate) fn entries(&self) -> Vec<&'static str> {
        let any = |paused| self.parts.iter().any(|part| part.unit.paused == paused);
        let entries = [(ENTRY, any(false)), (PAUSED_ENTRY, any(true))];
        entries
            .into_iter()
            .filter(|(_, any)| *any)
            .map(|(name, _)| name)
            .collect()
    }

    /// The budgets of each call ([`limits`](Self::limits) sets them).
    pub(crate) fn call_limits(&self) -> Limits {
        self.code.limits
    }

    /// The bytes of its module variables and of their texts, `const` ones included.
    pub(crate) fn state_bytes(&self) -> u64 {
        let globals = self.code.globals.as_ref();
        globals.map_or(0, |g| {
            g.values(&self.code.program).count() as u64 * SLOT_BYTES + g.text_bytes() as u64
        })
    }
}

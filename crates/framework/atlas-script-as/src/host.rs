//! The `.as` scripts behind the trait every script language shares ([`ScriptHost`]).

use std::any::Any;
use std::collections::BTreeMap;

use atlas_core::{AtlasError, Diagnostic, Result};
use atlas_ecs::{JobSystem, World};
use atlas_reflect::TypeRegistry;
use atlas_script::{
    load_as, Bindings, Budgets, Carry, EntitySinks, Frame, Language, ScriptFailure, ScriptHost,
    ScriptState, StateError,
};
use atlas_vm::Limits;

use crate::ScriptSystem;

/// The Atlas script: the `.as` files.
pub const LANGUAGE: Language = Language {
    name: "Atlas script",
    extension: "as",
    version: "L1",
    sandboxed: true,
    deterministic: true,
    load: load_as::<ScriptSystem>,
}; // fixed: what the language of this crate is

impl ScriptHost for ScriptSystem {
    fn load(file: &str, text: &str, bindings: &Bindings, budgets: &Budgets) -> Result<Self> {
        let default = Limits::default();
        let limits = Limits {
            steps: budgets.steps.unwrap_or(default.steps),
            memory: budgets.memory.unwrap_or(default.memory),
            depth: budgets.depth.unwrap_or(default.depth),
            ..default
        };
        Ok(Self::load(file, text, bindings)?.limits(limits))
    }

    fn language(&self) -> &'static Language {
        &LANGUAGE
    }

    fn file(&self) -> &str {
        self.file()
    }

    fn entries(&self) -> Vec<&'static str> {
        self.entries()
    }

    fn reads(&self) -> Vec<&str> {
        self.reads()
    }

    fn writes(&self) -> Vec<&str> {
        self.writes()
    }

    fn writes_only_its_entity(&self) -> bool {
        self.writes_only_its_entity()
    }

    fn run_tick(
        &mut self,
        jobs: &JobSystem,
        world: &mut World,
        types: &TypeRegistry,
        frame: &Frame<'_>,
        sinks: EntitySinks<'_>,
    ) -> Vec<ScriptFailure> {
        self.run_on(jobs, world, types, frame, sinks)
    }

    fn saved_state(&self) -> std::result::Result<ScriptState, StateError> {
        let variables = self.state().map_err(StateError::Failed)?;
        let owned = variables
            .into_iter()
            .map(|(n, value)| (n.to_owned(), value));
        Ok(ScriptState::Variables(owned.collect()))
    }

    /// None: every variable of the file that is not `const` is in the state.
    fn unsaved_places(&self) -> Vec<Diagnostic> {
        Vec::new()
    }

    fn with_state(
        &self,
        saved: Option<&ScriptState>,
    ) -> Result<Option<(Box<dyn ScriptHost>, Carry)>> {
        let variables: BTreeMap<_, _> = match saved {
            None => BTreeMap::new(),
            Some(ScriptState::Variables(list)) => list.iter().cloned().collect(),
            Some(ScriptState::Globals(_)) => return Ok(None),
        };
        let (globals, carry) = self.restored(&variables)?;
        let mut script = self.copy();
        script.put_state(globals);
        Ok(Some((Box::new(script), carry.into())))
    }

    fn take_over(&mut self, old: &dyn ScriptHost) -> Result<Carry> {
        let any: &dyn Any = old;
        let old = any.downcast_ref::<Self>().ok_or_else(|| {
            let (file, language) = (old.file(), old.language().name);
            AtlasError::Internal(format!("`{file}` is a script of the host {language}"))
        })?;
        self.keep_state_of(old).map(Carry::from)
    }

    fn budgets(&self) -> Budgets {
        let limits = self.call_limits();
        Budgets {
            steps: Some(limits.steps),
            memory: Some(limits.memory),
            depth: Some(limits.depth),
        }
    }

    fn memory_used(&self) -> u64 {
        self.state_bytes()
    }
}

//! The language of the `.as` files, for the runner every language with programs shares
//! ([`ProgramSystem`]).

use atlas_core::Result;
use atlas_script::{
    load_as, Bindings, CheckedScript, Language, OwnComponent, ProgramLanguage, ProgramSystem, Unit,
    ENTRY, PAUSED_ENTRY,
};

use crate::sema::compile_with;

/// The Atlas script: the `.as` files.
pub const LANGUAGE: Language = Language {
    name: "Atlas script",
    extension: "as",
    version: "L1",
    sandboxed: true,
    deterministic: true,
    load: load_as::<ScriptSystem>,
}; // fixed: what the language of this crate is

/// The language, for [`ScriptSystem`].
#[derive(Debug)]
pub struct AngelScript;

/// A loaded `.as` script, ready to run as a system.
pub type ScriptSystem = ProgramSystem<AngelScript>;

impl ProgramLanguage for AngelScript {
    fn language() -> &'static Language {
        &LANGUAGE
    }

    fn check(file: &str, text: &str, bindings: &Bindings) -> Result<CheckedScript> {
        let mut compiled = compile_with(file, text, bindings);
        let views = std::mem::take(&mut compiled.views);
        let (constants, exported) = (
            std::mem::take(&mut compiled.constants),
            std::mem::take(&mut compiled.fields),
        );
        let behaviour = compiled.behaviour;
        let module = compiled.into_module()?;
        let has = |name: &str| module.functions.iter().any(|f| f.name == name);
        // A file with neither is refused as one without `tick`.
        let entries = [(ENTRY, false), (PAUSED_ENTRY, true)].into_iter();
        let units = entries
            .filter(|(name, paused)| has(name) || !paused && !has(PAUSED_ENTRY))
            .map(|(name, paused)| Unit {
                entry: name.to_owned(),
                paused,
                views: views.clone(),
                component: behaviour.then_some(0),
                ..Unit::default()
            });
        Ok(CheckedScript {
            units: units.collect(),
            constants,
            components: behaviour
                .then(|| OwnComponent::of_file(file, exported))
                .into_iter()
                .collect(),
            module,
        })
    }
}

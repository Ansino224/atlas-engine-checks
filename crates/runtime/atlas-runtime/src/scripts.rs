//! The Atlas scripts of a project run (ADR 0047 decision 2; ADR 0041 level (b)).
//!
//! The `.as` files of the project (feature `scripts`; `atlas_project::script_files`: the settings'
//! list, or every file under `scripts/`) and its `.ats` files (feature `ats`;
//! `atlas_project::ats_files`) are compiled at load by `atlas-script-as` and `atlas-script-ats`
//! against the reflected components of the run (`LocalTransform`, the camera and physics
//! components, the project's own), in one order whatever the language of each, and each becomes the system `script:<path>`, after the project's systems and before
//! transform propagation. A script that does not compile, or writes a component its tick
//! declares read-only, refuses the project at load with its code. At run time each call has the
//! budgets of `atlas_vm::Limits::default`; a call that fails is a diagnostic with its own code
//! (`ATL-SCR-*`), the script's path and the entity's scene id, and the run goes on: the entity
//! keeps what it had, the other entities and systems run. The system is the one of every
//! language (`script_sinks.rs`).
//!
//! With the game interface (feature `game-ui`), `ui_event("name")` reads a button's event and
//! `ui_show`/`ui_hide` set the `visible` of the screen's `UiScreen` components after the call.

use std::sync::Arc;

use atlas_core::Result;
use atlas_project::Manifest;
use atlas_reflect::TypeRegistry;
use atlas_script::Language;
use atlas_sim::Simulation;

use crate::content::ContentSource;
use crate::script_sinks::{add_languages, Screens};

/// The compiled languages of this build.
const LANGUAGES: &[&Language] = &[
    #[cfg(feature = "scripts")]
    &atlas_script_as::LANGUAGE,
    &atlas_script_ats::LANGUAGE,
]; // fixed: one for each language feature

/// Adds the `.as` and `.ats` scripts of the project in `source` to `sim`, bound to the components of
/// `types` ([`run_types`](crate::script_sinks::run_types)). Returns how many.
///
/// # Errors
/// As [`add_languages`].
pub(crate) fn add_scripts(
    source: &dyn ContentSource,
    manifest: &Manifest,
    types: &Arc<TypeRegistry>,
    screens: &Screens,
    sim: &mut Simulation,
) -> Result<usize> {
    let types = || Ok(Arc::clone(types));
    add_languages(source, manifest, LANGUAGES, types, screens, sim)
}

#[cfg(test)]
#[cfg(feature = "scripts")]
mod tests {
    use atlas_script::Bindings;
    use atlas_script_as::ScriptSystem;
    use atlas_sim::{SimConfig, Simulation, System};

    use crate::script_sinks::{declared, run_types};
    use atlas_reflect::{reflect, TypeRegistry};
    use atlas_scene::LocalTransform;

    #[derive(Clone, Debug, Default)]
    struct Heat {
        level: f64,
    }
    reflect!(Heat { level: f64 });

    #[derive(Clone, Debug, Default)]
    struct Glow {
        level: f64,
    }
    reflect!(Glow { level: f64 });

    /// The stages of a script, then of systems that read `Heat`, `Glow` and `LocalTransform`.
    fn stages(text: &str) -> Vec<usize> {
        let mut types = TypeRegistry::new();
        types.register_component::<Heat>().unwrap();
        types.register_component::<Glow>().unwrap();
        let types = run_types(types).unwrap();
        let script = ScriptSystem::load("a.as", text, &Bindings::from_registry(&types)).unwrap();
        let mut sim = Simulation::new(SimConfig::default()).unwrap();
        sim.add(declared(&script, &types)(System::new(
            "script:a.as",
            |_| Ok(()),
        )));
        sim.add(System::new("heat", |_| Ok(())).reads::<Heat>());
        sim.add(System::new("glow", |_| Ok(())).reads::<Glow>());
        sim.add(System::new("place", |_| Ok(())).reads::<LocalTransform>());
        let schedule = sim.schedule().unwrap();
        assert!(
            schedule.ambiguities().is_empty(),
            "a script keeps its place"
        );
        (0..4).map(|i| schedule.stage_of(i)).collect()
    }

    #[test]
    fn a_script_of_its_own_entity_declares_what_it_touches_and_any_other_one_everything() {
        let own = "void tick(const Heat& h, Glow& g) { g.level = h.level; }";
        // Its rotations are repaired after it, so it writes the transforms as well.
        assert_eq!(stages(own), [0, 0, 1, 1]);
        let moves = "void tick(LocalTransform& t) { t.translation.x = 1.0; }";
        assert_eq!(stages(moves), [0, 0, 0, 1]);
        let more = "double n = 0.0; void tick(Glow& g) { n += 1.0; g.level = n; }";
        assert_eq!(stages(more), [0, 1, 1, 1]);
    }
}

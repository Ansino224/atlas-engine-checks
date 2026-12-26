//! The Lua scripts of a project run (ADR 0047, amendment of 2026-11-28; ADR 0041 level (b)).
//!
//! The `.lua` files of the project (`atlas_project::lua_files`: the `.lua` entries of the
//! settings' list, or every `.lua` file under `scripts/`) are loaded by `atlas-script-lua` in its
//! deterministic sandbox against the reflected components of the run, and each becomes the
//! system `script:<path>`, after the project's systems and the `.as` and `.ats` scripts and before transform
//! propagation. A script the sandbox refuses, or whose `access` names a component that is not
//! bound, refuses the project at load with its code (`ATL-LUA-*`). At run time each call has the
//! budgets of `atlas_script_lua::LuaLimits::default`; a call that fails is a diagnostic with its
//! own code, the script's path and the entity's scene id, and the run goes on: the entity keeps
//! what it had, the other entities and systems run. A project without `.lua` files creates no Lua
//! state. With the game interface (feature `game-ui`), `ui_event("name")` reads a button's event
//! and `ui_show`/`ui_hide` set the `visible` of the screen's `UiScreen` components after the
//! script ran, as for the `.as` scripts. The system is the one of every language
//! (`script_sinks.rs`).

use atlas_core::Result;
use atlas_project::Manifest;
use atlas_reflect::TypeRegistry;
use atlas_script_lua::LANGUAGE;
use atlas_sim::Simulation;

use crate::content::ContentSource;
use crate::script_sinks::{add_languages, run_types, Screens};

/// Whether the scripts collect their garbage after each call (the leak checks read the memory
/// then).
#[cfg(test)]
pub(crate) static COLLECT: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Collects the garbage of `script`, if it is a Lua script and [`COLLECT`] says so.
#[cfg(test)]
pub(crate) fn collect(script: &dyn atlas_script::ScriptHost) -> Result<()> {
    let script: &dyn std::any::Any = script;
    match script.downcast_ref::<atlas_script_lua::LuaSystem>() {
        Some(lua) if COLLECT.load(std::sync::atomic::Ordering::Relaxed) => lua.collect_garbage(),
        _ => Ok(()),
    }
}

/// Adds the Lua scripts of the project in `source` to `sim`, after its `.as` and `.ats` ones, bound to the
/// components of `types` (with the maths types and `LocalTransform` added). Returns how many.
///
/// # Errors
/// As [`add_languages`].
pub(crate) fn add_lua_scripts(
    source: &dyn ContentSource,
    manifest: &Manifest,
    types: TypeRegistry,
    screens: &Screens,
    sim: &mut Simulation,
) -> Result<usize> {
    let types = || run_types(types);
    add_languages(source, manifest, &[&LANGUAGE], types, screens, sim)
}

#[cfg(all(test, feature = "game-ui"))]
#[path = "lua_ui_tests.rs"]
mod ui_tests;

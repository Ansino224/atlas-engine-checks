//! Lua scripts as systems of a project run (ADR 0047, amendment of 2026-11-28; ADR 0041 level
//! (b)).
//!
//! The `.lua` files of the project (`atlas_project::lua_files`: the `.lua` entries of the
//! settings' list, or every `.lua` file under `scripts/`) are loaded by `atlas-script-lua` in its
//! deterministic sandbox against the reflected components of the run, and each becomes the
//! system `script:<path>`, after the project's systems and the `.as` scripts and before transform
//! propagation. A script the sandbox refuses, or whose `access` names a component that is not
//! bound, refuses the project at load with its code (`ATL-LUA-*`). At run time each call has the
//! budgets of `atlas_script_lua::LuaLimits::default`; a call that fails is a diagnostic with its
//! own code, the script's path and the entity's scene id, and the run goes on: the entity keeps
//! what it had, the other entities and systems run. A project without `.lua` files creates no Lua
//! state. With the game interface (feature `game-ui`), `ui_event("name")` reads a button's event
//! and `ui_show`/`ui_hide` set the `visible` of the screen's `UiScreen` components after the
//! script ran, as for the `.as` scripts.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use atlas_core::{Diagnostic, Result};
use atlas_input::TickInput;
use atlas_project::Manifest;
use atlas_reflect::TypeRegistry;
use atlas_scene::LocalTransform;
use atlas_script_as::{register_math, ActionState, Bindings, Frame, ScriptFailure};
use atlas_script_lua::LuaSystem;
use atlas_sim::{Simulation, System};

use crate::content::{read_text, ContentSource};
use crate::project::SceneId;

/// The prefix of a script system's name, before the script's path (the same as the `.as`
/// scripts': a system is named by its file, whatever its language).
const SYSTEM_PREFIX: &str = "script:"; // fixed: the name other systems order against

/// Whether the scripts collect their garbage after each call (the leak checks read the memory
/// then).
#[cfg(test)]
pub(crate) static COLLECT: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

#[cfg(test)]
fn collect(script: &LuaSystem) -> Result<()> {
    if COLLECT.load(std::sync::atomic::Ordering::Relaxed) {
        script.collect_garbage()?;
    }
    Ok(())
}

/// The state of the action `name` in the tick's input (at rest without one).
fn action(input: Option<&TickInput>, name: &str) -> ActionState {
    let sample = input.map(|i| i.action(name)).unwrap_or_default();
    ActionState {
        value: sample.value,
        down: sample.down,
        pressed: sample.pressed,
        released: sample.released,
    }
}

/// A failed call as a diagnostic: its own code, with the system, the tick and the entity (by
/// scene id) in its context, and the subject `system:<name>/<entity>`.
fn diagnostic(
    failure: &ScriptFailure,
    system: &str,
    tick: u64,
    world: &atlas_ecs::World,
) -> Diagnostic {
    let mut subject = format!("system:{system}");
    let mut diagnostic = failure
        .error
        .to_diagnostic()
        .with_context("system", system.to_owned())
        .with_context("tick", tick.to_string());
    if let Some(entity) = failure.entity {
        let id = world.get::<SceneId>(entity).map_or_else(
            || format!("{}v{}", entity.index(), entity.generation()),
            |id| id.0.clone(),
        );
        subject = format!("{subject}/{id}");
        diagnostic = diagnostic.with_context("entity", id);
    }
    diagnostic.with_subject(subject)
}

/// Loads the Lua scripts of the project in `source` and adds one system per script to `sim`, bound
/// to the components of `types` (with the maths types and `LocalTransform` added), with the
/// interface's `screens` (document name to project path; `None` when the run has no interface)
/// for `ui_show` and `ui_hide`, as the `.as` scripts have. Returns how many.
///
/// # Errors
/// The errors of `atlas_project::lua_files`; `ATL-PROJECT-0005` when a script cannot be read;
/// the refusals of `LuaSystem::load` (`ATL-LUA-*`, naming the script).
pub(crate) fn add_lua_scripts(
    source: &dyn ContentSource,
    manifest: &Manifest,
    mut types: TypeRegistry,
    screens: Option<&Arc<BTreeMap<String, String>>>,
    sim: &mut Simulation,
) -> Result<usize> {
    #[cfg(not(feature = "game-ui"))]
    let _ = screens;
    let files = crate::content::script_files(source, manifest, ".lua")?;
    if files.is_empty() {
        return Ok(0);
    }
    register_math(&mut types)?;
    types.register_component::<LocalTransform>()?;
    let bindings = Bindings::from_registry(&types);
    let types = Arc::new(types);
    #[cfg(any(feature = "live-reload", feature = "saves"))]
    let mut slots = BTreeMap::new();
    for file in &files {
        let text = read_text(source, file)?;
        let script = LuaSystem::load(file, &text, &bindings)?;
        #[cfg(feature = "saves")]
        for warning in atlas_script_lua::held_locals(file, &text) {
            sim.diagnostics.report(warning);
        }
        let script = Arc::new(Mutex::new(script));
        #[cfg(any(feature = "live-reload", feature = "saves"))]
        slots.insert(file.clone(), Arc::clone(&script));
        let types = Arc::clone(&types);
        let name = format!("{SYSTEM_PREFIX}{file}");
        #[cfg(feature = "game-ui")]
        let screens = screens.cloned();
        sim.add(System::new(name.clone(), move |ctx| {
            // Taken out first: the sounds and saves below borrow the resources.
            let values = crate::game_state::ScriptValues::take(ctx.resources);
            let taken = crate::script_sinks::Taken::take(ctx, &name);
            #[cfg(feature = "audio")]
            let mut commands = ctx.resources.remove::<atlas_audio::SoundCommands>();
            #[cfg(feature = "audio")]
            let book = ctx.resources.get::<atlas_audio::SoundBook>();
            #[cfg(feature = "audio")]
            let sounds = commands
                .as_mut()
                .map(|c| crate::script_sounds::ScriptSounds::new(c, book, ctx.diagnostics, &name));
            #[cfg(feature = "saves")]
            let saves = crate::saves::ScriptSaves::new(ctx.resources, ctx.diagnostics, &name);
            let input = ctx.resources.get::<TickInput>();
            let actions = |name: &str| action(input, name);
            #[cfg(feature = "game-ui")]
            let requests = screens
                .as_deref()
                .map(|names| crate::game_ui::ScreenRequests::new(names, ctx.world));
            let frame = Frame {
                dt: ctx.dt,
                actions: &actions,
                #[cfg(feature = "game-ui")]
                screens: requests
                    .as_ref()
                    .map(|r| r as &dyn atlas_script_as::UiScreens),
                #[cfg(not(feature = "game-ui"))]
                screens: None,
                #[cfg(feature = "audio")]
                sounds: sounds.as_ref().map(|s| s as &dyn atlas_script_as::Sounds),
                #[cfg(not(feature = "audio"))]
                sounds: None,
                #[cfg(feature = "saves")]
                saves: saves.as_ref().map(|s| s as &dyn atlas_script_as::Saves),
                #[cfg(not(feature = "saves"))]
                saves: None,
            };
            let mut script = crate::script_state::lock(&script);
            let sinks = crate::script_sinks::ScriptSinks::new(ctx.resources, &values, &taken);
            let failures = script.run_with_sinks(ctx.world, &types, &frame, sinks.entity());
            #[cfg(test)]
            collect(&script)?;
            let calls = sinks.into_calls();
            taken.put(ctx.resources);
            for failure in failures {
                let diagnostic = diagnostic(&failure, &name, ctx.tick, ctx.world);
                ctx.diagnostics.report(diagnostic);
            }
            crate::rotations::renormalize_written(ctx.world)?;
            calls.finish(ctx.resources);
            values.put(ctx.resources);
            #[cfg(feature = "game-ui")]
            if let Some(requests) = requests {
                requests.apply(ctx.world);
            }
            #[cfg(feature = "audio")]
            if let Some(commands) = commands {
                ctx.resources.insert(commands);
            }
            #[cfg(feature = "saves")]
            if let Some(saves) = saves {
                saves.finish(ctx.resources);
            }
            Ok(())
        }));
    }
    #[cfg(feature = "saves")]
    crate::script_state::hold(&mut sim.resources, |states| states.lua.clone_from(&slots));
    #[cfg(feature = "live-reload")]
    sim.resources.insert(crate::live::Slots {
        bindings: Arc::new(bindings),
        scripts: slots,
    });
    Ok(files.len())
}

#[cfg(all(test, feature = "game-ui"))]
#[path = "lua_ui_tests.rs"]
mod ui_tests;

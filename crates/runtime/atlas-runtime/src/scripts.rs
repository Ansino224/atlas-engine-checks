//! Scripts as systems of a project run (ADR 0047 decision 2; ADR 0041 level (b)).
//!
//! The `.as` files of the project (`atlas_project::script_files`: the settings' list, or every
//! file under `scripts/`) are compiled at load by `atlas-script-as` against the reflected
//! components of the run (`LocalTransform`, the camera and physics components, the project's
//! own) and each becomes the system `script:<path>`, after the project's systems and before
//! transform propagation. A script that does not compile, or writes a component its tick
//! declares read-only, refuses the project at load with its code. At run time each call has the
//! budgets of `atlas_vm::Limits::default`; a call that fails is a diagnostic with its own code
//! (`ATL-SCR-*`), the script's path and the entity's scene id, and the run goes on: the entity
//! keeps what it had, the other entities and systems run.
//!
//! With the game interface (feature `game-ui`), `ui_event("name")` reads a button's event and
//! `ui_show`/`ui_hide` set the `visible` of the screen's `UiScreen` components after the call.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use atlas_core::{Diagnostic, Result};
use atlas_input::TickInput;
use atlas_project::Manifest;
use atlas_reflect::TypeRegistry;
use atlas_scene::LocalTransform;
use atlas_script_as::{register_math, ActionState, Bindings, Frame, ScriptFailure, ScriptSystem};
use atlas_sim::{Simulation, System};

use crate::content::{read_text, ContentSource};
use crate::project::SceneId;

/// The prefix of a script system's name, before the script's path.
pub const SCRIPT_SYSTEM_PREFIX: &str = "script:"; // fixed: a public name other systems order against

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
    // The hub counts a repeat of the same code and subject as one entry: one line per script
    // and entity until the lines are read.
    diagnostic.with_subject(subject)
}

/// The game interface's screens by name (document name to project path), for `ui_show` and
/// `ui_hide`; `None` when the run has no interface.
pub(crate) type Screens = Option<Arc<BTreeMap<String, String>>>;

/// The reflected types of a run: the project's components with the maths types and
/// `LocalTransform` added, shared by the scripts and the game interface.
///
/// # Errors
/// A name registered twice by different types.
pub(crate) fn run_types(mut types: TypeRegistry) -> Result<Arc<TypeRegistry>> {
    register_math(&mut types)?;
    types.register_component::<LocalTransform>()?;
    Ok(Arc::new(types))
}

/// Loads the scripts of the project in `source` and adds one system per script to `sim`, bound to
/// the components of `types` (see [`run_types`]), with the interface's `screens`. Returns how
/// many.
///
/// # Errors
/// The errors of `atlas_project::script_files`; `ATL-PROJECT-0005` when a script cannot be read;
/// the refusals of `ScriptSystem::load` (the first diagnostic of the script, with its path).
pub(crate) fn add_scripts(
    source: &dyn ContentSource,
    manifest: &Manifest,
    types: &Arc<TypeRegistry>,
    screens: &Screens,
    sim: &mut Simulation,
) -> Result<usize> {
    #[cfg(not(feature = "game-ui"))]
    let _ = screens;
    let files = crate::content::script_files(source, manifest, ".as")?;
    if files.is_empty() {
        return Ok(0);
    }
    let bindings = Bindings::from_registry(types);
    #[cfg(any(feature = "live-reload", feature = "saves"))]
    let mut slots = std::collections::BTreeMap::new();
    for file in &files {
        let text = read_text(source, file)?;
        let script = ScriptSystem::load(file, &text, &bindings)?;
        let script = Arc::new(Mutex::new(script));
        #[cfg(any(feature = "live-reload", feature = "saves"))]
        slots.insert(file.clone(), Arc::clone(&script));
        let types = Arc::clone(types);
        let name = format!("{SCRIPT_SYSTEM_PREFIX}{file}");
        #[cfg(feature = "game-ui")]
        let screens = screens.clone();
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
    crate::script_state::hold(&mut sim.resources, |states| {
        states.compiled.clone_from(&slots);
    });
    #[cfg(feature = "live-reload")]
    sim.resources.insert(crate::live::Slots {
        bindings: Arc::new(bindings),
        scripts: slots,
    });
    Ok(files.len())
}

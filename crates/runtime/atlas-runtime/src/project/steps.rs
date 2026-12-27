//! The steps of building a run, in order. A run feature is one function here and one line in
//! [`STEPS`] behind its `cfg`; the order is part of the schedule, the load warnings and the
//! first error a broken project reports, so a new step goes where its inputs exist.

use atlas_core::Result;

use super::build::RunBuild;
use super::names::orphan_lines;
use crate::scene_draw;
use crate::scene_lights::SceneLights;

/// One step of building a run.
pub(super) type Step = fn(&mut RunBuild) -> Result<()>;

/// The steps of every run, in order.
pub(super) const STEPS: &[Step] = &[
    pointer,
    #[cfg(feature = "saves")]
    saves,
    project_systems,
    #[cfg(feature = "ats")]
    script_types,
    #[cfg(feature = "game-ui")]
    game_ui,
    #[cfg(feature = "ats")]
    scripts,
    #[cfg(feature = "lua")]
    lua,
    #[cfg(any(feature = "ats", feature = "lua"))]
    behaviours,
    spawns,
    #[cfg(feature = "anim")]
    anim,
    #[cfg(feature = "physics")]
    physics,
    #[cfg(feature = "nav")]
    nav,
    engine_systems,
    scene_parts,
    #[cfg(feature = "audio")]
    audio,
    #[cfg(feature = "game-ui")]
    game_ui_warnings,
    #[cfg(feature = "saves")]
    save_kinds,
];

/// Saves (see [`saves`](crate::saves)): the save and load system of the run.
#[cfg(feature = "saves")]
fn saves(b: &mut RunBuild) -> Result<()> {
    let manifest = &b.settings.manifest;
    let folder = b.project.saves_folder.as_ref().unwrap_or(&b.data.saves);
    let mut slots =
        atlas_save::SaveSlots::new(folder, &manifest.name).with_max_size(b.settings.save_ceiling);
    if let Some(id) = &manifest.id {
        slots = slots.with_id(id);
    }
    if let Some(old) = &manifest.old_name {
        slots = slots.with_old_name(old);
    }
    // The first run of the game took them.
    let old = b.data.old.as_ref().filter(|_| b.project.scene.is_none());
    if let (None, Some(old)) = (&b.project.saves_folder, old) {
        // The game starts without them; they are still in the old folder for the next start.
        match slots.adopt(&old.join(crate::content::USER_SAVES)) {
            Ok(0) => {}
            // Nothing in them says which game of that name wrote them (L-runner-11).
            Ok(count) => b.pending.push(format!(
                "atlas run: copied {count} saved game{} of the folder `{}`, from before this game had an id; other games called so may have written some of them",
                if count == 1 { "" } else { "s" },
                manifest.old_name.as_deref().unwrap_or_default()
            )),
            Err(error) => b.pending.push(format!(
                "atlas run: warning: the saves of before are not all here yet: {error}"
            )),
        }
    }
    // The person who plays an export can do nothing about its id, and a test keeps no save.
    let development = b.data.settings.is_none() && b.project.saves_folder.is_none();
    let no_id = manifest.require_id().err().filter(|_| development);
    crate::saves::add_saves(&mut b.sim, &b.project.save_types, slots, no_id.as_ref())?;
    let declared = std::mem::take(&mut b.project.resources);
    b.sim.resources.insert(declared);
    Ok(())
}

/// The project's save kinds, after every part of the run is there: a load of one starts from the
/// state of the run at this point, and so does a restart. A project with neither has nothing to
/// do.
#[cfg(feature = "saves")]
fn save_kinds(b: &mut RunBuild) -> Result<()> {
    if let Some((file, kinds)) = b.settings.save_kinds.take() {
        let other = b.project.scene.is_some();
        crate::chosen_state::add_kinds(&mut b.sim, &file, kinds, (&b.scene.path, other))?;
    }
    #[cfg(any(feature = "ats", feature = "lua"))]
    crate::restart::keep_start(&mut b.sim);
    Ok(())
}

/// The mouse pointer the scripts hold, shared with the window or view ([`crate::pointer`]).
#[expect(
    clippy::unnecessary_wraps,
    reason = "every step has the signature of `Step`"
)]
fn pointer(b: &mut RunBuild) -> Result<()> {
    b.sim
        .resources
        .insert(crate::pointer::PointerShared(std::sync::Arc::new(
            crate::pointer::PointerShare::releasing(&b.settings.pointer_releases),
        )));
    Ok(())
}

/// The group of the game's world (`super::WORLD_GROUP`, stopped while the game is paused) with
/// the count of its steps, then the project's own systems, in the order it added them.
fn project_systems(b: &mut RunBuild) -> Result<()> {
    b.sim
        .add_group(atlas_sim::SystemGroup::new(super::WORLD_GROUP))?;
    atlas_sim::add_world_steps(&mut b.sim, super::WORLD_GROUP);
    let systems = std::mem::take(&mut b.project.systems);
    b.systems += systems.len();
    for system in systems {
        b.sim.add(system);
    }
    Ok(())
}

/// The components the project's scripts and its game interface bind to.
#[cfg(feature = "ats")]
fn script_types(b: &mut RunBuild) -> Result<()> {
    b.types = crate::script_sinks::run_types(std::mem::take(&mut b.project.types))?;
    Ok(())
}

/// The game interface of the scene's `UiScreen` entities (scripts show and hide its screens).
#[cfg(feature = "game-ui")]
fn game_ui(b: &mut RunBuild) -> Result<()> {
    let resources = &b.project.ui_resources;
    b.ui = crate::game_ui::load(b.source.as_ref(), &b.sim, b.types.clone(), resources)?;
    Ok(())
}

/// The names of the interface's screens, for the scripts.
#[cfg(feature = "game-ui")]
fn screens(b: &RunBuild) -> crate::script_sinks::Screens {
    b.ui.as_ref().map(crate::game_ui::RunUi::names)
}

/// No interface: the scripts have no screens.
#[cfg(all(not(feature = "game-ui"), any(feature = "ats", feature = "lua")))]
fn screens(_: &RunBuild) -> crate::script_sinks::Screens {
    None
}

/// The project's `.as` and `.ats` scripts, one system each.
#[cfg(feature = "ats")]
fn scripts(b: &mut RunBuild) -> Result<()> {
    let screens = screens(b);
    let manifest = &b.settings.manifest;
    let source = b.source.as_ref();
    b.systems += crate::scripts::add_scripts(source, manifest, &b.types, &screens, &mut b.sim)?;
    Ok(())
}

/// The project's `.lua` scripts, one system each.
#[cfg(feature = "lua")]
fn lua(b: &mut RunBuild) -> Result<()> {
    let screens = screens(b);
    let types = std::mem::take(&mut b.project.lua_types);
    let manifest = &b.settings.manifest;
    let sim = &mut b.sim;
    let source = b.source.as_ref();
    b.systems += crate::lua::add_lua_scripts(source, manifest, types, &screens, sim)?;
    Ok(())
}

/// The behaviour scripts the entities of the scene carry, with their values.
#[cfg(any(feature = "ats", feature = "lua"))]
fn behaviours(b: &mut RunBuild) -> Result<()> {
    crate::script_components::attach(&b.scene.document, &mut b.sim)
}

/// The spawns of the run (SPN-3, [`crate::spawns`]) when the project has prefabs: the
/// registry of its components with the drawn ones (`Look`, `Mesh`, `Light`), which a spawned
/// entity carries. A project without prefabs has no spawns and no step for them.
#[expect(
    clippy::unnecessary_wraps,
    reason = "every step has the signature of `Step`"
)]
fn spawns(b: &mut RunBuild) -> Result<()> {
    let (library, known) = std::mem::take(&mut b.scene.library).into_parts();
    if known.is_empty() {
        return Ok(());
    }
    let mut registry = std::mem::take(&mut b.project.registry);
    let mut names = b.project.names.clone();
    // The drawn components but `Environment`, a property of the scene refused in a prefab.
    let drawn = [
        registry.register::<atlas_scene::Look>().map(|_| "Look"),
        registry.register::<atlas_scene::Mesh>().map(|_| "Mesh"),
        registry.register::<atlas_scene::Light>().map(|_| "Light"),
    ];
    names.extend(drawn.into_iter().flatten());
    let spawns = crate::spawns::Spawns::new(registry, names, library, known);
    #[cfg(any(feature = "ats", feature = "lua"))]
    let spawns = spawns.with_scripts(b.sim.resources.get().cloned().unwrap_or_default());
    crate::spawns::add_spawns(&mut b.sim, spawns);
    Ok(())
}

/// The animators of the scene: their skeletons and clips, a warning line per animator that
/// cannot play, and the system that plays them.
#[cfg(feature = "anim")]
fn anim(b: &mut RunBuild) -> Result<()> {
    b.pending
        .extend(crate::anim::add_anim(&b.source, &mut b.sim)?);
    Ok(())
}

/// The physics world with the project's physics settings and its systems.
#[cfg(feature = "physics")]
fn physics(b: &mut RunBuild) -> Result<()> {
    let prefabs = b.sim.resources.get_mut::<crate::spawns::Spawns>();
    let mut prefabs = prefabs
        .map(crate::spawns::Spawns::sample_world)
        .unwrap_or_default();
    let source = b.source.as_ref();
    crate::physics::add_physics(&mut b.sim, &b.settings.physics, source, &mut prefabs)
}

/// The path followers of the scene, between the physics step and the characters.
#[cfg(feature = "nav")]
fn nav(b: &mut RunBuild) -> Result<()> {
    crate::nav_follow::add_nav(&mut b.sim)
}

/// The engine systems of every run: transform propagation, then the cameras.
fn engine_systems(b: &mut RunBuild) -> Result<()> {
    atlas_scene::add_propagation(&mut b.sim)?;
    crate::camera::add_camera(
        &mut b.sim,
        &b.scene.document,
        &b.settings.project_render.layer_names,
    )
}

/// What the scene draws and lights, with a warning line per orphaned entity, per model that
/// cannot be shown and per light that does not fit; the files of the prefabs for `preload` and
/// the resource the systems ask through (BL-2).
fn scene_parts(b: &mut RunBuild) -> Result<()> {
    b.pending.extend(orphan_lines(&mut b.sim.world)?);
    let background = b.project.background;
    let world = &mut b.sim.world;
    #[cfg(test)]
    let hook = b.project.load_hook.clone();
    #[cfg(not(test))]
    let hook = None;
    let rules = super::load::project_shader_rules(&b.settings.project_render);
    let how = (background, hook);
    let (mut meshes, warnings) = scene_draw::load(&b.source, &b.scene.document, world, how, rules)?;
    meshes.set_prefabs(std::mem::take(&mut b.scene.prefabs));
    b.sim.resources.insert(scene_draw::Preloads::default());
    let views = meshes.view_ids();
    if !views.0.is_empty() {
        b.sim.resources.insert(views);
    }
    b.meshes = meshes;
    b.pending.extend(warnings);
    let (lights, warnings) = SceneLights::load(&b.scene.document, &mut b.sim.world)?;
    b.lights = lights;
    b.pending.extend(warnings);
    Ok(())
}

/// The scene's sound sources and listener, and the sounds the settings list.
#[cfg(feature = "audio")]
fn audio(b: &mut RunBuild) -> Result<()> {
    b.audio =
        crate::audio::RunAudio::load(&b.source, &b.settings.preload, b.settings.run, &mut b.sim)?;
    Ok(())
}

/// The warnings of the game interface, after the scene's.
#[cfg(feature = "game-ui")]
#[expect(
    clippy::unnecessary_wraps,
    reason = "every step has the signature of `Step`"
)]
fn game_ui_warnings(b: &mut RunBuild) -> Result<()> {
    b.pending
        .extend(b.ui.iter().flat_map(crate::game_ui::RunUi::warnings));
    Ok(())
}

// The pause is part of the game state, which comes with the scripts.
#[cfg(test)]
#[cfg(any(feature = "ats", feature = "lua"))]
#[path = "steps_tests.rs"]
mod tests;

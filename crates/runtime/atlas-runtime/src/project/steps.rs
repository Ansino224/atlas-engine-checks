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
    #[cfg(feature = "saves")]
    saves,
    project_systems,
    #[cfg(feature = "scripts")]
    script_types,
    #[cfg(feature = "game-ui")]
    game_ui,
    #[cfg(feature = "scripts")]
    scripts,
    #[cfg(feature = "lua")]
    lua,
    #[cfg(feature = "anim")]
    anim,
    #[cfg(feature = "physics")]
    physics,
    engine_systems,
    scene_parts,
    #[cfg(feature = "audio")]
    audio,
    #[cfg(feature = "game-ui")]
    game_ui_warnings,
];

/// Saves (see [`saves`](crate::saves)): the save and load system of the run.
#[cfg(feature = "saves")]
fn saves(b: &mut RunBuild) -> Result<()> {
    let game = &b.settings.manifest.name;
    crate::saves::add_saves(&mut b.sim, &b.project.save_types, &b.data.saves, game)
}

/// The project's own systems, in the order it added them.
#[expect(
    clippy::unnecessary_wraps,
    reason = "every step has the signature of `Step`"
)]
fn project_systems(b: &mut RunBuild) -> Result<()> {
    let systems = std::mem::take(&mut b.project.systems);
    b.systems += systems.len();
    for system in systems {
        b.sim.add(system);
    }
    Ok(())
}

/// The components the project's scripts and its game interface bind to.
#[cfg(feature = "scripts")]
fn script_types(b: &mut RunBuild) -> Result<()> {
    b.types = crate::scripts::run_types(std::mem::take(&mut b.project.types))?;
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
fn screens(b: &RunBuild) -> crate::scripts::Screens {
    b.ui.as_ref().map(crate::game_ui::RunUi::names)
}

/// No interface: the scripts have no screens.
#[cfg(all(not(feature = "game-ui"), any(feature = "scripts", feature = "lua")))]
fn screens(_: &RunBuild) -> Option<std::sync::Arc<std::collections::BTreeMap<String, String>>> {
    None
}

/// The project's `.as` scripts, one system each.
#[cfg(feature = "scripts")]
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
    b.systems += crate::lua::add_lua_scripts(source, manifest, types, screens.as_ref(), sim)?;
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
    crate::physics::add_physics(&mut b.sim, &b.settings.physics)
}

/// The engine systems of every run: transform propagation, then the cameras.
fn engine_systems(b: &mut RunBuild) -> Result<()> {
    atlas_scene::add_propagation(&mut b.sim)?;
    crate::camera::add_camera(&mut b.sim)
}

/// What the scene draws and lights, with a warning line per orphaned entity, per model that
/// cannot be shown and per light that does not fit.
fn scene_parts(b: &mut RunBuild) -> Result<()> {
    b.pending.extend(orphan_lines(&mut b.sim.world)?);
    let (meshes, warnings) = scene_draw::load(&b.source, &b.scene.document, &mut b.sim.world)?;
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
    b.audio = crate::audio::RunAudio::load(&b.source, &b.settings.preload, &mut b.sim)?;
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

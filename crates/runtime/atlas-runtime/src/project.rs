//! Running a project: the one runner library of [ADR 0041](../../../../docs/adr/0041-project-systems-scripts-and-native-crates.md)
//! (amendment of 2026-11-28). [`run_project`] opens a project folder, lets the project register
//! its components and systems ([`Project`]), loads the entry scene with that registry, adds
//! transform propagation as a system and hands back a [`ProjectRun`] that steps through
//! [`SimHost`](crate::SimHost). The data path (`atlas run` on a project without a crate) is this
//! library with no registration; a project's own binary is this library with its own (see
//! [`project_main`](crate::project_main)).
//!
//! Every entity gets its scene id as a [`SceneId`] component, and the diagnostics of a run name
//! entities by that id, never by an ECS slot (audit 2026-11-16 AS-13, AS-30). The `Look` and
//! `Mesh` fields of the scene are resolved at load into renderer ids (see
//! [`scene_draw`](crate::scene_draw)), so the extract step draws what the Studio draws.
//!
//! Input: the project's input map (`atlas_project::input_map`) is built into an
//! `atlas_input::Input`; [`ProjectRun::feed`] gives it the raw input of each frame and every
//! tick samples it once into a [`TickInput`] resource the systems read
//! (`ctx.resources.get::<TickInput>()`). A run can record those inputs and a later run replay
//! them, tick for tick (audit 2026-11-16 AS-18). Cameras: every run registers the camera
//! components of [`camera`](crate::camera) and runs their system after propagation; the extract
//! step draws through the live camera.
//!
//! The rate, the seed and the threads of a run ([`RunValues`], RN-1) are, strongest first: those
//! a recording being replayed or a scenario asks for ([`Project::run_at`]), those of a pack's
//! manifest, the project's settings (`boot.rate_hz`, `boot.seed`, `boot.threads`) and the
//! defaults. [`Project::threads`] wins over the settings' threads, which never change a result.
//!
//! The run builder: [`run_project`] registers the project, opens a run being built (the
//! manifest, settings and spawned scene), applies the steps of `steps::STEPS` in order (one per
//! feature, each behind its `cfg`) and finishes it into a [`ProjectRun`]. A new run feature is
//! one step function and one line in that list.

mod build;
mod load;
mod names;
mod prefabs;
mod registration;
mod run;
mod steps;

use std::path::Path;
use std::sync::Arc;

use atlas_core::Result;

use crate::content::{ContentSource, FolderSource, Writes};
use crate::scene_change::Scenes;

pub use crate::camera::{Camera, CameraFollow, CameraShake, CAMERA_SYSTEM};
pub use atlas_input::TickInput;
pub use atlas_project::RunValues;
pub use atlas_reflect::reflect;
pub use atlas_scene::LocalTransform;
pub use atlas_sim::{FailurePolicy, SimContext, System};
pub use load::{
    cook_project_scene, project_contact_shadow, project_shader_rules, project_sun_shadow,
};
pub use names::entity_names;
pub use registration::{engine_component_names, Project, WORLD_GROUP};
pub(crate) use run::InputFeed;
pub use run::{quit_line, report_line, ProjectRun, RunReport};

/// The rate and the seed of a project that sets neither; a run's own are [`ProjectRun::values`].
pub use atlas_project::{DEFAULT_RATE_HZ as RATE_HZ, DEFAULT_SEED as RUN_SEED};

/// The identity of an entity in the world: its scene id.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SceneId(pub String);

/// Opens the project in `dir`, lets `setup` register the project's components and systems,
/// loads the entry scene with them (read with the project's own format limits, see
/// `atlas_project::format_limits`), resolves what each entity draws (a model that cannot be
/// shown is a marker and a warning line), reads the scene's `Environment` (its sun lights the
/// extract, see [`ProjectRun::shading`]) and its `Light` entities ([`ProjectRun::lights`]; a
/// light that does not fit is a warning line), builds the project's input map, makes the
/// physics world with the project's physics settings (feature `physics`), and adds transform
/// propagation and the camera system as systems. The camera components (`Camera`,
/// `CameraFollow`, `CameraShake`) are registered before `setup`. Nothing in the folder is
/// written.
///
/// # Errors
/// A component registered twice (`ATL-SCENE-0016`); no manifest (`ATL-PROJECT-0004`) or an
/// unreadable file (`ATL-PROJECT-0005`); an invalid manifest, settings (a bad physics setting is
/// `ATL-PROJECT-0025`, a bad rate, seed or thread count `ATL-PROJECT-0048`), input map or scene; an instance of a prefab (no prefab library yet); a
/// scene field that is not a registered component; an `Environment` that does not fit
/// (`ATL-DRAW-0003`).
pub fn run_project(dir: &Path, setup: impl FnOnce(&mut Project)) -> Result<ProjectRun> {
    run_source(Arc::new(FolderSource::new(dir)), &Writes::Project, setup)
}

/// [`run_project`] over the project's files in `source` (a folder or a cooked pack, see
/// [`content`](crate::content)), writing saves and reports where `writes` says. Nothing of
/// the source is written.
///
/// # Errors
/// As [`run_project`]; `ATL-PACK-0011` for [`Writes::Project`] over a source without a
/// folder.
pub fn run_source(
    source: Arc<dyn ContentSource>,
    writes: &Writes,
    setup: impl FnOnce(&mut Project),
) -> Result<ProjectRun> {
    build_run(source, writes, Project::of_run(setup)?)
}

/// The run of what `project` registered, in its scene.
pub(crate) fn build_run(
    source: Arc<dyn ContentSource>,
    writes: &Writes,
    mut project: Project,
) -> Result<ProjectRun> {
    let scenes = Scenes::new(&source, writes, &mut project)?;
    let mut build = build::RunBuild::open(source, writes, project)?;
    for step in steps::STEPS {
        step(&mut build)?;
    }
    Ok(build.finish(scenes))
}

#[cfg(test)]
#[path = "project_tests.rs"]
mod tests;

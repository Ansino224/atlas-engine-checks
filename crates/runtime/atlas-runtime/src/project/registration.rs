//! What a project registers before its scene loads: its components, systems and thread count
//! ([`Project`]), and the engine's own components every run registers first.

use atlas_core::{AtlasError, Result};
use atlas_reflect::{Describe, Reflect};
use atlas_scene::Registry;
use atlas_sim::System;

use super::SceneId;

/// What a project adds to the engine before its scene loads: its component types (by the names
/// its scene uses) and its systems.
#[derive(Default)]
pub struct Project {
    pub(super) registry: Registry,
    /// The same components by reflected name, for the bindings of the project's scripts.
    pub(super) types: atlas_reflect::TypeRegistry,
    /// The same again for the project's Lua scripts (a registry cannot be cloned).
    #[cfg(feature = "lua")]
    pub(super) lua_types: atlas_reflect::TypeRegistry,
    pub(super) names: Vec<&'static str>,
    pub(super) systems: Vec<System>,
    pub(super) threads: usize,
    error: Option<AtlasError>,
    /// The resources the game interface may bind to (`Project::ui_resource`).
    #[cfg(feature = "game-ui")]
    pub(crate) ui_resources: Vec<crate::game_ui::UiResource>,
    /// The same components again for the saves of the run (see [`saves`](crate::saves)).
    #[cfg(feature = "saves")]
    pub(crate) save_types: Vec<crate::saves::Registrar>,
}

impl std::fmt::Debug for Project {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Project")
            .field("components", &self.names)
            .field("systems", &self.systems.len())
            .finish_non_exhaustive()
    }
}

impl Project {
    /// Registers the component `T` under its reflected name: a scene field with that name
    /// becomes the component. A name registered twice is reported by
    /// [`run_project`](super::run_project).
    pub fn register<T: Describe + Default + Reflect>(&mut self) -> &mut Self {
        if self.error.is_none() {
            match self.registry.register::<T>() {
                Ok(_) => self.names.push(T::type_info().name),
                Err(error) => self.error = Some(error),
            }
            if let Err(error) = self.types.register_component::<T>() {
                self.error.get_or_insert(error);
            }
            #[cfg(feature = "lua")]
            if let Err(error) = self.lua_types.register_component::<T>() {
                self.error.get_or_insert(error);
            }
            #[cfg(feature = "saves")]
            self.save_types.push(crate::saves::registrar::<T>());
        }
        self
    }

    /// Runs the simulation on `threads` worker threads (1 when not set or 0); the result of a
    /// run is the same on every count.
    pub fn threads(&mut self, threads: usize) -> &mut Self {
        self.threads = threads;
        self
    }

    /// Adds a system; it runs every tick before transform propagation unless it orders itself
    /// with `after(atlas_scene::PROPAGATE_SYSTEM)`.
    pub fn add(&mut self, system: System) -> &mut Self {
        self.systems.push(system);
        self
    }

    /// The project of a run: the scene id as a component of every entity, the engine's
    /// components, then what `setup` registers; the first registration error ends it.
    pub(super) fn of_run(setup: impl FnOnce(&mut Self)) -> Result<Self> {
        let mut project = Self::default();
        project
            .registry
            .id_component(|id| SceneId(id.as_str().to_owned()));
        register_engine(&mut project);
        setup(&mut project);
        match project.error.take() {
            Some(error) => Err(error),
            None => Ok(project),
        }
    }
}

impl atlas_scene::ComponentSink for Project {
    fn component<T: Describe + Default + Reflect>(&mut self) {
        self.register::<T>();
    }
}

/// Registers the engine's own components of the one list (`atlas_scene::engine_components`)
/// that become ECS components of a run, one group per feature: the cameras always, physics,
/// sound, the game interface and animation with their features. The drawn components (`Look`, `Mesh`,
/// `Light`, `Environment`) are read from the scene document instead (see [`scene_draw`](crate::scene_draw)).
fn register_engine(project: &mut Project) {
    atlas_scene::camera_components(project);
    #[cfg(feature = "physics")]
    atlas_scene::physics_components(project);
    #[cfg(feature = "audio")]
    atlas_scene::audio_components(project);
    #[cfg(feature = "game-ui")]
    atlas_scene::ui_components(project);
    #[cfg(feature = "anim")]
    atlas_scene::anim_components(project);
}

/// The scene components every run of this build understands: the ones it registers and the
/// ones it reads from the scene document to draw. The Studio's inspector knows the same list
/// (a test of `atlas-studio` compares them).
#[must_use]
pub fn engine_component_names() -> Vec<&'static str> {
    let mut project = Project::default();
    register_engine(&mut project);
    let mut names = atlas_scene::ComponentNames::default();
    atlas_scene::drawn_components(&mut names);
    names.0.extend(project.names);
    names.0
}

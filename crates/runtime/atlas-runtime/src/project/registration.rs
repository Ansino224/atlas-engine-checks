//! What a project registers before its scene loads: its components, systems and thread count
//! ([`Project`]), and the engine's own components every run registers first.

use atlas_core::{AtlasError, Result};
use atlas_reflect::{Describe, Reflect};
use atlas_scene::Registry;
use atlas_sim::System;

use super::SceneId;

/// The simulation group of the game's world: physics, animation, the camera rigs and the
/// systems of [`Project::add`]. Its first system counts the steps of the world
/// ([`atlas_sim::add_world_steps`]). The run stops it while the game is paused (GS-2a); input, the
/// interface, saves, sound, the scripts (`tick_paused`) and [`Project::add_always`] go on.
pub const WORLD_GROUP: &str = "world"; // fixed: the group name of game-script-calls section 3.2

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
    /// The worker threads the code chose, over those of the settings.
    pub(super) threads: Option<usize>,
    /// The seed and the rate a recording or a scenario asks for ([`Project::run_at`]).
    pub(super) run_at: (Option<u64>, Option<u32>),
    /// The scene the run plays, for one that takes the place of another ([`Project::twin`]);
    /// `None`: the entry scene of the project.
    pub(crate) scene: Option<String>,
    /// Each registration again, for a twin (a registry cannot be cloned).
    again: Vec<fn(&mut Self)>,
    error: Option<AtlasError>,
    /// The resources the game interface may bind to (`Project::ui_resource`).
    #[cfg(feature = "game-ui")]
    pub(crate) ui_resources: Vec<crate::game_ui::UiResource>,
    /// The same components again for the saves of the run (see [`saves`](crate::saves)).
    #[cfg(feature = "saves")]
    pub(crate) save_types: Vec<crate::saves::Registrar>,
    /// The resources of the project a save keeps or a load makes again.
    pub(crate) resources: crate::resource_state::Declared,
    /// Where the run keeps its save slots instead of its own folder ([`Project::saves_folder`]).
    pub(crate) saves_folder: Option<std::path::PathBuf>,
    /// The models and pictures of the run load on a worker ([`Project::load_in_background`]).
    pub(crate) background: bool,
    /// What a test does at each step of a load on the worker (it can hold a read).
    #[cfg(test)]
    pub(crate) load_hook: Option<atlas_scene_render::Hook>,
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
            self.again.push(|project| {
                project.register::<T>();
            });
        }
        self
    }

    /// Keeps the resource `T` in a save: a save writes it by its reflected name, a load puts it
    /// back, and a save without it removes it, as at the start of a run (save-games design 19.5).
    pub fn save_resource<T: Describe + Default>(&mut self) -> &mut Self {
        if let Err(error) = self.resources.keep::<T>() {
            self.error.get_or_insert(error);
        }
        self
    }

    /// Says that the resource `T` is made again from the rest of the state, for `reason`: a load
    /// removes it, so the system that makes it builds it as at the start of a run.
    pub fn fresh_resource<T: std::any::Any + Send + Sync>(&mut self, reason: &str) -> &mut Self {
        if let Err(error) = self.resources.fresh::<T>(reason) {
            self.error.get_or_insert(error);
        }
        self
    }

    /// Runs the simulation on `threads` worker threads (0: the automatic count, the machine's threads less two) instead of
    /// those of the project's settings (`boot.threads`); the result of a run is the same on every
    /// count.
    pub fn threads(&mut self, threads: usize) -> &mut Self {
        self.threads = Some(threads);
        self
    }

    /// Runs at `seed` and `rate_hz` where they are given, over those of the pack and of the
    /// project's settings (RN-1). It is for what drives a run: a replay gives the two values of
    /// its recording ([`recorded_values`](crate::recorded_values)), a test those of its scenario.
    /// A project sets its own as `boot.seed` and `boot.rate_hz`, so every kind of run has them.
    pub fn run_at(&mut self, seed: Option<u64>, rate_hz: Option<u32>) -> &mut Self {
        self.run_at = (seed.or(self.run_at.0), rate_hz.or(self.run_at.1));
        self
    }

    /// Keeps the run's save slots in `folder` instead of the run's own (`<project>/.atlas/saves`
    /// or the user's data folder): a test run that must not see the saves of another run or of
    /// a person playing, as `atlas test` gives every scenario run its own. A run without the
    /// feature `saves` keeps no slot and ignores it.
    pub fn saves_folder(&mut self, folder: impl Into<std::path::PathBuf>) -> &mut Self {
        self.saves_folder = Some(folder.into());
        self
    }

    /// Loads the models and pictures of the run on a worker, those of the entry scene included
    /// (BL-2, content-delivery design 19.1): the load returns before they are read, so a window
    /// opens, draws and closes while they load; tick 0 waits until every one of the entry scene
    /// is ready (or failed, which is told), so a run starts the same whenever its files end
    /// loading. A window and the Studio's view load so; a run left as it is (a capture, a test, a
    /// headless run) loads everything in place. It implies
    /// [`ProjectRun::loading_in_background`](super::ProjectRun::loading_in_background).
    pub fn load_in_background(&mut self) -> &mut Self {
        self.background = true;
        self
    }

    /// Calls `hook` at each step of a load of the run (a test holds a read with it).
    #[cfg(test)]
    pub(crate) fn set_load_hook(&mut self, hook: atlas_scene_render::Hook) -> &mut Self {
        self.load_hook = Some(hook);
        self
    }

    /// Adds a system of the game's world; it runs every tick before transform propagation unless
    /// it orders itself with `after(atlas_scene::PROPAGATE_SYSTEM)`. It joins the group
    /// [`WORLD_GROUP`] (any group it named is replaced), so it stops while the game is paused
    /// (`pause_game` of a script, GS-2a).
    pub fn add(&mut self, system: System) -> &mut Self {
        self.systems.push(system.in_group(WORLD_GROUP));
        self
    }

    /// Adds a system that runs every tick, also while the game is paused (a menu, a counter of
    /// real ticks); otherwise as [`Project::add`].
    pub fn add_always(&mut self, system: System) -> &mut Self {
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
        // A twin has these from here.
        project.again.clear();
        // No scene names it: an entity names each script it carries.
        #[cfg(all(feature = "saves", any(feature = "ats", feature = "lua")))]
        project
            .save_types
            .push(crate::saves::registrar::<atlas_script::Behaviours>());
        // What a walk keeps is saved, but no scene or script names it.
        #[cfg(all(feature = "nav", feature = "saves"))]
        project
            .save_types
            .push(crate::saves::registrar::<crate::nav_follow::PathWalk>());
        setup(&mut project);
        match project.error.take() {
            Some(error) => Err(error),
            None => Ok(project),
        }
    }

    /// A project that registers the same: the run of another scene is built from it (APP-1). The
    /// systems are shared, so what one of them holds goes on in the scene that comes; the two
    /// runs never tick at once.
    pub(crate) fn twin(&mut self) -> Result<Self> {
        let again = std::mem::take(&mut self.again);
        let twin = Self::of_run(|twin| {
            for register in &again {
                register(twin);
            }
            twin.systems = self.systems.iter_mut().map(System::share).collect();
            twin.threads = self.threads;
            twin.run_at = self.run_at;
            #[cfg(feature = "game-ui")]
            twin.ui_resources.clone_from(&self.ui_resources);
            twin.resources.clone_from(&self.resources);
            twin.saves_folder.clone_from(&self.saves_folder);
            #[cfg(test)]
            twin.load_hook.clone_from(&self.load_hook);
        });
        self.again = again;
        twin
    }
}

impl atlas_scene::ComponentSink for Project {
    fn component<T: Describe + Default + Reflect>(&mut self) {
        self.register::<T>();
    }
}

/// Registers the engine's own components of the one list (`atlas_scene::engine_components`)
/// that become ECS components of a run, one group per feature: the cameras, folders and groups
/// always, physics, sound, the game interface, animation and navigation with their features. The drawn components (`Look`, `Mesh`,
/// `Light`, `Environment`) are read from the scene document instead (see [`scene_draw`](crate::scene_draw)).
fn register_engine(project: &mut Project) {
    atlas_scene::camera_components(project);
    // A folder or a group without a `transform` loads with the identity, so its parts are placed.
    atlas_scene::grouping_components(project);
    #[cfg(feature = "physics")]
    atlas_scene::physics_components(project);
    #[cfg(feature = "audio")]
    atlas_scene::audio_components(project);
    #[cfg(feature = "game-ui")]
    atlas_scene::ui_components(project);
    #[cfg(feature = "anim")]
    atlas_scene::anim_components(project);
    #[cfg(feature = "nav")]
    atlas_scene::nav_components(project);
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

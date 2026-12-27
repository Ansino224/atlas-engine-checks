//! The run builder: what a run holds while it is built ([`RunBuild`]), opened from the run's
//! content source, changed by the steps of [`steps::STEPS`](super::steps::STEPS) and finished into a
//! [`ProjectRun`].

use std::sync::Arc;

use atlas_core::Result;
use atlas_math::Vec3;
use atlas_render::{Camera as RenderCamera, Light};
use atlas_scene_render::Shading;

use super::load::{run_values, scene_simulation, Scene, Settings};
use super::run::{InputFeed, ProjectRun};
use super::Project;
use crate::content::{ContentSource, DataFolders, Writes};
use crate::scene_change::{SceneChanges, Scenes};
use crate::scene_draw::SceneMeshes;
use crate::scene_lights::SceneLights;
use crate::{SimHost, WorldExtract};

/// A run being built: the project, its settings and scene, the simulation the steps add their
/// systems to, and what the steps load for the finished run.
pub(super) struct RunBuild {
    /// Where the project's files are read.
    pub(super) source: Arc<dyn ContentSource>,
    /// Where the run writes its saves and reports.
    pub(super) data: DataFolders,
    pub(super) settings: Settings,
    pub(super) project: Project,
    pub(super) scene: Scene,
    pub(super) sim: atlas_sim::Simulation,
    /// The project's own systems, scripts included.
    pub(super) systems: usize,
    /// The warning lines of the load.
    pub(super) pending: Vec<String>,
    pub(super) meshes: SceneMeshes,
    pub(super) lights: SceneLights,
    /// The components the project's scripts bind to.
    #[cfg(feature = "ats")]
    pub(super) types: std::sync::Arc<atlas_reflect::TypeRegistry>,
    #[cfg(feature = "game-ui")]
    pub(super) ui: Option<crate::game_ui::RunUi>,
    #[cfg(feature = "audio")]
    pub(super) audio: Option<crate::audio::RunAudio>,
}

impl RunBuild {
    /// Reads the project's manifest and settings from `source` and spawns its entry scene into
    /// a new simulation with no systems yet; the run writes where `writes` says.
    pub(super) fn open(
        source: Arc<dyn ContentSource>,
        writes: &Writes,
        project: Project,
    ) -> Result<Self> {
        let mut settings = Settings::read(source.as_ref())?;
        settings.run = run_values(settings.run, source.as_ref(), &project)?;
        let data = writes.folders(source.as_ref(), &settings.manifest)?;
        let mut pending = std::mem::take(&mut settings.retired);
        if project.scene.is_some() {
            // The run before this one said them.
            pending.clear();
        }
        let (scene, mut sim) =
            scene_simulation(source.as_ref(), &settings, &project, &mut pending)?;
        sim.resources.insert(settings.personal.clone());
        let entry = &settings.manifest.entry_scene;
        sim.resources
            .insert(SceneChanges::new(&source, entry, &scene.path));
        Ok(Self {
            source,
            data,
            settings,
            project,
            scene,
            sim,
            systems: 0,
            pending,
            meshes: SceneMeshes::default(),
            lights: SceneLights::default(),
            #[cfg(feature = "ats")]
            types: std::sync::Arc::default(),
            #[cfg(feature = "game-ui")]
            ui: None,
            #[cfg(feature = "audio")]
            audio: None,
        })
    }

    /// The finished run, ticking through a [`SimHost`]; live reload (feature `live-reload`)
    /// takes the script slots the loaders left in the simulation.
    pub(super) fn finish(mut self, scenes: Scenes) -> ProjectRun {
        #[cfg(feature = "live-reload")]
        let live = crate::live::Live::new(self.source.folder(), &self.scene.path, &mut self.sim);
        // Taken rather than moved, so `self` is changed in every build (no `unused_mut` when
        // live reload is off).
        let pending = std::mem::take(&mut self.pending);
        // The scripts' log decides with the project's filter until a route shares its own.
        #[cfg(any(feature = "ats", feature = "lua"))]
        self.sim
            .resources
            .insert(crate::script_log::ScriptLogs::new(
                crate::log_route::run_filter(&self.settings.log, None),
            ));
        let extract = default_extract(self.scene.shading.as_ref());
        ProjectRun {
            host: SimHost::new(self.sim, extract),
            name: self.settings.manifest.name,
            scene: self.scene.path,
            values: self.settings.run,
            systems: self.systems,
            pending,
            budgets: self.settings.budgets,
            meshes: self.meshes,
            shading: self.scene.shading,
            render: self.settings.render,
            contact: super::load::project_contact_shadow(&self.settings.project_render),
            lights: self.lights,
            input: InputFeed::Live(Box::new(self.settings.input)),
            scenes,
            recorder: None,
            #[cfg(feature = "saves")]
            hashes: atlas_replay::HashCache::new(),
            #[cfg(feature = "live-reload")]
            folder: self.source.folder().map(std::path::Path::to_path_buf),
            data: self.data,
            settings: self.settings.personal,
            report_settings: self.settings.reports,
            log_settings: self.settings.log,
            heart: None,
            tail: None,
            panics: None,
            errors: std::sync::Arc::default(),
            quit: None,
            a_persons: false,
            ran: 0,
            #[cfg(feature = "debug-overlay")]
            overlay_toggles: self.settings.overlay_toggles,
            #[cfg(feature = "audio")]
            audio: self.audio,
            #[cfg(feature = "audio")]
            source: self.source,
            #[cfg(feature = "game-ui")]
            ui: self.ui,
            #[cfg(feature = "live-reload")]
            live,
        }
    }
}

/// The view a run's extract step uses until a project sets its own camera, lit by the scene's
/// `Environment` when it has one, else by the engine's fixed default light.
fn default_extract(shading: Option<&Shading>) -> WorldExtract {
    let light = shading.map_or(
        Light {
            direction: Vec3::new(-0.4, -1.0, -0.6),
            ambient: 0.3,
        },
        |s| s.light,
    );
    WorldExtract::new(
        RenderCamera::looking_at(Vec3::new(0.0, 5.0, 10.0), Vec3::ZERO, Vec3::Y),
        light,
        [0.0, 0.0, 0.0, 1.0],
    )
}

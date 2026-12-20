//! A loaded project ([`ProjectRun`]): its tick, what it draws, its diagnostics and its report.

use std::collections::BTreeMap;
use std::sync::Arc;

use atlas_core::Result;
use atlas_ecs::World;
use atlas_history::Sha256;
use atlas_input::{Input, TickInput};
use atlas_replay::Recorder;
use atlas_scene::WorldMatrix;
use atlas_scene_render::Shading;

use super::names::{diagnostic_line, slot};
use super::SceneId;
use crate::scene_draw::SceneMeshes;
use crate::scene_lights::SceneLights;
use crate::{SimHost, Simulation as _};

/// The tag at the start of the result hash input, raised when the hash input changes.
const HASH_TAG: &[u8] = b"atlas-run 1\n"; // fixed: version of the result hash input

/// What a run did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunReport {
    /// The project name.
    pub name: String,
    /// The entry scene, as the manifest names it.
    pub scene: String,
    /// Entities in the world.
    pub entities: usize,
    /// Ticks run.
    pub ticks: u64,
    /// SHA-256 of the tick count and the id and world matrix of every entity, in id order.
    pub hash: atlas_history::Hash,
}

/// Where the input of each tick comes from.
pub(crate) enum InputFeed {
    /// The project's input, fed frame by frame.
    Live(Box<Input>),
    /// The inputs of a recording, by tick.
    Replay(BTreeMap<u64, TickInput>),
}

/// A loaded project, ready to tick.
pub struct ProjectRun {
    pub(crate) host: SimHost,
    pub(super) name: String,
    pub(super) scene: String,
    pub(super) systems: usize,
    pub(crate) pending: Vec<String>,
    pub(super) budgets: Vec<(String, f64)>,
    pub(crate) meshes: SceneMeshes,
    pub(super) shading: Option<Shading>,
    /// The project's anti-aliasing, render scale and shadow filter (`render.*`).
    pub(super) render: atlas_render::RenderSettings,
    /// The sun's contact shadows of the project (`render.shadow.contact.*`).
    pub(super) contact: Option<atlas_render::ContactShadow>,
    pub(super) lights: SceneLights,
    pub(crate) input: InputFeed,
    pub(crate) recorder: Option<Recorder>,
    /// The project folder, when the run reads one (live reload watches it).
    #[cfg(feature = "live-reload")]
    pub(crate) folder: Option<std::path::PathBuf>,
    /// Where the run writes its saves and its crash and hang reports.
    pub(crate) data: crate::content::DataFolders,
    /// The project's report settings (`reports.keep`, `watchdog.seconds`).
    pub(crate) report_settings: atlas_project::ProjectReports,
    /// The heartbeat of a watched run (see [`watchdog`](crate::watchdog)).
    pub(crate) heart: Option<Arc<crate::watchdog::Heartbeat>>,
    /// The log tail of the run, when something reads it (reports, the overlay).
    pub(crate) tail: Option<Arc<atlas_core::LogTail>>,
    /// Pause on error, shared with the loop that reads the control lines.
    pub(crate) errors: Arc<crate::ErrorPause>,
    /// The keys that show and hide the debug overlay, from the project's input map.
    #[cfg(feature = "debug-overlay")]
    pub(crate) overlay_toggles: Vec<atlas_input::Binding>,
    #[cfg(feature = "audio")]
    pub(crate) audio: Option<crate::audio::RunAudio>,
    /// The project's files (sounds played from code are read from them).
    #[cfg(feature = "audio")]
    pub(crate) source: Arc<dyn crate::content::ContentSource>,
    /// The game interface, when the scene has `UiScreen` entities.
    #[cfg(feature = "game-ui")]
    pub(crate) ui: Option<crate::game_ui::RunUi>,
    /// Live reload (see [`live`](crate::live)).
    #[cfg(feature = "live-reload")]
    pub(crate) live: crate::live::Live,
}

impl std::fmt::Debug for ProjectRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProjectRun")
            .field("name", &self.name)
            .field("scene", &self.scene)
            .field("systems", &self.systems)
            .finish_non_exhaustive()
    }
}

impl ProjectRun {
    /// One tick: the input of the tick is sampled (or taken from the replayed recording),
    /// recorded when a recording runs and set as the [`TickInput`] resource; then the project's
    /// systems, propagation and the cameras run through the [`SimHost`].
    ///
    /// # Errors
    /// The error of a system whose policy is `FailFast`; other failures become diagnostics
    /// ([`ProjectRun::diagnostic_lines`]).
    pub fn step(&mut self) -> Result<()> {
        #[cfg(feature = "live-reload")]
        crate::live::boundary(self)?;
        let tick = self.ticks();
        // What the tick logs is what the hub holds after it and did not before.
        let before = self
            .errors
            .is_on()
            .then(|| self.host.sim().diagnostics.recent());
        let input = match &mut self.input {
            InputFeed::Live(input) => input.sample_tick(tick),
            InputFeed::Replay(ticks) => ticks.remove(&tick).unwrap_or_else(|| TickInput::new(tick)),
        };
        #[cfg(feature = "game-ui")]
        let input = crate::game_ui::with_presses(self, input);
        if let Some(recorder) = self.recorder.as_mut() {
            recorder.tick_input(&input)?;
        }
        self.host.sim_mut().resources.insert(input);
        if let Some(heart) = &self.heart {
            crate::watchdog::step_watched(&mut self.host, heart, tick)?;
        } else {
            let dt = self.host.sim().step_seconds();
            self.host.step(dt)?;
        }
        #[cfg(feature = "saves")]
        crate::saves::after_tick(self);
        #[cfg(feature = "audio")]
        crate::audio::after_tick(self, tick)?;
        #[cfg(feature = "game-ui")]
        crate::game_ui::after_tick(self);
        if let Some(before) = before {
            let after = self.host.sim().diagnostics.recent();
            self.errors.note(tick, &before, &after);
        }
        self.lights.refresh(&self.host.sim().world)
    }

    /// Pause on error of the run (`pause-on-error on|off`): a tick that logs a coded error
    /// notes it here, and the loop that drives the run pauses after it.
    #[must_use]
    pub fn errors(&self) -> &Arc<crate::ErrorPause> {
        &self.errors
    }

    /// The project name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The profile budget table of the project's settings (zone name, milliseconds).
    #[must_use]
    pub fn budgets(&self) -> &[(String, f64)] {
        &self.budgets
    }

    /// Ticks run so far.
    #[must_use]
    pub fn ticks(&self) -> u64 {
        self.host.sim().tick()
    }

    /// The project's own systems (propagation, an engine system, is not counted).
    #[must_use]
    pub fn systems(&self) -> usize {
        self.systems
    }

    /// The renderer ids the scene's parts use (mesh and texture by id).
    #[must_use]
    pub fn draw_table(&self) -> &atlas_scene_render::DrawTable {
        self.meshes.table()
    }

    /// The meshes and textures of the scene in id order, to upload to a fresh renderer.
    #[must_use]
    pub fn uploads(
        &self,
    ) -> (
        Vec<atlas_render::MeshData>,
        Vec<atlas_scene_render::TextureData>,
    ) {
        self.meshes.uploads()
    }

    /// The PBR materials of the scene in id order, to upload after the textures of
    /// [`ProjectRun::uploads`].
    #[must_use]
    pub fn materials(&self) -> Vec<atlas_render::Material> {
        self.meshes.materials()
    }

    /// The light, sky, fog and grade of the scene's `Environment` (the settings the Studio
    /// viewport draws the scene with, see `atlas_scene_render::scene_shading`); `None` when the
    /// scene has none and the run draws with the engine defaults.
    #[must_use]
    pub fn shading(&self) -> Option<&Shading> {
        self.shading.as_ref()
    }

    /// The project's render settings: what the window's renderer resolves on its device.
    #[must_use]
    pub fn render_settings(&self) -> atlas_render::RenderSettings {
        self.render
    }

    /// The sun's contact shadows the window's renderer draws (`render.shadow.contact.*`, on by
    /// default; see [`project_contact_shadow`](crate::project_contact_shadow)); `None` when the
    /// project turns them off.
    #[must_use]
    pub fn contact_shadow(&self) -> Option<atlas_render::ContactShadow> {
        self.contact
    }

    /// The point and spot lights of the scene's `Light` entities at their world matrices, in
    /// entity id order.
    #[must_use]
    pub fn lights(&self) -> &[atlas_render::LocalLight] {
        self.lights.lights()
    }

    /// The picture of the run now: the host's extract with the scene's [`lights`](Self::lights)
    /// and, with the feature `anim`, the palettes of its skinned meshes.
    #[must_use]
    pub fn extract(&self) -> crate::Snapshot {
        let mut snapshot = self.host.extract();
        snapshot.lights = self.lights().to_vec();
        #[cfg(feature = "anim")]
        {
            let sim = self.host.sim();
            if let Some(animations) = sim.resources.get::<crate::Animations>() {
                snapshot.skins =
                    crate::scene_draw::skin_palettes(&sim.world, &self.meshes, animations);
            }
        }
        snapshot
    }

    /// The host of the simulation (for a window loop or a thread).
    #[must_use]
    pub fn host(&self) -> &SimHost {
        &self.host
    }

    /// Gives the host back.
    #[must_use]
    pub fn into_host(self) -> SimHost {
        self.host
    }

    /// The names of the systems in the order they run.
    ///
    /// # Errors
    /// The schedule cannot be built (an unknown name in a constraint, a cycle).
    pub fn system_order(&mut self) -> Result<Vec<String>> {
        Ok(self
            .host
            .sim_mut()
            .schedule()?
            .order()
            .iter()
            .map(ToString::to_string)
            .collect())
    }

    /// The first line of a run:
    /// `atlas run: started <name> scene <path>: <n> entities, <k> systems`.
    #[must_use]
    pub fn started_line(&self) -> String {
        format!(
            "atlas run: started {} scene {}: {} entities, {} systems",
            self.name,
            self.scene,
            self.host.sim().world.len(),
            self.systems
        )
    }

    /// The lines of what happened since the last call: the load warnings first, then one line
    /// per diagnostic of the simulation (system failures, quarantines, schedule ambiguities),
    /// with the system name and the entities by scene id. Each is returned once.
    ///
    /// # Errors
    /// A failed query of the scene ids.
    pub fn diagnostic_lines(&mut self) -> Result<Vec<String>> {
        let mut lines = std::mem::take(&mut self.pending);
        let tick = self.ticks();
        let sim = self.host.sim_mut();
        let recent = sim.diagnostics.recent();
        if recent.is_empty() {
            return Ok(lines);
        }
        sim.diagnostics.clear();
        let mut names = BTreeMap::new();
        sim.world.for_each::<(&SceneId,)>(|entity, (id,)| {
            names.insert(slot(entity), id.0.clone());
        })?;
        lines.extend(recent.iter().map(|d| diagnostic_line(tick, d, &names)));
        Ok(lines)
    }

    /// The world position of every entity, by scene id in id order.
    ///
    /// # Errors
    /// A failed query.
    pub fn places(&mut self) -> Result<Vec<(String, [f64; 3])>> {
        Ok(matrices(&mut self.host.sim_mut().world)?
            .into_iter()
            .map(|(id, m)| (id, [m[12], m[13], m[14]]))
            .collect())
    }

    /// The report of the run so far.
    ///
    /// # Errors
    /// A failed query.
    pub fn report(&mut self) -> Result<RunReport> {
        let ticks = self.ticks();
        let world = &mut self.host.sim_mut().world;
        let all = matrices(world)?;
        let mut sha = Sha256::new();
        sha.update(HASH_TAG);
        sha.update(&ticks.to_le_bytes());
        sha.update(&(all.len() as u64).to_le_bytes());
        for (id, m) in &all {
            sha.update(&(id.len() as u64).to_le_bytes());
            sha.update(id.as_bytes());
            for v in m {
                sha.update(&v.to_bits().to_le_bytes());
            }
        }
        Ok(RunReport {
            name: self.name.clone(),
            scene: self.scene.clone(),
            entities: world.len(),
            ticks,
            hash: atlas_history::Hash::from_bytes(sha.finish()),
        })
    }
}

/// The world matrix of every entity with a scene id, by id; an entity with no world matrix yet
/// sits at the origin (the identity matrix).
fn matrices(world: &mut World) -> Result<BTreeMap<String, [f64; 16]>> {
    let mut out = BTreeMap::new();
    let identity = atlas_math::Mat4::IDENTITY.to_cols_array().map(f64::from);
    world.for_each::<(&SceneId,)>(|_, (id,)| {
        out.insert(id.0.clone(), identity);
    })?;
    world.for_each::<(&SceneId, &WorldMatrix)>(|_, (id, matrix)| {
        let cols = matrix.0.to_cols_array().map(f64::from);
        out.insert(id.0.clone(), cols);
    })?;
    Ok(out)
}

/// The last line of a run.
#[must_use]
pub fn report_line(report: &RunReport) -> String {
    format!(
        "atlas run: {} ticks, {} entities, result {}",
        report.ticks, report.entities, report.hash
    )
}

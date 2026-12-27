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
    /// The scene it plays, as a path of the project.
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
    pub(crate) scene: String,
    /// The scenes it can go to (APP-1).
    pub(crate) scenes: crate::scene_change::Scenes,
    /// The rate, the seed and the threads of the run.
    pub(crate) values: super::RunValues,
    pub(super) systems: usize,
    pub(crate) pending: Vec<String>,
    pub(super) budgets: Vec<(String, f64)>,
    pub(crate) meshes: SceneMeshes,
    pub(crate) shading: Option<Shading>,
    /// The project's anti-aliasing, render scale and shadow filter (`render.*`).
    pub(super) render: atlas_render::RenderSettings,
    /// The sun's contact shadows of the project (`render.shadow.contact.*`).
    pub(super) contact: Option<atlas_render::ContactShadow>,
    pub(super) lights: SceneLights,
    pub(crate) input: InputFeed,
    pub(crate) recorder: Option<Recorder>,
    /// What [`ProjectRun::world_hash`] keeps of the world between two calls.
    #[cfg(feature = "saves")]
    pub(crate) hashes: atlas_replay::HashCache,
    /// The project folder, when the run reads one (live reload watches it).
    #[cfg(feature = "live-reload")]
    pub(crate) folder: Option<std::path::PathBuf>,
    /// Where the run writes its saves and its crash and hang reports.
    pub(crate) data: crate::content::DataFolders,
    /// The settings of the person who plays.
    pub(crate) settings: crate::PlayerSettings,
    /// The project's report settings (`reports.keep`, `watchdog.seconds`).
    pub(crate) report_settings: atlas_project::ProjectReports,
    /// The project's log settings (`log.level`, `log.categories`, `log.mute`).
    pub(crate) log_settings: atlas_project::LogSettings,
    /// The heartbeat of a watched run (see [`watchdog`](crate::watchdog)).
    pub(crate) heart: Option<Arc<crate::watchdog::Heartbeat>>,
    /// The log tail of the run, when something reads it (reports, the overlay).
    pub(crate) tail: Option<Arc<atlas_core::LogTail>>,
    /// The panics of the process, when the `main` of a game runs it.
    pub(crate) panics: Option<Arc<crate::report::PanicReports>>,
    /// Pause on error, shared with the loop that reads the control lines.
    pub(crate) errors: Arc<crate::ErrorPause>,
    /// The tick that asked to quit (`quit_game`, GS-2b); the loops end after it.
    pub(crate) quit: Option<u64>,
    /// A person plays this run of an exported game: the GPU errors it survives are lines of its
    /// log, not a failure.
    pub(crate) a_persons: bool,
    /// The ticks this process ran ([`ProjectRun::ticks`]); a load does not change it.
    pub(crate) ran: u64,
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
        #[cfg(feature = "saves")]
        crate::replay_slots::before_tick(self)?;
        #[cfg(feature = "live-reload")]
        crate::live::boundary(self)?;
        let tick = self.ticks();
        // What the tick logs is what the hub holds after it and did not before.
        let before = self
            .errors
            .is_on()
            .then(|| self.host.sim().diagnostics.recent());
        crate::scene_change::boundary(self)?;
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
        #[cfg(any(feature = "ats", feature = "lua"))]
        crate::game_state::begin_tick(self.host.sim_mut());
        if let Some(heart) = &self.heart {
            crate::watchdog::step_watched(&mut self.host, heart, tick)?;
        } else {
            let dt = self.host.sim().step_seconds();
            self.host.step(dt)?;
        }
        self.ran += 1;
        #[cfg(any(feature = "ats", feature = "lua"))]
        let quit = crate::game_state::end_tick(self.host.sim_mut());
        #[cfg(feature = "saves")]
        crate::saves::after_tick(self)?;
        crate::scene_change::after_tick(self);
        #[cfg(feature = "audio")]
        crate::audio::after_tick(self, tick)?;
        #[cfg(feature = "game-ui")]
        crate::game_ui::after_tick(self);
        // The tick's saves, sounds and interface went first; the loop ends after the tick.
        #[cfg(any(feature = "ats", feature = "lua"))]
        if quit && self.quit.is_none() {
            self.quit = Some(tick);
        }
        if let Some(before) = before {
            let after = self.host.sim().diagnostics.recent();
            self.errors.note(tick, &before, &after);
        }
        self.resolve_looks()
    }

    /// The looks and lights of what the world holds now: the prefabs the tick asked to preload
    /// (BL-2), the scene's lights that moved, and the parts and lights of the entities made in
    /// the run (SPN-2) or still waiting for their files; their warnings are pending lines. After
    /// a load, the sounds of the sources that are gone stop too (SV-6).
    ///
    /// # Errors
    /// None in practice (see `SceneLights::refresh`).
    pub(crate) fn resolve_looks(&mut self) -> Result<()> {
        #[cfg(feature = "audio")]
        crate::audio::after_load(self)?;
        let asked = self.host.sim_mut().resources.get_mut::<crate::Preloads>();
        for prefab in asked.map(crate::Preloads::take).unwrap_or_default() {
            self.preload(&prefab);
        }
        let world = &mut self.host.sim_mut().world;
        let mut lines = self.meshes.resolve_made(world);
        lines.extend(self.meshes.preload_warnings());
        lines.extend(self.lights.refresh(world)?);
        self.pending.extend(lines);
        Ok(())
    }

    /// This run with the models and pictures of the entities it makes loaded on a worker (BL-1):
    /// a tick never waits for a file, an entity shows the marker of a missing model (nothing,
    /// in a run of a pack) until its parts come, whole, and the uploads of a frame stay within
    /// their budget. A window and the Studio's view load so; a run left as it is (a capture, a
    /// test, a headless run) loads in place, so its pictures never depend on timing. The next
    /// scene of a change ([`ProjectRun::change_scene`]) is loaded so too, while this one plays.
    #[must_use]
    pub fn loading_in_background(mut self) -> Self {
        self.meshes.load_in_background();
        self.scenes.load_behind();
        self
    }

    /// This run on the sound card instead of the null output (feature `audio`); without one it
    /// goes on silent with a warning line.
    #[cfg(feature = "window")]
    #[must_use]
    #[cfg_attr(
        not(feature = "audio"),
        expect(unused_mut, reason = "the sound card is opened on the run")
    )]
    pub(crate) fn with_sound_card(mut self) -> Self {
        #[cfg(feature = "audio")]
        if let Err(error) = self.open_audio_device() {
            self.pending.push(format!(
                "atlas run: warning: {error}; the run plays no sound"
            ));
        }
        self
    }

    /// This run with the pipelines of its materials made away from the thread that draws (SH-6):
    /// as a material loads, or by a worker of the renderer, and until then a material shows what
    /// `render.shader.pending` says. A window and the Studio's view run so; a run left as it is
    /// makes them with the first material, so its pictures never depend on timing.
    #[cfg(any(feature = "window", feature = "capture"))]
    #[must_use]
    pub fn making_pipelines_behind(mut self) -> Self {
        self.meshes.pipelines.make_behind();
        self
    }

    /// The files on the worker and the entities whose parts have not come (those of the entry
    /// scene of a run that loads in the background included).
    #[must_use]
    pub fn loading(&self) -> (usize, usize) {
        self.meshes.loading()
    }

    /// Starts loading the models and pictures of the prefab `prefab` (BL-2), so the entity a
    /// spawn of it makes is drawn on the frame of its spawn: on the worker in a run that loads in
    /// the background, in place in one that does not. It answers nothing and changes no state a
    /// tick reads; a prefab the library does not have is a warning line (`ATL-SCENE-0003`). A
    /// system asks for the same through the [`Preloads`](crate::Preloads) resource.
    pub fn preload(&mut self, prefab: &str) {
        if let Err(line) = self.meshes.preload(prefab) {
            self.pending.push(line);
        }
    }

    /// A frame of a presenter begins: the ticks it runs stage the uploads of one frame
    /// (L-runtime-71).
    pub(crate) fn begin_frame(&mut self) {
        self.meshes.begin_frame();
    }

    /// Whether an entity of the entry scene still waits for its models and pictures (a run that
    /// loads in the background, [`Project::load_in_background`](super::Project::load_in_background)):
    /// a window or view draws the run as it is and runs no tick until it is `false` (BL-2).
    #[must_use]
    pub fn scene_loading(&self) -> bool {
        self.meshes.scene_loading()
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

    /// The rate, the seed and the worker threads the run has (the threads started, never 0).
    #[must_use]
    pub fn values(&self) -> super::RunValues {
        self.values
    }

    /// The profile budget table of the project's settings (zone name, milliseconds).
    #[must_use]
    pub fn budgets(&self) -> &[(String, f64)] {
        &self.budgets
    }

    /// The ticks this process ran so far. It never goes back: a recording, `--frames` and the
    /// report count with it. The tick of the game, which a load sets to that of the save, is
    /// the simulation's (`host().sim().tick()`).
    #[must_use]
    pub fn ticks(&self) -> u64 {
        self.ran
    }

    /// The tick that asked the run to end (`quit_game` of a script, or `GameState::quit_game`
    /// of the engine or a project's own system), the first one when several did;
    /// `None` while none has. A loop that drives the run ends after that tick
    /// ([`quit_line`] says so).
    #[must_use]
    pub fn quit_at(&self) -> Option<u64> {
        self.quit
    }

    /// The mouse pointer the run's scripts hold (`pointer_hold`): a window or view gives its
    /// gate this share; a headless run leaves it alone, so a hold answers `false`.
    #[must_use]
    pub fn pointer(&self) -> std::sync::Arc<crate::pointer::PointerShare> {
        self.host
            .sim()
            .resources
            .get::<crate::pointer::PointerShared>()
            .map(|p| std::sync::Arc::clone(&p.0))
            .unwrap_or_default()
    }

    /// The settings of the person who plays, over the project's: also the resource
    /// [`PlayerSettings`](crate::PlayerSettings) of the run, for its systems.
    #[must_use]
    pub fn player_settings(&self) -> crate::PlayerSettings {
        self.settings.clone()
    }

    /// Keeps the settings of the person in the file of the game, reading it now, when the project
    /// asks for it (`player_settings.enabled`); a run that writes into a project has none.
    pub(crate) fn keep_player_settings(&mut self) {
        if let Some(file) = &self.data.settings {
            if let Some(old) = &self.data.old {
                let old = old.join(crate::player_settings::SETTINGS_FILE);
                self.settings.take_old(file, &old);
            }
            let lines = self.settings.keep_in(file);
            self.pending.extend(lines);
        }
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

    /// The meshes and textures of the scene in id order, to upload to a fresh renderer while
    /// no live reload removed anything (the ids then have gaps: see `SceneMeshes::all`).
    #[must_use]
    pub fn uploads(
        &self,
    ) -> (
        Vec<atlas_render::MeshData>,
        Vec<atlas_scene_render::TextureData>,
    ) {
        self.meshes.uploads()
    }

    /// The materials of the scene in id order, to upload after the textures of
    /// [`ProjectRun::uploads`].
    #[must_use]
    pub fn materials(&self) -> Vec<atlas_scene_render::MaterialUpload> {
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
        snapshot.scene = self.meshes.turn();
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
        #[cfg(any(feature = "ats", feature = "lua"))]
        let logged = sim
            .resources
            .get_mut::<crate::script_log::ScriptLogs>()
            .map(crate::script_log::ScriptLogs::drain)
            .unwrap_or_default();
        #[cfg(not(any(feature = "ats", feature = "lua")))]
        let logged: Vec<String> = Vec::new();
        let recent = sim.diagnostics.recent();
        if recent.is_empty() && logged.is_empty() {
            return Ok(lines);
        }
        sim.diagnostics.clear();
        let mut names = BTreeMap::new();
        sim.world.for_each::<(&SceneId,)>(|entity, (id,)| {
            names.insert(slot(entity), id.0.clone());
        })?;
        // The scripts' lines of the tick come before its diagnostics (a cap warning counts them).
        #[cfg(any(feature = "ats", feature = "lua"))]
        lines.extend(logged.iter().map(|l| l.text(&names)));
        lines.extend(recent.iter().map(|d| diagnostic_line(tick, d, &names)));
        Ok(lines)
    }

    /// Lets the scripts' log decide with `filter`, the one the run's log route swaps on a live
    /// change (LOG-6).
    #[cfg(any(feature = "ats", feature = "lua"))]
    pub fn share_log_filter(&mut self, filter: crate::log_route::SharedFilter) {
        if let Some(logs) = self
            .host
            .sim_mut()
            .resources
            .get_mut::<crate::script_log::ScriptLogs>()
        {
            logs.share(filter);
        }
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

/// The line of a run that a quit ended: `atlas run: quit at tick N` (the tick that asked).
#[must_use]
pub fn quit_line(tick: u64) -> String {
    format!("atlas run: quit at tick {tick}")
}

/// The last line of a run.
#[must_use]
pub fn report_line(report: &RunReport) -> String {
    format!(
        "atlas run: {} ticks, {} entities, result {}",
        report.ticks, report.entities, report.hash
    )
}

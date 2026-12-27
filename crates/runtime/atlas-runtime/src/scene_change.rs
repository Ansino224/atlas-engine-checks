//! Going from one scene to another (APP-1, `docs/design/foundations/app-states-and-loading.md`):
//! a menu, a level, the next level, asked for by a script (`scene.change`), by a system
//! ([`SceneChanges`]) or between ticks ([`ProjectRun::change_scene`]).
//!
//! - **The next scene is a run of its own**, built from the project beside the one that plays and
//!   put in its place at the start of a tick, so the new scene is one that just started and
//!   nothing of the old one stays. What a person does goes on: the input, the recording, the
//!   settings, the save slots, the sound device, the window. Entities, values and music do not
//!   (APP-2).
//! - **A scene that does not load changes nothing**: the run that plays was never touched, and
//!   `ATL-PROJECT-0065` says why.
//! - A window builds the next scene on a thread of its own while the old one goes on; a run that
//!   loads in place (a headless run, a capture, a test) builds it at the start of the next tick.
//! - **The tick of a change is in the recording**, as `{ scene: "scenes/level.atl" }`, so a replay
//!   changes there however long its load takes.
//! - The last scene asked for is the one that comes. A restart or a load of the game in the scene
//!   it plays, after the wish, takes its place.

use std::collections::BTreeMap;
use std::mem::swap;
use std::sync::Arc;
use std::thread::JoinHandle;

use atlas_assets::ProjectPath;
use atlas_core::{err, AtlasError, Result};
use atlas_project::errors::{NO_SCENE, SCENE_NOT_LOADED};
use atlas_reflect::Value;

use crate::content::{ContentSource, Writes};
use crate::project::{build_run, Project, ProjectRun};

/// The characters of a scene's name a message shows.
const NAME_SHOWN: usize = 128; // fixed: a path of a project fits; a script may give any text

/// The scenes of a run, for its systems (`ctx.resources.get_mut::<SceneChanges>()`).
pub struct SceneChanges {
    source: Arc<dyn ContentSource>,
    /// The entry scene of the project, and the one the run plays.
    entry: String,
    playing: String,
    wish: Option<String>,
}

impl std::fmt::Debug for SceneChanges {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SceneChanges")
            .field("playing", &self.playing)
            .field("wish", &self.wish)
            .finish_non_exhaustive()
    }
}

impl SceneChanges {
    pub(crate) fn new(source: &Arc<dyn ContentSource>, entry: &str, playing: &str) -> Self {
        Self {
            source: Arc::clone(source),
            entry: entry.to_owned(),
            playing: playing.to_owned(),
            wish: None,
        }
    }

    /// Asks for `scene`, a path of the project such as `scenes/level.atl`: the run goes there
    /// after this tick, once it is loaded. The last one asked for wins.
    ///
    /// # Errors
    /// `ATL-PROJECT-0064` when the project (or the pack of an exported game) has no such file;
    /// what was asked before stays.
    pub fn change(&mut self, scene: &str) -> Result<()> {
        self.check(scene)?;
        self.go_to(scene.to_owned());
        Ok(())
    }

    /// Whether the project has the file `scene`.
    ///
    /// # Errors
    /// `ATL-PROJECT-0064`.
    pub(crate) fn check(&self, scene: &str) -> Result<()> {
        if ProjectPath::new(scene).is_ok() && self.source.size(scene).is_ok() {
            return Ok(());
        }
        let shown: String = scene.chars().take(NAME_SHOWN).collect();
        Err(err!(NO_SCENE, scene = shown))
    }

    /// Asks for a `scene` that [`SceneChanges::check`] took.
    pub(crate) fn go_to(&mut self, scene: String) {
        self.wish = Some(scene);
    }
}

/// A scene the run is to go to.
pub(crate) struct Wanted {
    scene: String,
    /// The save that asks for it, whose game it goes on with.
    #[cfg(feature = "saves")]
    pub(crate) save: Option<(String, Box<atlas_save::SaveFile>)>,
}

impl Wanted {
    pub(crate) fn fresh(scene: String) -> Self {
        Self {
            scene,
            #[cfg(feature = "saves")]
            save: None,
        }
    }

    /// The slot of the save.
    #[cfg(feature = "saves")]
    fn slot(&self) -> Option<&str> {
        self.save.as_ref().map(|(slot, _)| slot.as_str())
    }

    #[cfg(not(feature = "saves"))]
    #[expect(clippy::unused_self, reason = "no save in this build")]
    fn slot(&self) -> Option<&str> {
        None
    }

    /// What a recording keeps of the change, and a replay reads with [`recorded`].
    fn event(&self) -> Value {
        let text = |name: &str, text: &str| (name.to_owned(), Value::Str(text.to_owned()));
        let mut fields = vec![text("scene", &self.scene)];
        fields.extend(self.slot().map(|slot| text("from", slot)));
        Value::Struct(fields)
    }
}

/// The change a recorded input event says: the scene and the slot of its save.
pub(crate) fn recorded(value: &Value) -> Option<(String, Option<String>)> {
    let text = |name: &str| match value.field(name) {
        Some(Value::Str(text)) => Some(text.clone()),
        _ => None,
    };
    Some((text("scene")?, text("from")))
}

/// What a test does before each load of a scene, on its thread.
#[cfg(test)]
type Gate = Arc<dyn Fn() + Send + Sync>;

/// What a run needs to make the run of another scene, and the change on its way.
pub(crate) struct Scenes {
    source: Arc<dyn ContentSource>,
    writes: Writes,
    /// What the project registered, for the next run.
    project: Project,
    /// Whether the next scene is loaded on a thread of its own.
    behind: bool,
    pub(crate) wanted: Option<Wanted>,
    building: Option<(String, JoinHandle<Result<Box<ProjectRun>>>)>,
    /// The changes of the recording a replay follows, by tick.
    recorded: Option<BTreeMap<u64, (String, Option<String>)>>,
    #[cfg(test)]
    gate: Option<Gate>,
}

impl Scenes {
    /// For the run that `project`, read from `source`, is about to be.
    pub(crate) fn new(
        source: &Arc<dyn ContentSource>,
        writes: &Writes,
        project: &mut Project,
    ) -> Result<Self> {
        Ok(Self {
            source: Arc::clone(source),
            writes: writes.clone(),
            project: project.twin()?,
            behind: project.background,
            wanted: None,
            building: None,
            recorded: None,
            #[cfg(test)]
            gate: None,
        })
    }

    /// The next scenes are loaded on a thread of their own.
    pub(crate) fn load_behind(&mut self) {
        self.behind = true;
    }

    /// Changes when the recording did, by tick, and at no other time.
    pub(crate) fn replay(&mut self, changes: BTreeMap<u64, (String, Option<String>)>) {
        self.recorded = Some(changes);
    }

    /// The scene on its thread.
    #[cfg(test)]
    pub(crate) fn loading(&self) -> Option<&str> {
        self.building.as_ref().map(|(scene, _)| scene.as_str())
    }

    #[cfg(test)]
    pub(crate) fn set_gate(&mut self, gate: Gate) {
        self.gate = Some(gate);
    }

    /// What makes the run of `scene` as `values` say.
    fn builder(
        &mut self,
        scene: &str,
        values: crate::RunValues,
    ) -> Result<impl FnOnce() -> Result<Box<ProjectRun>> + Send + 'static> {
        let mut project = self.project.twin()?;
        project.scene = Some(scene.to_owned());
        project.threads(values.threads);
        project.run_at(Some(values.seed), Some(values.rate_hz));
        let (source, writes) = (Arc::clone(&self.source), self.writes.clone());
        #[cfg(test)]
        let gate = self.gate.clone();
        Ok(move || {
            #[cfg(test)]
            if let Some(gate) = gate {
                gate();
            }
            build_run(source, &writes, project).map(Box::new)
        })
    }

    /// Starts loading the wanted scene on its thread, when scenes load there and none does. One
    /// that nobody wants any more ends first, so at most two scenes are there at once.
    fn start(&mut self, values: crate::RunValues) -> Result<()> {
        let Some(wanted) = self.wanted.as_ref().filter(|_| self.behind) else {
            return Ok(());
        };
        match &self.building {
            Some((scene, load)) if *scene == wanted.scene || !load.is_finished() => return Ok(()),
            _ => {}
        }
        let scene = wanted.scene.clone();
        let build = self.builder(&scene, values)?;
        let thread = std::thread::Builder::new().name("atlas-scene".to_owned());
        let load = thread
            .spawn(build)
            .map_err(|e| AtlasError::Internal(format!("no thread to load a scene: {e}")))?;
        self.building = Some((scene, load));
        Ok(())
    }

    /// Whether the wanted scene can come now.
    pub(crate) fn ready(&self) -> bool {
        match (&self.wanted, &self.building) {
            (None, _) => false,
            (Some(wanted), Some((scene, load))) if self.behind => {
                *scene == wanted.scene && load.is_finished()
            }
            _ => !self.behind,
        }
    }

    /// The run of `scene`: the one its thread loads, or made here.
    fn take(&mut self, scene: &str, values: crate::RunValues) -> Result<Box<ProjectRun>> {
        match self.building.take() {
            Some((built, load)) if built == scene => load.join().unwrap_or_else(|_| {
                Err(AtlasError::Internal(
                    "the thread that loads it failed".into(),
                ))
            }),
            other => {
                self.building = other;
                self.builder(scene, values)?()
            }
        }
    }
}

/// After a tick: what its systems and scripts asked for.
pub(crate) fn after_tick(run: &mut ProjectRun) {
    let changes = run.host.sim_mut().resources.get_mut::<SceneChanges>();
    if let Some(scene) = changes.and_then(|changes| changes.wish.take()) {
        run.scenes.wanted = Some(Wanted::fresh(scene));
    }
}

/// The start of a tick: the wanted scene comes when it is loaded or, in a replay, when the
/// recording says. One that does not load is a diagnostic of the run.
///
/// # Errors
/// The recorder refuses the event (it never does for a tick at or after the last one).
pub(crate) fn boundary(run: &mut ProjectRun) -> Result<()> {
    let tick = run.ticks();
    let values = run.values;
    if let Err(error) = run.scenes.start(values) {
        // No thread to load it on: the scene comes as in a run that loads in place.
        run.scenes.behind = false;
        tell(run, &error);
        return Ok(());
    }
    let scenes = &mut run.scenes;
    if let Some(changes) = &mut scenes.recorded {
        let Some((scene, from)) = changes.remove(&tick) else {
            return Ok(());
        };
        let same = |w: &Wanted| w.scene == scene && w.slot() == from.as_deref();
        if scenes.wanted.as_ref().is_none_or(|w| !same(w)) {
            scenes.wanted = Some(Wanted::fresh(scene));
        }
    } else if !scenes.ready() {
        return Ok(());
    }
    let Some(wanted) = scenes.wanted.take() else {
        return Ok(());
    };
    let event = wanted.event();
    if let Err(error) = go(run, &wanted) {
        tell(run, &error);
        return Ok(());
    }
    match &mut run.recorder {
        Some(recorder) => recorder.input(tick, event),
        None => Ok(()),
    }
}

/// Reports `error` of a change in the run that goes on.
fn tell(run: &ProjectRun, error: &AtlasError) {
    let failed = error.to_diagnostic();
    let failed = failed.with_context("tick", run.ticks().to_string());
    let failed = failed.with_subject(format!("scene:{}", run.scene));
    run.host.sim().diagnostics.report(failed);
}

/// Puts the run of the wanted scene in the place of `run`, now.
///
/// # Errors
/// `ATL-PROJECT-0065` for a scene that does not load; what refuses its save. `run` is as it was.
pub(crate) fn go(run: &mut ProjectRun, wanted: &Wanted) -> Result<()> {
    let heart = run.heart.clone();
    let values = run.values;
    let mut load = || run.scenes.take(&wanted.scene, values);
    let made = match &heart {
        Some(heart) => heart.work("runtime.scene", load),
        None => load(),
    };
    #[cfg_attr(
        not(feature = "saves"),
        expect(unused_mut, reason = "a save goes in it")
    )]
    let mut next = made.map_err(|error| {
        err!(
            SCENE_NOT_LOADED,
            scene = wanted.scene,
            current = run.scene,
            reason = error
        )
    })?;
    #[cfg(feature = "saves")]
    if let Some((slot, file)) = &wanted.save {
        let sim = next.host.sim_mut();
        for warning in crate::saves::put(sim, slot, file)? {
            sim.diagnostics.report(warning);
        }
    }
    take_over(*next, run)
}

/// Gives `next`, a run that has not ticked, what goes on of `run`, and puts it in its place.
fn take_over(mut next: ProjectRun, run: &mut ProjectRun) -> Result<()> {
    let mut lines = run.diagnostic_lines()?;
    lines.push(format!(
        "atlas run: scene {}: {} entities",
        next.scene,
        next.host.sim().world.len()
    ));
    lines.append(&mut next.pending);
    next.pending = lines;
    swap(&mut next.input, &mut run.input);
    swap(&mut next.recorder, &mut run.recorder);
    swap(&mut next.data, &mut run.data);
    swap(&mut next.heart, &mut run.heart);
    swap(&mut next.tail, &mut run.tail);
    swap(&mut next.panics, &mut run.panics);
    swap(&mut next.errors, &mut run.errors);
    (next.ran, next.quit, next.a_persons) = (run.ran, run.quit, run.a_persons);
    (next.report_settings, next.log_settings) = (run.report_settings, run.log_settings.clone());
    next.settings = run.settings.clone();
    next.scenes.behind = run.scenes.behind;
    next.scenes.recorded = run.scenes.recorded.take();
    #[cfg(test)]
    {
        next.scenes.gate = run.scenes.gate.take();
    }
    let tick = next.ran;
    let (now, before) = (next.host.sim_mut(), run.host.sim_mut());
    now.resources.insert(run.settings.clone());
    if let Some(pointer) = before.resources.remove::<crate::pointer::PointerShared>() {
        // Who held it is gone.
        if pointer.0.wished() {
            pointer.0.ask(false);
        }
        now.resources.insert(pointer);
    }
    #[cfg(any(feature = "ats", feature = "lua"))]
    if let Some(logs) = before.resources.remove::<crate::script_log::ScriptLogs>() {
        now.resources.insert(logs);
    }
    #[cfg(feature = "saves")]
    crate::saves::go_on(now, before);
    next.meshes.go_on(&mut run.meshes, next.shading.as_ref());
    #[cfg(feature = "audio")]
    if let Err(error) = crate::audio::go_on(&mut next, run.audio.take(), tick) {
        // From here the change is made: what fails is said, and the scene plays.
        next.pending.push(format!("atlas run: warning: {error}"));
    }
    #[cfg(not(feature = "audio"))]
    let _ = tick;
    #[cfg(feature = "live-reload")]
    if let Err(error) = crate::live::go_on(&mut next, &mut run.live) {
        next.pending.push(format!("atlas run: warning: {error}"));
    }
    *run = next;
    Ok(())
}

impl ProjectRun {
    /// The scene the run plays, as a path of the project: its entry scene until it changes.
    #[must_use]
    pub fn scene(&self) -> &str {
        &self.scene
    }

    /// The scene the run is to go to, while it is on its way.
    #[must_use]
    pub fn changing_to(&self) -> Option<&str> {
        self.scenes.wanted.as_ref().map(|w| w.scene.as_str())
    }

    /// Asks for another scene of the project, between ticks: the game goes on until it is loaded
    /// and then plays it from the start of a tick, as at the start of a run (see the module page,
    /// *From one scene to another*). A run that loads in place has it at the next tick. The scene
    /// it plays, asked for, starts again. A scene that does not load is a diagnostic of the run
    /// (`ATL-PROJECT-0065`), which goes on in the one it has.
    ///
    /// # Errors
    /// `ATL-PROJECT-0064` when the project has no such file.
    pub fn change_scene(&mut self, scene: &str) -> Result<()> {
        if let Some(scenes) = self.host.sim().resources.get::<SceneChanges>() {
            scenes.check(scene)?;
        }
        self.scenes.wanted = Some(Wanted::fresh(scene.to_owned()));
        Ok(())
    }
}

/// The scene of a save.
#[cfg(feature = "saves")]
pub(crate) mod saved {
    use atlas_format::{Document, Header};
    use atlas_replay::{own_text, read_own_text};
    use atlas_save::errors::BAD_WORLD;
    use atlas_save::{Chosen, SaveFile, CHOSEN_SECTION};
    use atlas_sim::Simulation;

    use super::{err, Result, SceneChanges, Value, Wanted};

    /// The section, which a save made in the entry scene does not have.
    const SECTION: &str = "scene"; // fixed: the name of the section
    const SCENE_STATE_TYPE: &str = "scene_state"; // fixed: the format name of formats.toml
    /// The version this build writes and reads.
    pub(crate) const SCENE_STATE_VERSION: u32 = 1; // fixed: the schema version of the section

    /// Writes the scene of the run of `sim` in `file`.
    pub(crate) fn add(sim: &Simulation, file: &mut SaveFile) -> Result<()> {
        let scenes = sim.resources.get::<SceneChanges>();
        let Some(scenes) = scenes.filter(|s| s.playing != s.entry) else {
            return Ok(());
        };
        file.add_section(SECTION, scene_text(&scenes.playing)?.into_bytes());
        Ok(())
    }

    /// The section of a save made in `scene`.
    pub(crate) fn scene_text(scene: &str) -> Result<String> {
        own_text(&Document {
            header: Header {
                doc_type: SCENE_STATE_TYPE.to_owned(),
                version: SCENE_STATE_VERSION,
                schema: None,
            },
            value: Value::Struct(vec![("scene".to_owned(), Value::Str(scene.to_owned()))]),
        })
    }

    /// The scene in the section `bytes` of the save `slot`.
    ///
    /// # Errors
    /// `ATL-SAVE-0010` for a section that is not this document; the errors of the format.
    pub(crate) fn scene_of(slot: &str, bytes: &[u8]) -> Result<String> {
        let bad = || {
            let reason = "its scene section is not a scene state";
            err!(BAD_WORLD, file = slot, reason = reason)
        };
        let text = std::str::from_utf8(bytes).map_err(|_| bad())?;
        let document = read_own_text(slot, text)?;
        if document.header.doc_type != SCENE_STATE_TYPE {
            return Err(bad());
        }
        document.expect_version(slot, SCENE_STATE_VERSION)?;
        match document.value.field("scene") {
            Some(Value::Str(scene)) => Ok(scene.clone()),
            _ => Err(bad()),
        }
    }

    /// The change that loading the save `file` of `slot` asks of the run of `sim`; `None` when it
    /// was made in the scene the run plays.
    ///
    /// # Errors
    /// `ATL-PROJECT-0064` for a save of the whole run in a scene the game no longer has; a section
    /// that does not read. A save of a save kind loads in the scene that plays when its own is
    /// gone, which refuses the entities it holds (`ATL-SAVE-0015`).
    pub(crate) fn elsewhere(
        sim: &Simulation,
        slot: &str,
        file: SaveFile,
    ) -> Result<std::result::Result<SaveFile, Wanted>> {
        let Some(scenes) = sim.resources.get::<SceneChanges>() else {
            return Ok(Ok(file));
        };
        let chosen = file.section(CHOSEN_SECTION);
        let scene = match (chosen, file.section(SECTION)) {
            (Some(chosen), _) => Chosen::decode(slot, chosen)?.scene,
            (None, Some(bytes)) => scene_of(slot, bytes)?,
            (None, None) => scenes.entry.clone(),
        };
        if scene == scenes.playing {
            return Ok(Ok(file));
        }
        if let Err(error) = scenes.check(&scene) {
            return if chosen.is_some() {
                Ok(Ok(file))
            } else {
                Err(error)
            };
        }
        Ok(Err(Wanted {
            scene,
            save: Some((slot.to_owned(), Box::new(file))),
        }))
    }
}

//! Live reload of a project run (feature `live-reload`; `JasperEngine` lesson 2 adapted, script
//! slice S4b).
//!
//! ```text
//!   frame:  poll_files(now) ── PollWatcher ── changed paths ── ReloadQueue (worker: read,
//!           hash, compile or parse)
//!   tick N: boundary ── ready reloads swapped in ── recorded at tick N ── systems run
//! ```
//!
//! - **What reloads.** The project's `.as` scripts (module variables kept by name and type,
//!   [`atlas_script_as::ScriptSystem::keep_state_of`]), its Lua scripts (a new state: Lua globals
//!   start again and the line says so), the interface screens of the scene's `UiScreen`
//!   entities, and the models and pictures its `Mesh` components draw (a model whose picture
//!   changed is imported again), and the sound files in use, their import settings and the sound
//!   assets in use (AU-P5b: the voices that play keep the old sound). The entry scene itself is not swapped under a running game: a
//!   line says to restart the run.
//! - **Keep the old version.** A file that does not read, parse, import or compile changes
//!   nothing and gives one line with `ATL-ASSET-0010`, naming the file and the line.
//! - **Deterministic.** The work runs on a worker, but a reload changes the run only at a tick
//!   boundary, and a recording keeps it as an input event of that tick
//!   (`{ reload: [ { path, hash } ] }`); a replay performs it at the same tick when the file
//!   holds the recorded bytes and says `ATL-ASSET-0011` when it does not.
//! - **Off costs nothing.** Without the feature none of this is compiled; with it, a run that
//!   never watches reads no folder and starts no thread.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use atlas_assets::errors::RELOAD_DIFFERS;
use atlas_assets::{
    kept_old, FileWatcher, PollWatcher, Project as Files, ProjectPath, ReloadQueue, WatchOptions,
};
use atlas_core::{err, AtlasError, Result};
use atlas_history::Hash;
use atlas_reflect::Value;
use atlas_script_as::{Bindings, ScriptSystem};

use crate::project::ProjectRun;
use crate::script_state::{lock, Slot};
#[cfg(feature = "audio")]
use crate::sound_files::{reload_asset, reload_file, SoundReload};

/// The scripts of a run by file, with the bindings they compile against: put in the
/// simulation's resources at load, taken by [`Live::new`].
pub(crate) struct Slots<T> {
    pub(crate) bindings: Arc<Bindings>,
    pub(crate) scripts: BTreeMap<String, Slot<T>>,
}

/// The Lua scripts of a run.
#[cfg(feature = "lua")]
pub(crate) type LuaSlots = Slots<atlas_script_lua::LuaSystem>;

/// What a reload of one file is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Script,
    #[cfg(feature = "lua")]
    Lua,
    #[cfg(feature = "game-ui")]
    Screen,
    /// A sound file, its settings document or a sound asset.
    #[cfg(feature = "audio")]
    Sound,
    Asset,
    Scene,
}

/// What the worker made of a file.
enum Made {
    Script(Result<Box<ScriptSystem>>),
    #[cfg(feature = "lua")]
    Lua(Result<Box<atlas_script_lua::LuaSystem>>),
    #[cfg(feature = "game-ui")]
    Screen(Result<atlas_ui_runtime::UiDocument>),
    #[cfg(feature = "audio")]
    Sound(Result<SoundReload>),
    /// Imported at the boundary (models and pictures go into the run's library).
    Nothing,
}

/// A reload ready to be swapped in: the file, its new text (for the line of an error), the hash
/// of its bytes and what was made of them.
struct Ready {
    path: String,
    kind: Kind,
    text: Option<String>,
    hash: Hash,
    made: Made,
}

/// The live-reload state of a run.
pub(crate) struct Live {
    files: Option<Files>,
    watcher: Option<Box<dyn FileWatcher>>,
    queue: ReloadQueue<Result<Ready>>,
    /// Reloads taken from the queue and not yet swapped in.
    waiting: Vec<Ready>,
    scripts: Option<Slots<ScriptSystem>>,
    #[cfg(feature = "lua")]
    lua: Option<LuaSlots>,
    scene: String,
    /// The reloads a replayed recording made, by tick: path and content hash.
    replayed: BTreeMap<u64, Vec<(String, String)>>,
}

impl std::fmt::Debug for Live {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Live")
            .field("watching", &self.watcher.is_some())
            .field("queue", &self.queue)
            .finish_non_exhaustive()
    }
}

/// The value a recording keeps for the reloads of one tick.
pub(crate) fn record_value(done: &[(String, String)]) -> Value {
    let items = done
        .iter()
        .map(|(path, hash)| {
            Value::Struct(vec![
                ("path".into(), Value::Str(path.clone())),
                ("hash".into(), Value::Str(hash.clone())),
            ])
        })
        .collect();
    Value::Struct(vec![("reload".into(), Value::List(items))])
}

/// The reloads of a recorded input event (`None` when it is a tick input).
pub(crate) fn recorded(value: &Value) -> Option<Vec<(String, String)>> {
    let Some(Value::List(items)) = value.field("reload") else {
        return None;
    };
    Some(
        items
            .iter()
            .filter_map(|item| match (item.field("path"), item.field("hash")) {
                (Some(Value::Str(p)), Some(Value::Str(h))) => Some((p.clone(), h.clone())),
                _ => None,
            })
            .collect(),
    )
}

/// What the reload of a sound reads, taken from the run.
#[cfg(feature = "audio")]
struct SoundWork {
    source: Arc<dyn crate::content::ContentSource>,
    /// The sound file the path is, or is the settings of; `None` for a sound asset.
    file: Option<String>,
    /// The files already read.
    known: std::collections::BTreeSet<String>,
}

#[cfg(feature = "audio")]
impl SoundWork {
    fn of(run: &ProjectRun, path: &str) -> Option<Self> {
        let files = &run.audio.as_ref()?.files;
        Some(Self {
            source: Arc::clone(&run.source),
            file: files.file_of(path).map(str::to_owned),
            known: files.known(),
        })
    }

    /// The reload of `path`, whose content is `bytes` (`None` for a file that is gone).
    fn make(&self, path: &str, bytes: Option<&[u8]>) -> Result<SoundReload> {
        let source = self.source.as_ref();
        match &self.file {
            Some(file) => reload_file(source, file, (path, bytes)),
            None => reload_asset(source, path, bytes.unwrap_or_default(), &self.known),
        }
    }
}

/// The files a reload is made from, and what each kind needs besides.
struct Work {
    scripts: Option<Arc<Bindings>>,
    #[cfg(feature = "lua")]
    lua: Option<Arc<Bindings>>,
    #[cfg(feature = "audio")]
    sound: Option<SoundWork>,
}

/// Reads `path` and makes what a reload of `kind` needs from it (on the worker).
fn make(files: &Files, path: &str, kind: Kind, work: &Work) -> Result<Ready> {
    let file = ProjectPath::new(path)?;
    let bytes = match files.read_bytes(&file) {
        Ok(bytes) => bytes,
        // A sound whose settings document is gone has the default settings.
        #[cfg(feature = "audio")]
        Err(_) if kind == Kind::Sound && !files.exists(&file) => {
            return Ok(Ready {
                path: path.to_owned(),
                kind,
                text: None,
                hash: Hash::of(&[]),
                made: Made::Sound(make_sound(work, path, None)),
            });
        }
        Err(error) => return Err(error),
    };
    let hash = Hash::of(&bytes);
    #[cfg(feature = "audio")]
    if kind == Kind::Sound {
        let made = Made::Sound(make_sound(work, path, Some(&bytes)));
        return Ok(Ready {
            path: path.to_owned(),
            kind,
            text: String::from_utf8(bytes).ok(),
            hash,
            made,
        });
    }
    let text = String::from_utf8(bytes).ok();
    let source = text.as_deref().unwrap_or_default();
    let made = match kind {
        Kind::Script => Made::Script(match &work.scripts {
            Some(bindings) => ScriptSystem::load(path, source, bindings).map(Box::new),
            None => Err(AtlasError::Internal(
                "the run has no script bindings".into(),
            )),
        }),
        #[cfg(feature = "lua")]
        Kind::Lua => Made::Lua(match &work.lua {
            Some(bindings) => {
                let limits = atlas_script_lua::LuaLimits::default();
                atlas_script_lua::LuaSystem::load_with(path, source, bindings, limits).map(Box::new)
            }
            None => Err(AtlasError::Internal("the run has no Lua bindings".into())),
        }),
        #[cfg(feature = "game-ui")]
        Kind::Screen => Made::Screen(atlas_ui_runtime::parse_document(path, source)),
        #[cfg(feature = "audio")]
        Kind::Sound => Made::Nothing,
        Kind::Asset | Kind::Scene => Made::Nothing,
    };
    Ok(Ready {
        path: path.to_owned(),
        kind,
        text,
        hash,
        made,
    })
}

/// What the changed sound `path` is now.
#[cfg(feature = "audio")]
fn make_sound(work: &Work, path: &str, bytes: Option<&[u8]>) -> Result<SoundReload> {
    let sound = work.sound.as_ref();
    sound.map_or_else(
        || Err(AtlasError::Internal("the run has no sound".into())),
        |work| work.make(path, bytes),
    )
}

impl Live {
    /// The live state of a run loaded from the folder `dir` (none for a pack, which never
    /// changes) with the entry scene `scene`: takes the script slots the loaders put in `sim`'s
    /// resources. Nothing is read and no thread starts.
    pub(crate) fn new(dir: Option<&Path>, scene: &str, sim: &mut atlas_sim::Simulation) -> Self {
        Self {
            files: dir.and_then(|dir| Files::open(dir).ok()),
            watcher: None,
            queue: ReloadQueue::new(),
            waiting: Vec::new(),
            scripts: sim.resources.remove::<Slots<ScriptSystem>>(),
            #[cfg(feature = "lua")]
            lua: sim.resources.remove::<LuaSlots>(),
            scene: scene.to_owned(),
            replayed: BTreeMap::new(),
        }
    }

    /// Keeps the reloads of a replayed recording, by tick.
    pub(crate) fn replay(&mut self, reloads: BTreeMap<u64, Vec<(String, String)>>) {
        self.replayed = reloads;
    }

    /// Queues the reload of `path` on the worker.
    fn submit(&mut self, path: ProjectPath, kind: Kind, work: Work) -> Result<()> {
        let Some(files) = self.files.clone() else {
            return Ok(());
        };
        let name = path.as_str().to_owned();
        self.queue
            .submit(path, move || make(&files, &name, kind, &work))
    }
}

/// What the reload of `path` in `run` needs.
fn work_of(run: &ProjectRun, path: &str, kind: Kind) -> Work {
    #[cfg(not(feature = "audio"))]
    let _ = (path, kind);
    let live = &run.live;
    Work {
        scripts: live.scripts.as_ref().map(|s| Arc::clone(&s.bindings)),
        #[cfg(feature = "lua")]
        lua: live.lua.as_ref().map(|s| Arc::clone(&s.bindings)),
        #[cfg(feature = "audio")]
        sound: (kind == Kind::Sound)
            .then(|| SoundWork::of(run, path))
            .flatten(),
    }
}

/// Makes the reload of `path` in `run` on this thread (a replay needs it at once).
fn make_now(run: &ProjectRun, path: &str, kind: Kind) -> Result<Ready> {
    let files = run
        .live
        .files
        .as_ref()
        .ok_or_else(|| AtlasError::Internal("the project folder cannot be opened".into()))?;
    make(files, path, kind, &work_of(run, path, kind))
}

/// What a changed file of `run` is, if the run uses it.
fn kind_of(run: &ProjectRun, path: &str) -> Option<Kind> {
    let live = &run.live;
    if live
        .scripts
        .as_ref()
        .is_some_and(|s| s.scripts.contains_key(path))
    {
        return Some(Kind::Script);
    }
    #[cfg(feature = "lua")]
    if live
        .lua
        .as_ref()
        .is_some_and(|s| s.scripts.contains_key(path))
    {
        return Some(Kind::Lua);
    }
    #[cfg(feature = "game-ui")]
    if crate::game_ui::shows(run, path) {
        return Some(Kind::Screen);
    }
    // A prefab is flattened into the scene and spawned from at load (SPN-1, SPN-3), so a change
    // to one asks for a restart, as the scene does (L-runtime-69).
    let prefab = path.starts_with("prefabs/")
        && std::path::Path::new(path)
            .extension()
            .is_some_and(|e| e == "atl");
    if path == live.scene || prefab {
        return Some(Kind::Scene);
    }
    #[cfg(feature = "audio")]
    if let Some(audio) = &run.audio {
        if audio.files.file_of(path).is_some() || audio.files.has_asset(path) {
            return Some(Kind::Sound);
        }
    }
    run.meshes.uses(path).then_some(Kind::Asset)
}

impl ProjectRun {
    /// Starts watching the project folder with the default poll ([`WatchOptions::default`]):
    /// from now on [`ProjectRun::poll_files`] finds the files that changed. A window run of a
    /// build with live reload does this by itself.
    ///
    /// # Errors
    /// The project folder cannot be listed.
    pub fn watch(&mut self) -> Result<()> {
        self.watch_with(WatchOptions::default())
    }

    /// [`ProjectRun::watch`] with another poll interval and quiet window.
    ///
    /// # Errors
    /// The project folder cannot be listed; a run of a pack has none (`InvalidArgument`).
    pub fn watch_with(&mut self, options: WatchOptions) -> Result<()> {
        let folder = self.folder.as_deref().ok_or_else(|| {
            AtlasError::InvalidArgument("a run of a pack has no project folder to watch".into())
        })?;
        let files = Files::open(folder)?;
        let watcher = PollWatcher::new(files.clone(), options)?;
        self.live.files = Some(files);
        self.live.watcher = Some(Box::new(watcher));
        Ok(())
    }

    /// Asks the watcher which files changed (`now` is the caller's monotonic time) and queues
    /// the reload of each file the run uses; returns how many were queued. Without a watcher it
    /// reads nothing.
    ///
    /// # Errors
    /// The watcher cannot list the folder, or the worker cannot start.
    pub fn poll_files(&mut self, now: Duration) -> Result<usize> {
        let Some(watcher) = self.live.watcher.as_mut() else {
            return Ok(0);
        };
        let changed = watcher.poll(now)?;
        let mut queued = 0;
        for path in changed {
            if let Some(kind) = kind_of(self, path.as_str()) {
                let work = work_of(self, path.as_str(), kind);
                self.live.submit(path, kind, work)?;
                queued += 1;
            }
        }
        Ok(queued)
    }

    /// Waits for the queued reloads (a headless host, a test); they are swapped in at the next
    /// tick boundary.
    pub fn wait_reloads(&mut self) {
        let done = self.live.queue.wait();
        self.take_done(done);
    }

    /// Whether a reload worker was started.
    #[must_use]
    pub fn reload_worker_started(&self) -> bool {
        self.live.queue.started()
    }

    fn take_done(&mut self, done: Vec<(ProjectPath, Result<Result<Ready>>)>) {
        for (path, result) in done {
            match result.and_then(|r| r) {
                Ok(ready) => self.live.waiting.push(ready),
                Err(error) => self.pending.push(kept_line(path.as_str(), None, &error)),
            }
        }
    }
}

/// The line of a reload that kept the old version.
fn kept_line(path: &str, text: Option<&str>, error: &AtlasError) -> String {
    format!("atlas run: warning: {}", kept_old(path, text, error))
}

/// The tick boundary: swaps in the reloads that are ready (or, in a replay, the ones the
/// recording made at this tick) and records them.
///
/// # Errors
/// The recorder refuses the event (it never does for a tick at or after the last one).
pub(crate) fn boundary(run: &mut ProjectRun) -> Result<()> {
    let tick = run.ticks();
    let mut ready = std::mem::take(&mut run.live.waiting);
    let done = run.live.queue.ready();
    if !done.is_empty() {
        run.take_done(done);
        ready.append(&mut run.live.waiting);
    }
    if let Some(recorded) = run.live.replayed.remove(&tick) {
        ready.extend(replayed(run, tick, recorded));
    }
    if ready.is_empty() {
        return Ok(());
    }
    let mut applied = Vec::new();
    for reload in ready {
        let (path, hash) = (reload.path.clone(), reload.hash.to_string());
        if apply(run, reload) {
            applied.push((path, hash));
        }
    }
    if let (Some(recorder), false) = (run.recorder.as_mut(), applied.is_empty()) {
        recorder.input(tick, record_value(&applied))?;
    }
    Ok(())
}

/// The reloads a recording made at `tick`, made now from the files when they hold the recorded
/// bytes; a line for each that does not.
fn replayed(run: &mut ProjectRun, tick: u64, recorded: Vec<(String, String)>) -> Vec<Ready> {
    let mut out = Vec::new();
    for (path, hash) in recorded {
        let Some(kind) = kind_of(run, &path) else {
            continue;
        };
        match make_now(run, &path, kind) {
            Ok(ready) if ready.hash.to_string() == hash => out.push(ready),
            other => {
                let actual = other.map_or_else(|_| "nothing".to_owned(), |r| r.hash.to_string());
                let error = err!(
                    RELOAD_DIFFERS,
                    file = path,
                    tick = tick,
                    recorded = hash,
                    actual = actual
                );
                run.pending.push(format!("atlas run: warning: {error}"));
            }
        }
    }
    out
}

/// Swaps one reload in; `false` (and a line) when it kept the old version.
fn apply(run: &mut ProjectRun, reload: Ready) -> bool {
    let Ready {
        path,
        kind,
        text,
        made,
        ..
    } = reload;
    let kept = |error: &AtlasError| kept_line(&path, text.as_deref(), error);
    let outcome: std::result::Result<String, String> = match (kind, made) {
        (Kind::Script, Made::Script(made)) => swap_script(run, &path, made).map_err(|e| kept(&e)),
        #[cfg(feature = "lua")]
        (Kind::Lua, Made::Lua(made)) => swap_lua(run, &path, made).map_err(|e| kept(&e)),
        #[cfg(feature = "game-ui")]
        (Kind::Screen, Made::Screen(made)) => made
            .and_then(|doc| crate::game_ui::reload_screen(run, &path, doc))
            .map(|()| format!("atlas run: reloaded {path}"))
            .map_err(|e| kept(&e)),
        #[cfg(feature = "audio")]
        (Kind::Sound, Made::Sound(made)) => made
            .and_then(|made| match run.audio.as_mut() {
                Some(audio) => audio.files.swap(made),
                None => Ok(()),
            })
            .map(|()| format!("atlas run: reloaded {path}"))
            .map_err(|e| kept(&e)),
        (Kind::Asset, _) => {
            let world = &mut run.host.sim_mut().world;
            run.meshes
                .reload(&path, world)
                .map(|()| format!("atlas run: reloaded {path}"))
                .map_err(|e| kept(&e))
        }
        (Kind::Scene, _) => Err(format!(
            "atlas run: warning: {path} changed on disk; restart the run to load it"
        )),
        _ => Err(format!(
            "atlas run: warning: {path} changed kind while it was reloaded; it was not reloaded"
        )),
    };
    match outcome {
        Ok(line) => {
            run.pending.push(line);
            true
        }
        Err(line) => {
            run.pending.push(line);
            false
        }
    }
}

/// Swaps the `.as` script at `path` for `made`, carrying its module variables.
fn swap_script(run: &ProjectRun, path: &str, made: Result<Box<ScriptSystem>>) -> Result<String> {
    let mut new = made?;
    let slot = run
        .live
        .scripts
        .as_ref()
        .and_then(|s| s.scripts.get(path))
        .ok_or_else(|| AtlasError::Internal(format!("{path} is not a script of the run")))?;
    let mut old = lock(slot);
    let carry = new.keep_state_of(&old)?;
    *old = *new;
    let mut line = format!("atlas run: reloaded {path}");
    if !carry.reset.is_empty() {
        let _ = write!(
            line,
            "; new type, initial value: {}",
            carry.reset.join(", ")
        );
    }
    if !carry.dropped.is_empty() {
        let _ = write!(line, "; dropped: {}", carry.dropped.join(", "));
    }
    Ok(line)
}

/// Swaps the Lua script at `path` for `made` (a new state).
#[cfg(feature = "lua")]
fn swap_lua(
    run: &ProjectRun,
    path: &str,
    made: Result<Box<atlas_script_lua::LuaSystem>>,
) -> Result<String> {
    let new = made?;
    let slot = run
        .live
        .lua
        .as_ref()
        .and_then(|s| s.scripts.get(path))
        .ok_or_else(|| AtlasError::Internal(format!("{path} is not a Lua script of the run")))?;
    *lock(slot) = *new;
    Ok(format!(
        "atlas run: reloaded {path}; its Lua variables start again"
    ))
}

//! Models and pictures loaded on a worker (BL-1, content-delivery design 19): the table of the
//! files a run asked for, by path, each waiting, ready or failed ([`Loads`]); the read, the
//! import or decode and the mips of every picture run on one thread of an
//! [`atlas_jobs::Background`] lane, started at the first file to load. The frame only joins
//! finished results ([`Loads::join`], within the time the host gives) and stages their uploads
//! within a byte budget ([`crate::staging`]).
//!
//! A file that changed is loaded again ([`Loads::changed`]): what was read while it changed is
//! never shown, and the version drawn stays until the new one is there.
//!
//! A run that must not depend on timing (a capture, a test, a headless run) loads in place
//! ([`Loads::default`]): the same work, on the calling thread, with no budget. Only what is seen
//! is loaded here: nothing the simulation reads, so when a load ends never changes a tick.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use atlas_core::{AtlasError, Diagnostic, Result};
use atlas_jobs::{Background, Priority, Ticket};
use atlas_math::Mat4;
use atlas_reflect::Value;
use atlas_render::Surface;

use crate::items::{ModelSource, ViewItem};
use crate::loader::{model_load, LoadCodes, ModelLoader};
use crate::mesh_value::{dress, named};
use crate::meshes::MeshLibrary;
use crate::model;
use crate::work::{accept, Hook, Product, Step, Work};

/// What a file is loaded as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A model, with the pictures it names.
    Model,
    /// A picture.
    Picture,
    /// A `material` document, with its type, its shaders and its pictures.
    Material,
}

/// The fields of a `Mesh` value that name a file, and what it is loaded as.
const MESH_FILES: [(&str, Kind); 3] = [
    ("path", Kind::Model),
    ("material", Kind::Material),
    ("texture", Kind::Picture),
]; // fixed: the fields of the component

/// A load on the worker.
struct Load {
    ticket: Ticket<Result<Product>>,
    /// The files that changed since it was asked for.
    changed: BTreeSet<String>,
}

/// The state of one file.
enum State {
    /// On the worker.
    Waiting(Load),
    /// In the library, under this name.
    Ready(String),
    /// The load failed; `warned` once the error was given to a host.
    Failed {
        error: Box<Diagnostic>,
        warned: bool,
    },
}

/// One file asked for.
struct File {
    kind: Kind,
    state: State,
    /// The load of its next version and the file that changed, while the last one stays.
    again: Option<(Load, String)>,
}

impl File {
    fn load(&mut self) -> Option<&mut Load> {
        match (&mut self.again, &mut self.state) {
            (Some((load, _)), _) | (None, State::Waiting(load)) => Some(load),
            _ => None,
        }
    }
}

/// A load that ended ([`Loads::join`]).
#[derive(Debug)]
pub struct Arrived {
    /// The file.
    pub path: String,
    /// The file whose change made it load again; none for its first load.
    pub cause: Option<String>,
    /// Why the new version cannot be used: the last one stays. The error of a first load is told
    /// by [`Loads::status`].
    pub error: Option<AtlasError>,
}

/// What a host learns of a file it asked for.
#[derive(Debug)]
pub enum Status {
    /// Not loaded yet.
    Waiting,
    /// In the library, under this name.
    Ready(String),
    /// The load failed: the error the first time it is asked for, then `None` (a failure is
    /// reported once per file).
    Failed(Option<AtlasError>),
}

/// The files a host loads, by path; see the module documentation.
pub struct Loads {
    /// The worker, made at the first file loaded in the background.
    lane: Option<Background>,
    /// The threads it has.
    threads: usize,
    /// Loads go to the worker (else they run in place).
    background: bool,
    files: BTreeMap<String, File>,
    /// The paths on the worker, in request order.
    order: VecDeque<String>,
    /// The loads that ended in place, for the next join.
    ended: Vec<Arrived>,
    /// Set when the loads are dropped: what the worker has not started is not done.
    cancel: Arc<AtomicBool>,
    hook: Option<Hook>,
    /// The files that stay while nothing draws them.
    kept: BTreeSet<String>,
    /// The library names nothing draws, the one left first in front.
    unused: VecDeque<String>,
    unused_bytes: usize,
    /// The surfaces made ready before a material needs them ([`Loads::warm`]), kept while the
    /// run lasts.
    warmed: Vec<Ticket<Option<Arc<Surface>>>>,
}

impl Default for Loads {
    fn default() -> Self {
        Self {
            lane: None,
            threads: 1,
            background: false,
            files: BTreeMap::new(),
            order: VecDeque::new(),
            ended: Vec::new(),
            cancel: Arc::new(AtomicBool::new(false)),
            hook: None,
            kept: BTreeSet::new(),
            unused: VecDeque::new(),
            unused_bytes: crate::staging::UNUSED_BYTES,
            warmed: Vec::new(),
        }
    }
}

impl Clone for Loads {
    /// The files ready or failed; the loads still on the worker are asked for again.
    fn clone(&self) -> Self {
        let files = self.files.iter().filter_map(|(path, file)| {
            let state = match &file.state {
                State::Waiting(_) => return None,
                State::Ready(name) => State::Ready(name.clone()),
                State::Failed { error, warned } => State::Failed {
                    error: error.clone(),
                    warned: *warned,
                },
            };
            let kind = file.kind;
            let again = None;
            Some((path.clone(), File { kind, state, again }))
        });
        let mut copy = Self::default();
        copy.threads = self.threads;
        copy.background = self.background;
        copy.files = files.collect();
        copy.hook.clone_from(&self.hook);
        copy.kept.clone_from(&self.kept);
        copy.unused_bytes = self.unused_bytes;
        copy
    }
}

impl std::fmt::Debug for Loads {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Loads")
            .field("background", &self.background)
            .field("files", &self.files.len())
            .field("waiting", &self.order.len())
            .finish_non_exhaustive()
    }
}

impl Drop for Loads {
    /// Ends what is left without waiting for the file the worker reads (L-runtime-72): a run
    /// that closes during a load ends at once.
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        if let Some(lane) = self.lane.take() {
            lane.let_go();
        }
    }
}

impl Loads {
    /// Loads go to a worker from now on (`true`), or run in place (`false`, the default).
    pub fn set_background(&mut self, on: bool) {
        self.background = on;
    }

    /// Whether loads go to a worker.
    #[must_use]
    pub fn background(&self) -> bool {
        self.background
    }

    /// The worker threads started (0 until a file is loaded in the background).
    #[must_use]
    pub fn threads(&self) -> usize {
        usize::from(self.lane.is_some())
    }

    /// The worker threads to start (1 by default).
    pub fn set_threads(&mut self, threads: usize) {
        self.threads = threads.max(1);
    }

    /// Tells `hook` each [`Step`] of the loads from now on.
    pub fn set_hook(&mut self, hook: Option<Hook>) {
        self.hook = hook;
    }

    /// How many files are still on the worker.
    #[must_use]
    pub fn waiting(&self) -> usize {
        self.order.len()
    }

    /// Whether a load is on the worker or ended since the last join.
    #[must_use]
    pub fn busy(&self) -> bool {
        !self.order.is_empty() || !self.ended.is_empty()
    }

    /// What `path` is loaded as, once it was asked for.
    #[must_use]
    pub fn kind(&self, path: &str) -> Option<Kind> {
        self.files.get(path).map(|f| f.kind)
    }

    /// Whether a newer version of `path` loads while its last one stays ([`Loads::changed`]).
    #[must_use]
    pub fn reloading(&self, path: &str) -> bool {
        self.files.get(path).is_some_and(|f| f.again.is_some())
    }

    /// Whether the first load of `path` is on the worker, or a failed one is tried again there.
    #[must_use]
    pub fn is_waiting(&self, path: &str) -> bool {
        let tried_again = |f: &File| matches!(f.state, State::Failed { .. }) && f.again.is_some();
        (self.files.get(path))
            .is_some_and(|f| matches!(f.state, State::Waiting(_)) || tried_again(f))
    }

    /// The library name of `path`, once it is loaded.
    #[must_use]
    pub fn name(&self, path: &str) -> Option<&str> {
        match &self.files.get(path)?.state {
            State::Ready(name) => Some(name),
            _ => None,
        }
    }

    /// Whether no file was asked for.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// Lets go of the loads on the worker, for another scene of the project: what it has not
    /// started is not done, and a file asked for again loads again. What is ready stays.
    pub fn cancel(&mut self, loader: &mut ModelLoader) {
        self.cancel.store(true, Ordering::Relaxed);
        self.cancel = Arc::default();
        for path in std::mem::take(&mut self.order) {
            self.files.remove(&path);
            loader.forget(&path);
        }
        self.ended.clear();
    }

    /// The error of `path`, if it failed, is given again.
    pub(crate) fn tell_again(&mut self, path: &str) {
        if let Some(State::Failed { warned, .. }) = self.files.get_mut(path).map(|f| &mut f.state) {
            *warned = false;
        }
    }

    /// Forgets every file, for another project. What the worker has not started is not done, and
    /// nothing waits for what it has: its result is dropped there.
    pub fn clear(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.cancel = Arc::default();
        self.files.clear();
        self.order.clear();
        self.ended.clear();
        self.kept.clear();
        self.unused.clear();
        self.warmed.clear();
    }

    /// Asks for the file `path` as `kind` if it was not: a file `loader` has in `library` is
    /// ready at once; another starts loading, on the worker or in place. Returns whether it is
    /// settled (ready or failed; see [`Loads::status`]).
    pub fn request(
        &mut self,
        loader: &mut ModelLoader,
        library: &mut MeshLibrary,
        path: &str,
        kind: Kind,
    ) -> bool {
        let gone = self.name(path).is_some_and(|name| !library.holds(name));
        if gone {
            self.files.remove(path);
        }
        if !self.files.contains_key(path) {
            let state = self.start(loader, library, path, kind);
            let again = None;
            let file = File { kind, state, again };
            self.files.insert(path.to_owned(), file);
        }
        !self.is_waiting(path)
    }

    /// The state of `path` (waiting when it was not asked for). A failure gives its error once.
    pub fn status(&mut self, path: &str) -> Status {
        match self.files.get_mut(path).map(|f| &mut f.state) {
            None | Some(State::Waiting(_)) => Status::Waiting,
            Some(State::Ready(name)) => Status::Ready(name.clone()),
            Some(State::Failed { error, warned }) => {
                let first = !std::mem::replace(warned, true);
                Status::Failed(first.then(|| AtlasError::coded((**error).clone())))
            }
        }
    }

    /// Records that the host made the material at `path` itself ([`ModelLoader::take_material`]),
    /// as `name` in the library.
    pub fn put_material(&mut self, path: &str, name: &str) {
        self.order.retain(|p| p != path);
        let file = File {
            kind: Kind::Material,
            state: State::Ready(name.to_owned()),
            again: None,
        };
        self.files.insert(path.to_owned(), file);
    }

    /// The files that failed which a change of `changed` loads again ([`Loads::changed`]): that
    /// file, and the models that failed in its folder.
    #[must_use]
    pub fn failed_by(&self, changed: &str) -> Vec<String> {
        let folder = |path: &str| path.rsplit_once('/').map(|(folder, _)| folder.to_owned());
        let failed = self.files.iter().filter(|(path, file)| {
            matches!(file.state, State::Failed { .. })
                && (path.as_str() == changed
                    || (file.kind == Kind::Model && folder(path) == folder(changed)))
        });
        failed.map(|(path, _)| path.clone()).collect()
    }

    /// Takes in that the file at `changed` changed on disk (or appeared, or went). A load that may
    /// have read it starts again when it ends. A model or a picture made from it loads again: its
    /// last version stays until the next join gives the new one, and one `used` says no to is
    /// forgotten instead. A model that failed loads again when anything in its folder changes. The
    /// materials are the host's to make again ([`ModelLoader::material_job`]).
    pub fn changed(
        &mut self,
        loader: &mut ModelLoader,
        library: &mut MeshLibrary,
        changed: &str,
        used: &dyn Fn(&str) -> bool,
    ) {
        let made = loader.dependents(changed);
        let folder = |path: &str| path.rsplit_once('/').map(|(folder, _)| folder.to_owned());
        let mut again = Vec::new();
        for (path, file) in &mut self.files {
            if let Some(load) = file.load() {
                load.changed.insert(changed.to_owned());
                continue;
            }
            let failed = matches!(file.state, State::Failed { .. });
            let beside = failed && file.kind == Kind::Model && folder(path) == folder(changed);
            let is = path == changed || beside || made.contains(path);
            if is && file.kind != Kind::Material {
                again.push((path.clone(), file.kind));
            }
        }
        for (path, kind) in again {
            if !used(&path) {
                self.files.remove(&path);
                loader.forget(&path);
                continue;
            }
            let cause = changed.to_owned();
            let Some(work) = self.work(loader, &path, kind) else {
                continue;
            };
            if self.background {
                match self.submit(work) {
                    Ok(load) => {
                        if let Some(file) = self.files.get_mut(&path) {
                            file.again = Some((load, cause));
                        }
                    }
                    Err(error) => self.end(&path, Some(cause), Err(error)),
                }
            } else {
                let done = work.run().and_then(|p| accept(loader, library, &path, p));
                self.end(&path, Some(cause), done);
            }
        }
    }

    /// Keeps the file at `path` loaded while nothing draws it.
    pub fn keep(&mut self, path: &str) {
        self.kept.insert(path.to_owned());
    }

    /// How many bytes of files nothing draws stay ([`crate::UNUSED_BYTES`] by default); returns
    /// what it was.
    pub fn set_unused_bytes(&mut self, bytes: usize) -> usize {
        std::mem::replace(&mut self.unused_bytes, bytes)
    }

    /// Forgets the files nothing draws (`drawn` is asked with the library name) beyond the bytes
    /// that stay ([`MeshLibrary::bytes_of`]), the one left first before; one asked for later is read
    /// again. Returns whether anything went.
    pub fn forget_unused(
        &mut self,
        loader: &mut ModelLoader,
        library: &mut MeshLibrary,
        drawn: &dyn Fn(&str) -> bool,
    ) -> bool {
        let mut used = BTreeSet::new();
        let mut idle = BTreeSet::new();
        for (path, file) in &self.files {
            if let State::Ready(name) = &file.state {
                let stays = file.again.is_some() || self.kept.contains(path) || drawn(name);
                let names = if stays { &mut used } else { &mut idle };
                names.insert(name.clone());
            }
        }
        idle.retain(|name| !used.contains(name));
        self.unused.retain(|name| idle.contains(name));
        for name in idle {
            if !self.unused.contains(&name) {
                self.unused.push_back(name);
            }
        }
        let mut held: usize = self.unused.iter().map(|n| library.bytes_of(n)).sum();
        let mut went = false;
        while held > self.unused_bytes {
            let Some(name) = self.unused.pop_front() else {
                break;
            };
            held = held.saturating_sub(library.bytes_of(&name));
            self.files
                .retain(|_, f| !matches!(&f.state, State::Ready(n) if *n == name));
            loader.forget_version(&name);
            library.remove(&name);
            went = true;
        }
        went
    }

    /// What loads `path`; none without a place to read from.
    fn work(&self, loader: &ModelLoader, path: &str, kind: Kind) -> Option<Work> {
        Some(Work {
            from: loader.origin().ok()?,
            path: path.to_owned(),
            kind,
            codes: loader.codes,
            surfaces: loader.surfaces.clone(),
            reads: loader.reads_of(path),
            hook: self.hook.clone(),
        })
    }

    /// Reads the material type at `path` and composes its shader for the choices `options`
    /// ([`atlas_shader::MaterialType::describe_options`]) on the worker, after every file asked
    /// for; the hook is told of the surface ([`Step::Surface`]) as it is of a material's. What
    /// names nothing of the project any more is passed over.
    ///
    /// # Errors
    /// `ATL-ASSET-0003` for a path that is not inside the project; `Internal` when the worker
    /// cannot be started.
    pub fn warm(&mut self, loader: &ModelLoader, path: &str, options: &str) -> Result<()> {
        let job = loader.type_job(path)?;
        let lane = match self.lane.take() {
            Some(lane) => lane,
            None => Background::new(self.threads)?,
        };
        let (cancel, hook) = (Arc::clone(&self.cancel), self.hook.clone());
        let options = options.to_owned();
        let task = move || {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            let (surface, word) = job.run().variant(&options)?;
            if let Some(hook) = hook {
                hook(Step::Surface(&surface, word));
            }
            Some(surface)
        };
        self.warmed
            .push(lane.submit_with_priority(Priority::Low, task));
        self.lane = Some(lane);
        Ok(())
    }

    /// Sends `work` to the worker.
    fn submit(&mut self, work: Work) -> Result<Load> {
        let lane = match self.lane.take() {
            Some(lane) => lane,
            None => Background::new(self.threads)?,
        };
        let cancel = Arc::clone(&self.cancel);
        let hook = self.hook.clone();
        self.order.push_back(work.path.clone());
        let task = move || {
            if cancel.load(Ordering::Relaxed) {
                return Err(AtlasError::Internal("the run ended".to_owned()));
            }
            work.run()
        };
        let done = move || {
            if let Some(hook) = hook {
                hook(Step::Done);
            }
        };
        let ticket = lane.submit_then(Priority::Normal, task, done);
        self.lane = Some(lane);
        Ok(Load {
            ticket,
            changed: BTreeSet::new(),
        })
    }

    /// The first state of a file asked for.
    fn start(
        &mut self,
        loader: &mut ModelLoader,
        library: &mut MeshLibrary,
        path: &str,
        kind: Kind,
    ) -> State {
        if let Some(name) = loader.known(library, path) {
            return State::Ready(name);
        }
        // A view texture is a black texel the renderer draws into: nothing to read.
        let view = kind == Kind::Picture && atlas_scene::view_name(path).is_some();
        let work = self.work(loader, path, kind).filter(|_| !view);
        let Some(work) = work else {
            return Self::settled(match kind {
                Kind::Model => loader.load(library, path),
                Kind::Picture => loader.texture(library, path),
                Kind::Material => loader.material(library, path),
            });
        };
        if !self.background {
            return Self::settled(work.run().and_then(|p| accept(loader, library, path, p)));
        }
        self.submit(work)
            .map_or_else(|error| Self::settled(Err(error)), State::Waiting)
    }

    /// A load that ended.
    fn settled(done: Result<String>) -> State {
        match done {
            Ok(name) => State::Ready(name),
            Err(error) => State::Failed {
                error: Box::new(error.to_diagnostic()),
                warned: false,
            },
        }
    }

    /// Records the end of a load of `path`: the first, or again because of the file `cause`.
    fn end(&mut self, path: &str, cause: Option<String>, done: Result<String>) {
        let Some(file) = self.files.get_mut(path) else {
            return;
        };
        let error = match (&cause, done) {
            (Some(_), Err(error)) => Some(error),
            (_, done) => {
                file.state = Self::settled(done);
                None
            }
        };
        self.ended.push(Arrived {
            path: path.to_owned(),
            cause,
            error,
        });
    }

    /// Takes the result of the load of `path`, waiting for it; one made from a file that changed
    /// since is dropped, and the load starts again.
    fn take(&mut self, loader: &mut ModelLoader, library: &mut MeshLibrary, path: &str) {
        let Some(file) = self.files.get_mut(path) else {
            return;
        };
        let kind = file.kind;
        let (load, cause) = match file.again.take() {
            Some((load, cause)) => (load, Some(cause)),
            None => match std::mem::replace(&mut file.state, State::Ready(String::new())) {
                State::Waiting(load) => (load, None),
                other => {
                    file.state = other;
                    return;
                }
            },
        };
        let done = load.ticket.wait().and_then(|r| r);
        let stale = !load.changed.is_empty()
            && done.as_ref().map_or(true, |p| p.is_of(path, &load.changed));
        let work = self.work(loader, path, kind).filter(|_| stale);
        let done = match work.map(|work| self.submit(work)) {
            Some(Ok(load)) => {
                if let Some(file) = self.files.get_mut(path) {
                    match cause {
                        Some(cause) => file.again = Some((load, cause)),
                        None => file.state = State::Waiting(load),
                    }
                }
                return;
            }
            Some(Err(error)) => Err(error),
            None => done.and_then(|p| accept(loader, library, path, p)),
        };
        self.end(path, cause, done);
    }

    /// Joins the loads the worker finished, in request order, into `library`: at least one, then
    /// while `more` says there is time. Returns what arrived since the last join.
    pub fn join(
        &mut self,
        loader: &mut ModelLoader,
        library: &mut MeshLibrary,
        more: &mut dyn FnMut() -> bool,
    ) -> Vec<Arrived> {
        let done = |files: &mut BTreeMap<String, File>, path: &String| {
            let load = files.get_mut(path).and_then(File::load);
            load.is_none_or(|load| load.ticket.is_done())
        };
        let mut joined = 0;
        // One look at each: a load that starts again goes to the end.
        let mut left = self.order.len();
        let mut index = 0;
        while left > 0 && (joined == 0 || more()) {
            left -= 1;
            if !done(&mut self.files, &self.order[index]) {
                index += 1;
                continue;
            }
            if let Some(path) = self.order.remove(index) {
                self.take(loader, library, &path);
                joined += 1;
            }
        }
        std::mem::take(&mut self.ended)
    }

    /// Waits for every load on the worker and joins it: what a capture does before it draws.
    pub fn finish(&mut self, loader: &mut ModelLoader, library: &mut MeshLibrary) {
        while let Some(path) = self.order.pop_front() {
            self.take(loader, library, &path);
        }
    }
}

/// The files a `Mesh` value names: its model, its material, then its picture (empty fields name
/// none).
#[must_use]
pub fn mesh_files(mesh: &Value) -> Vec<(&str, Kind)> {
    MESH_FILES
        .into_iter()
        .filter_map(|(field, kind)| Some((named(mesh, field)?, kind)))
        .collect()
}

/// The models of [`Loads`] that are ready, as the source of [`crate::entity_items`]: nothing
/// is read here. A file still waiting draws nothing; a failed one is the loader's error the
/// first time and a marker after.
pub struct ReadyModels<'a> {
    loads: &'a mut Loads,
    library: &'a MeshLibrary,
    codes: LoadCodes,
}

impl<'a> ReadyModels<'a> {
    /// The ready files of `loads` in `library`, reported with `codes`.
    pub fn new(loads: &'a mut Loads, library: &'a MeshLibrary, codes: LoadCodes) -> Self {
        Self {
            loads,
            library,
            codes,
        }
    }

    fn name(&mut self, entity: &str, path: &str) -> Result<Option<String>> {
        match self.loads.status(path) {
            Status::Ready(name) => Ok(Some(name)),
            Status::Waiting | Status::Failed(None) => Ok(None),
            Status::Failed(Some(error)) => Err(model_load(&self.codes, entity, path, &error)),
        }
    }
}

impl ModelSource for ReadyModels<'_> {
    fn items(&mut self, entity: &str, mesh: &Value, world: Mat4) -> Result<Vec<ViewItem>> {
        let path = named(mesh, "path").unwrap_or_default();
        let Some(name) = self.name(entity, path)? else {
            return Ok(Vec::new());
        };
        let mut items = model::items(self.library, entity, &name, world);
        let mut own = |field: &str| match named(mesh, field) {
            Some(file) => self.name(entity, file),
            None => Ok(None),
        };
        let (material, texture) = (own("material")?, own("texture")?);
        dress(&mut items, mesh, material.as_deref(), texture.as_deref());
        Ok(items)
    }
}

//! The project's shaders in the Studio (SH-7). A material, its type or a shader that changed on
//! disk is made again on a thread of its own, its pipelines too, and the frame only takes the
//! result: the interface never waits for a compiler. A file saved again meanwhile makes the
//! result old: it is dropped and made again, so the last save wins. One that cannot be made
//! keeps the version drawn, with `ATL-ASSET-0010` at the line its author wrote.
//!
//! The preview goes first, with the one pipeline it draws with; the others of the set are made
//! after it on the same kind of thread, and the scene takes the material when all are there.
//!
//! The asset the inspector shows ([`inspect`]) has a picture drawn on that thread (a sphere and a
//! plane), and its state. A shader is drawn with the first type that uses it, and every type
//! that does is checked.
//!
//! Without a wake (a script, a test) the same work is done on the frame that asks for it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use atlas_assets::kept_old;
use atlas_core::{AtlasError, Result};
use atlas_rhi::Gpu;
use atlas_scene_render::MaterialJob;
use atlas_ui_host::{Input, Model, Watched};

use crate::panel::{Diagnostic, Shared};
use crate::start::thumbnail::Picture;
use crate::task::{Cancel, Task};
use crate::wake::Wake;

mod work;
use work::{build, Bench, Built, Order, Rest, Shot, ShotOrder};

/// The state of the inspected asset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// It is being made.
    Building,
    /// The last version on disk is the one shown.
    Built,
    /// The last version on disk cannot be made; the picture is of the last one that could.
    Failed,
}

/// What the inspected asset is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A `material` document.
    Material,
    /// A shader module of the project.
    Shader,
}

/// What is known of an asset once it was made.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    /// The shader file of a material; none for one of the engine's own type.
    pub shader: Option<String>,
    /// The texture slots of a material.
    pub textures: usize,
    /// The variants of a shader: the types drawn with it.
    pub variants: usize,
}

/// The asset the inspector shows.
#[derive(Debug)]
pub struct Asset {
    path: String,
    kind: Kind,
    state: State,
    picture: Option<(u32, Arc<Picture>)>,
    error: Option<AtlasError>,
    facts: Option<Facts>,
    /// The files the last try read.
    reads: BTreeSet<String>,
    /// It is to be made (again).
    again: bool,
    /// It changed and no entity of the scene uses it: its error is told from here.
    tells: bool,
    /// The entity picks when it was inspected: a later one takes the inspector back.
    picks: u64,
}

impl Asset {
    /// Its project path.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// What it is.
    #[must_use]
    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// Its state.
    #[must_use]
    pub fn state(&self) -> State {
        self.state
    }

    /// The picture of the last version that could be made, once there is one.
    #[must_use]
    pub fn picture(&self) -> Option<Arc<Picture>> {
        self.picture.as_ref().map(|(_, p)| Arc::clone(p))
    }

    /// The picture with its number, which no other picture of the session has.
    pub(crate) fn numbered_picture(&self) -> Option<&(u32, Arc<Picture>)> {
        self.picture.as_ref()
    }

    /// Why the last version cannot be made.
    #[must_use]
    pub fn error(&self) -> Option<&AtlasError> {
        self.error.as_ref()
    }

    /// What is known of the last version that could be made.
    #[must_use]
    pub fn facts(&self) -> Option<&Facts> {
        self.facts.as_ref()
    }
}

/// What an asset had before the preview of its last version.
struct Before {
    tells: bool,
    picture: Option<(u32, Arc<Picture>)>,
}

/// Work made on a thread, or already done on the frame that asked for it.
enum Work<T> {
    Done(Option<T>),
    Thread(Task<T>),
}

impl<T: Send + 'static> Work<T> {
    fn start(
        wake: Option<&Wake>,
        work: impl FnOnce(&Cancel) -> T + Send + 'static,
    ) -> Result<Self> {
        let cancel = Cancel::default();
        let Some(wake) = wake else {
            return Ok(Self::Done(Some(work(&cancel))));
        };
        let asked = cancel.clone();
        let work = move || work(&asked);
        Task::start("studio shaders", cancel, wake.clone(), work).map(Self::Thread)
    }

    fn take(&mut self) -> Option<Result<T>> {
        match self {
            Self::Done(value) => value.take().map(Ok),
            Self::Thread(task) => task.take(),
        }
    }

    /// Asks the work to end; what comes back says whether it did, and nothing waits for it.
    fn leave(mut self) -> Leaving {
        if let Self::Thread(task) = &self {
            task.cancel();
        }
        Box::new(move || self.take().is_some())
    }
}

/// Work nobody wants any more: whether its thread ended.
type Leaving = Box<dyn FnMut() -> bool + Send>;

/// One step of a build, for the tests.
#[cfg(test)]
#[derive(Clone, Debug)]
pub(crate) struct Step {
    pub(crate) what: &'static str,
    pub(crate) path: String,
    pub(crate) by: std::thread::ThreadId,
}

/// The builds of the open project's shaders.
#[derive(Default)]
pub struct Shaders {
    /// The window's device; without one nothing is drawn and what is made is only checked.
    gpu: Watched<Option<Gpu>>,
    /// The opening of the project the work is of.
    of: Option<u64>,
    /// The materials to make again, each with the file that changed.
    waiting: BTreeMap<String, String>,
    /// The changed files that no material of the scene reads.
    checks: BTreeSet<String>,
    build: Option<Work<Vec<Built>>>,
    /// What the running build makes.
    building: BTreeMap<String, String>,
    /// The files that changed since it started.
    during: BTreeSet<String>,
    asset: Watched<Option<Asset>>,
    shot: Option<Work<Shot>>,
    /// The files that changed since the running preview started.
    during_shot: BTreeSet<String>,
    /// The pipelines the last preview did not need, for the next build; with it, whether its
    /// error is told from here ([`Asset::tells`]) and the picture before it.
    rest: Option<(Rest, Before)>,
    /// The same of the build that runs.
    before: Option<Before>,
    /// What draws the previews, while no thread has it.
    bench: Option<Box<Bench>>,
    /// The number of the last picture.
    pictures: u32,
    leaving: Vec<Leaving>,
    #[cfg(test)]
    steps: Vec<Step>,
    #[cfg(test)]
    gate: Option<Gate>,
    #[cfg(test)]
    refuses: bool,
}

/// What holds the builds of a test: each says it came to the lock, then waits for it.
#[cfg(test)]
#[derive(Clone)]
struct Gate {
    lock: Arc<std::sync::Mutex<()>>,
    came: Arc<std::sync::atomic::AtomicBool>,
    builds_only: bool,
}

#[cfg(test)]
impl Gate {
    fn pass(gate: Option<&Self>) {
        if let Some(gate) = gate {
            gate.came.store(true, std::sync::atomic::Ordering::SeqCst);
            drop(gate.lock.lock());
        }
    }
}

impl Model for Shaders {
    fn inputs(&self, each: &mut dyn FnMut(&dyn Input)) {
        each(&self.gpu);
        each(&self.asset);
    }
}

impl std::fmt::Debug for Shaders {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shaders")
            .field("waiting", &self.waiting)
            .field("asset", &self.asset)
            .finish_non_exhaustive()
    }
}

impl Shaders {
    /// The asset the inspector shows, if it shows one.
    #[must_use]
    pub fn asset(&self) -> Option<&Asset> {
        self.asset.as_ref()
    }

    /// Whether there is a device to draw previews with.
    #[must_use]
    pub fn draws(&self) -> bool {
        self.gpu.is_some()
    }

    /// Whether something is being made or waits to be.
    #[must_use]
    pub fn busy(&self) -> bool {
        self.build.is_some() || self.shot.is_some() || self.behind()
    }

    /// Whether something waits to be made.
    fn behind(&self) -> bool {
        let asset = self.asset.as_ref().is_some_and(|a| a.again);
        asset || self.rest.is_some() || !self.waiting.is_empty() || !self.checks.is_empty()
    }

    /// Draws with `gpu` from now on; without one nothing here holds an object of the device
    /// before, which can then close.
    pub(crate) fn set_gpu(&mut self, gpu: Option<&Gpu>) {
        *self.gpu = gpu.map(Gpu::for_worker);
        self.leave();
        // What was on its way is made again for the new device.
        self.waiting.append(&mut self.building);
        if let Some(asset) = &mut *self.asset {
            asset.again = true;
            asset.state = State::Building;
        }
    }

    /// The window's device.
    pub(crate) fn gpu(&self) -> Option<&Gpu> {
        self.gpu.as_ref()
    }

    /// Lets go of the running work without waiting for it.
    fn leave(&mut self) {
        self.bench = None;
        self.rest = None;
        self.before = None;
        self.during.clear();
        self.during_shot.clear();
        self.leaving.extend(self.build.take().map(Work::leave));
        self.leaving.extend(self.shot.take().map(Work::leave));
    }

    /// Keeps the bench that came back, unless it is of another device.
    fn keep_bench(&mut self, bench: Option<Box<Bench>>) {
        let gpu = self.gpu.as_ref().map(Gpu::device_id);
        self.bench = bench.filter(|b| Some(b.device_id()) == gpu);
    }

    #[cfg(test)]
    fn step(&mut self, what: &'static str, path: &str, by: std::thread::ThreadId) {
        let path = path.to_owned();
        self.steps.push(Step { what, path, by });
    }

    /// What was made, where and in which order.
    #[cfg(test)]
    pub(crate) fn steps(&self) -> &[Step] {
        &self.steps
    }

    /// Each build and preview from now on waits for `gate` before it gives its result.
    #[cfg(test)]
    pub(crate) fn hold(&mut self, gate: Arc<std::sync::Mutex<()>>) {
        self.gate = Some(Gate {
            lock: gate,
            came: Arc::default(),
            builds_only: false,
        });
    }

    /// As [`Shaders::hold`], and the previews go on.
    #[cfg(test)]
    pub(crate) fn hold_builds(&mut self, gate: Arc<std::sync::Mutex<()>>) {
        self.hold(gate);
        if let Some(gate) = &mut self.gate {
            gate.builds_only = true;
        }
    }

    /// The device refuses the first pipeline of the next build.
    #[cfg(test)]
    pub(crate) fn refuse_next(&mut self) {
        self.refuses = true;
    }

    /// Whether a build did its work and waits at the gate.
    #[cfg(test)]
    pub(crate) fn held(&self) -> bool {
        let came = |g: &Gate| g.came.load(std::sync::atomic::Ordering::SeqCst);
        self.gate.as_ref().is_some_and(came)
    }

    /// Whether `file` changed since what runs was started.
    #[cfg(test)]
    pub(crate) fn saw(&self, file: &str) -> bool {
        self.during.contains(file) || self.during_shot.contains(file)
    }

    /// Whether a thread makes something now.
    #[cfg(test)]
    pub(crate) fn running(&self) -> bool {
        self.build.is_some() || self.shot.is_some()
    }

    /// Whether a file of what is being made changed since.
    #[cfg(test)]
    pub(crate) fn saved_again(&self) -> bool {
        self.running() && !(self.during.is_empty() && self.during_shot.is_empty())
    }

    /// The threads of closed projects that have not ended.
    #[cfg(test)]
    pub(crate) fn leaving(&self) -> usize {
        self.leaving.len()
    }

    /// What the previews hold on the GPU.
    #[cfg(test)]
    pub(crate) fn bench_counts(&self) -> Option<[usize; 5]> {
        self.bench.as_ref().map(|b| b.counts())
    }
}

/// Whether `path` is named as a shader module.
fn is_shader(path: &str) -> bool {
    Path::new(path).extension() == Some("wgsl".as_ref())
}

/// What `path` is of the kinds the inspector shows.
fn kind_of(shared: &Shared, path: &str) -> Option<Kind> {
    let listing = shared.live.as_ref()?.listing();
    if is_shader(path) && listing.paths().iter().any(|p| p == path) {
        return Some(Kind::Shader);
    }
    (listing.document_type(path) == Some("material")).then_some(Kind::Material)
}

/// Shows the file at `path` in the inspector; one it has no view of, or none, gives it back to
/// the selected entities.
pub fn inspect(shared: &mut Shared, path: Option<&str>) {
    let found = path.and_then(|path| Some((path, kind_of(shared, path)?)));
    let picks = shared.selection.picks();
    let slot = &mut *shared.shaders.asset;
    let Some((path, kind)) = found else {
        *slot = None;
        return;
    };
    if let Some(asset) = slot.as_mut().filter(|a| a.path == path) {
        asset.picks = picks;
        return;
    }
    *slot = Some(Asset {
        path: path.to_owned(),
        kind,
        state: State::Building,
        picture: None,
        error: None,
        facts: None,
        reads: BTreeSet::new(),
        again: true,
        tells: false,
        picks,
    });
}

/// The file `from` has the name `to` now: the inspector follows it.
pub(crate) fn renamed(shared: &mut Shared, from: &str, to: &str) {
    if let Some(asset) = shared.shaders.asset.as_mut().filter(|a| a.path == from) {
        to.clone_into(&mut asset.path);
        asset.again = true;
        asset.state = State::Building;
    }
}

/// Takes in a file of the project at `root` that changed on disk: what is made from it is made
/// again.
pub(crate) fn changed(shared: &mut Shared, root: &Path, path: &str) {
    let scene = shared.project.as_ref().and_then(|p| p.scene());
    let mut used = scene.map_or_else(Vec::new, |s| shared.view.made_from(s, path));
    used.retain(|file| atlas_scene_render::is_document(file));
    // A material still loading for the scene is read again there.
    let loading = used.iter().any(|file| shared.view.waits_for(file));
    used.retain(|file| !shared.view.waits_for(file));
    let kind = shared
        .live
        .as_ref()
        .and_then(|l| l.listing().document_type(path));
    let of_type = kind == Some("material_type");
    let shader = is_shader(path) || of_type || kind == Some("material");
    let s = &mut shared.shaders;
    // What runs now may read it without anything known to: an import added a moment ago.
    if s.build.is_some() {
        s.during.insert(path.to_owned());
    }
    if s.shot.is_some() {
        s.during_shot.insert(path.to_owned());
    }
    let mut shown = false;
    if let Some(asset) = &mut *s.asset {
        let gone = asset.path == path && !root.join(path).exists();
        shown = !gone && (asset.path == path || asset.reads.contains(path));
        if gone {
            *s.asset = None;
        } else if shown || of_type {
            asset.again = true;
            asset.tells |= shown && used.is_empty();
            asset.state = State::Building;
        }
    }
    if used.is_empty() && shader && !shown && !loading {
        s.checks.insert(path.to_owned());
    }
    for material in used {
        s.waiting.insert(material, path.to_owned());
    }
}

/// The work of a frame: takes what the threads made and starts what waits.
pub(crate) fn frame(shared: &mut Shared) {
    let of = shared.project.as_ref().map(|_| shared.opens());
    let picks = shared.selection.picks();
    let s = &mut shared.shaders;
    s.leaving.retain_mut(|ended| !ended());
    if s.of != of {
        s.of = of;
        s.leave();
        s.building.clear();
        s.waiting.clear();
        s.checks.clear();
        *s.asset = None;
    }
    if s.asset.as_ref().is_some_and(|a| a.picks != picks) {
        *s.asset = None;
    }
    take_shot(shared);
    start_shot(shared);
    // Without a thread the work is done already.
    if shared.wake.is_none() {
        take_shot(shared);
    }
    take_build(shared);
    start_build(shared);
    if shared.wake.is_none() {
        take_build(shared);
    }
}

/// The jobs of every material type of the project.
fn type_jobs(shared: &Shared) -> Vec<MaterialJob> {
    let Some(live) = shared.live.as_ref() else {
        return Vec::new();
    };
    let listing = live.listing();
    let types = listing
        .paths()
        .iter()
        .filter(|p| listing.document_type(p) == Some("material_type"));
    types
        .filter_map(|p| shared.view.loader.type_job(p).ok())
        .collect()
}

/// Starts a build of what waits, when none runs. A preview on its way goes first: the device makes
/// one pipeline at a time, and the preview needs one.
fn start_build(shared: &mut Shared) {
    let s = &mut shared.shaders;
    if s.build.is_some() || s.shot.is_some() {
        return;
    }
    if s.waiting.is_empty() && s.checks.is_empty() && s.rest.is_none() {
        return;
    }
    let (rest, before) = s.rest.take().unzip();
    s.before = before;
    let (waiting, checks) = (
        std::mem::take(&mut s.waiting),
        std::mem::take(&mut s.checks),
    );
    s.during.clear();
    let loader = &shared.view.loader;
    let materials = waiting.iter().filter_map(|(path, file)| {
        let job = loader.material_job(path).ok()?;
        Some((job, file.clone()))
    });
    let order = Order {
        materials: materials.collect(),
        checks: checks
            .into_iter()
            .map(|file| {
                let one = match kind_of(shared, &file) {
                    Some(Kind::Material) => loader.material_job(&file).ok(),
                    _ => None,
                };
                let jobs = one.map_or_else(|| type_jobs(shared), |job| vec![job]);
                (file, jobs)
            })
            .collect(),
        rest,
        gpu: shared.shaders.gpu.as_ref().map(Gpu::for_worker),
    };
    #[cfg(test)]
    let gate = shared.shaders.gate.clone();
    #[cfg(test)]
    if let Some(gpu) = order.gpu.as_ref().filter(|_| shared.shaders.refuses) {
        gpu.inject_pipeline_failure_of("pbr", 1);
        shared.shaders.refuses = false;
    }
    let work = move |cancel: &Cancel| {
        let built = build(order, cancel);
        #[cfg(test)]
        Gate::pass(gate.as_ref());
        built
    };
    shared.shaders.building = waiting;
    match Work::start(shared.wake.as_ref(), work) {
        Ok(build) => shared.shaders.build = Some(build),
        Err(e) => shared.report(Diagnostic::of(&e, None)),
    }
}

/// Takes what the build made: what is still the file on disk is drawn from this frame on.
fn take_build(shared: &mut Shared) {
    let s = &mut shared.shaders;
    let Some(done) = s.build.as_mut().and_then(Work::take) else {
        return;
    };
    s.build = None;
    s.building.clear();
    let during = std::mem::take(&mut s.during);
    let mut before = s.before.take();
    let built = match done {
        Ok(built) => built,
        Err(e) => {
            shared.report(Diagnostic::of(&e, None));
            return;
        }
    };
    let (mut reads, mut files, mut errors) = (Vec::new(), BTreeMap::new(), Vec::new());
    for one in built {
        let s = &mut shared.shaders;
        match one {
            Built::Material {
                read,
                file,
                refused,
                #[cfg(test)]
                by,
            } => {
                let path = read.path().to_owned();
                #[cfg(test)]
                s.step("made", &path, by);
                if s.waiting.contains_key(&path) || !read.reads().is_disjoint(&during) {
                    #[cfg(test)]
                    s.step("dropped", &path, by);
                    s.waiting.entry(path).or_insert(file);
                    continue;
                }
                if let Some(e) = refused {
                    errors.push(kept_old(&file, None, &e));
                    continue;
                }
                #[cfg(test)]
                s.step("shown", &path, std::thread::current().id());
                files.insert(path, file);
                reads.push(read);
            }
            Built::Check { file, error } => {
                if during.contains(&file) {
                    s.checks.insert(file);
                } else {
                    errors.extend(error);
                }
            }
            Built::Rest { path, error } => {
                let asset = s.asset.as_mut().filter(|a| a.path == path && !a.again);
                let asset = asset.filter(|a| a.reads.is_disjoint(&during));
                if let Some(((asset, error), before)) = asset.zip(error).zip(before.take()) {
                    if before.tells {
                        errors.push(AtlasError::coded(error.to_diagnostic()));
                    }
                    asset.picture = before.picture;
                    asset.error = Some(error);
                    asset.state = State::Failed;
                }
            }
        }
    }
    let scene = shared.project.as_ref().and_then(|p| p.scene());
    for (path, e) in shared.view.take_materials(scene, reads) {
        errors.push(kept_old(files.get(&path).unwrap_or(&path), None, &e));
    }
    // Materials of one shader fail for one reason: it is told once.
    let mut told = BTreeSet::new();
    for error in errors {
        let line = Diagnostic::of(&error, None);
        if told.insert(line.message.clone()) {
            shared.report(line);
        }
    }
}

/// Starts the preview of the inspected asset when it waits for one, also while a build runs: that
/// one is of an older version, or of other files.
fn start_shot(shared: &mut Shared) {
    if shared.shaders.shot.is_some() {
        return;
    }
    if !shared.shaders.asset.as_ref().is_some_and(|a| a.again) {
        return;
    }
    let Some(asset) = shared.shaders.asset.as_mut() else {
        return;
    };
    asset.again = false;
    let (path, kind) = (asset.path.clone(), asset.kind);
    let jobs = match kind {
        Kind::Material => shared.view.loader.material_job(&path).into_iter().collect(),
        Kind::Shader => type_jobs(shared),
    };
    let s = &mut shared.shaders;
    s.during_shot.clear();
    s.rest = None;
    let order = ShotOrder {
        path,
        kind,
        jobs,
        gpu: s.gpu.as_ref().map(Gpu::for_worker),
        bench: s.bench.take(),
    };
    #[cfg(test)]
    let gate = s.gate.clone().filter(|g| !g.builds_only);
    let work = move |cancel: &Cancel| {
        let shot = order.take(cancel);
        #[cfg(test)]
        Gate::pass(gate.as_ref());
        shot
    };
    match Work::start(shared.wake.as_ref(), work) {
        Ok(shot) => shared.shaders.shot = Some(shot),
        Err(e) => shared.report(Diagnostic::of(&e, None)),
    }
}

/// Takes the preview the thread drew, unless it is of another asset or of an older version.
fn take_shot(shared: &mut Shared) {
    let s = &mut shared.shaders;
    let Some(done) = s.shot.as_mut().and_then(Work::take) else {
        return;
    };
    s.shot = None;
    let during = std::mem::take(&mut s.during_shot);
    let shot = match done {
        Ok(shot) => shot,
        Err(e) => {
            shared.report(Diagnostic::of(&e, None));
            return;
        }
    };
    s.keep_bench(shot.bench);
    #[cfg(test)]
    s.step("drawn", &shot.path, shot.by);
    let mut asset = s.asset.as_mut().filter(|a| a.path == shot.path);
    if let Some(asset) = &mut asset {
        asset.again |= !shot.reads.is_disjoint(&during);
    }
    let Some(asset) = asset.filter(|a| !a.again) else {
        #[cfg(test)]
        s.step("dropped", &shot.path, shot.by);
        return;
    };
    asset.reads = shot.reads;
    let tells = std::mem::take(&mut asset.tells);
    match shot.made {
        Ok((picture, facts)) => {
            let picture_before = asset.picture.clone();
            let before = Before {
                tells,
                picture: picture_before,
            };
            s.rest = shot.rest.map(|rest| (rest, before));
            if let Some(picture) = picture {
                s.pictures = s.pictures.wrapping_add(1);
                asset.picture = Some((s.pictures, Arc::new(picture)));
            }
            asset.facts = Some(facts);
            asset.error = None;
            asset.state = State::Built;
        }
        Err(error) => {
            let line = tells.then(|| Diagnostic::of(&error, None));
            asset.error = Some(error);
            asset.state = State::Failed;
            if let Some(line) = line {
                shared.report(line);
            }
        }
    }
}

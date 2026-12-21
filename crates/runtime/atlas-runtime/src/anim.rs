//! Skeletal animation in a project run (feature `anim`, AN-4 of the animation design): the scene
//! component [`Animator`], registered by every run, and, when the scene has one at load, the
//! [`Animations`] resource and the system [`ANIM_SYSTEM`], which runs every tick after the
//! project's systems and scripts and before physics and transform propagation:
//!
//! 1. a playing animator's `time` moves by `speed` times the tick's fixed step (never the wall
//!    clock), wrapping at the clip's end when `looping`, stopping at either end otherwise;
//! 2. its clip is sampled at `time` into the entity's pose (`atlas-anim`, a cursor per entity);
//! 3. the pose's hash (`atlas_anim::pose_hash`) is written to the animator's `pose_hash`, so the
//!    pose joins the world hash, saves and golden replays through the component alone.
//!
//! The skeleton is the first skin of the glTF model at the animator's `skeleton` path and the
//! clip one of its animations by name, bound by `atlas_import::model_animation`. A run of a pack has
//! no model file: the skeleton and the clips are the pack's products
//! ([`atlas_scene_render::animation`]), and the graph its document. Each pair of model and clip is loaded once: the scene's at load (a warning line naming the first animator
//! of a pair that cannot play), a pair a system sets later at the first tick that names it (its
//! error once, as a diagnostic of the run). An animator that cannot play keeps its time and its
//! `pose_hash`.
//!
//! An animator whose `graph` names an `anim_graph` document (AN-6r) plays that graph instead:
//! the document is read and compiled once per pair of model and graph against the clips its
//! states name, the entity keeps its own parameters ([`atlas_anim::Params`]) and playback state
//! ([`atlas_anim::GraphState`]), and the parameter requests of the tick ([`ParamCall`], from
//! the scripts' `anim_set_float`, `anim_set_bool` and `anim_trigger`, or from
//! [`Animations::set`]) are applied in arrival order before the graph is evaluated for
//! `speed` times the step (nothing while not `playing`; a negative speed holds). `time` counts
//! the graph time played. A request the graph refuses, or for an entity that plays no graph,
//! is a diagnostic of the run (`ATL-ANIM-0011`) naming the entity; the other requests apply.
//!
//! An entity with a [`RootMotion`](crate::RootMotion) (AN-7) is moved by its animation: the
//! motion of the root bone leaves the pose and goes to its character (`anim_root`).
//!
//! ```text
//! { id: "ent_hero1", Mesh: { path: "models/hero.glb", texture: "", color: [] },
//!   Animator: { skeleton: "models/hero.glb", clip: "Walk", speed: 1.0, time: 0.0,
//!               playing: true, looping: true, pose_hash: 0 } }
//! ```

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use atlas_anim::errors::{BAD_PARAM, NO_SKELETON};
use atlas_anim::{
    evaluate, local_to_model, pose_hash, root_in_place, skinning_palette, Clip, CompiledGraph,
    Cursor, GraphState, Matrix, Params, Pose, RootMotion as Moved, Skeleton,
};
use atlas_assets::errors::PACK_NOT_IMPORTED;
use atlas_assets::{clip_path, product_path, refusal_in, EntryKind, Project as Files, ProjectPath};
use atlas_core::{err, AtlasError, Result};
use atlas_ecs::{Entity, World};
use atlas_import::{import_file, Imported, ImporterSet, ModelAsset};
use atlas_scene::PROPAGATE_SYSTEM;
use atlas_scene_render::animation::{decode_clip, decode_skeleton};
use atlas_sim::{SimContext, System};

use crate::anim_root::{choose, clip_motion, RootMotion};
use crate::content::{read_text, ContentSource};
use crate::project::SceneId;

pub use atlas_scene::Animator;

/// The name of the system that plays the animators.
pub const ANIM_SYSTEM: &str = "anim.play"; // fixed: a system name diagnostics and orders use

/// Its place in the tick: after the project's systems and scripts (priority 0), before the
/// physics step (`i32::MIN + 2`).
const ANIM_PRIORITY: i32 = i32::MIN + 3; // fixed: after scripts, before physics

/// The clips of a run by model path, then clip name; `None` for a pair that cannot play (its
/// error was reported once).
pub(crate) type Library = BTreeMap<String, BTreeMap<String, Option<Arc<Bound>>>>;

/// The graphs of a run by model path and graph path; `None` for a pair that cannot play.
pub(crate) type Graphs = BTreeMap<(String, String), Option<Arc<BoundGraph>>>;

/// A model's skeleton and one of its clips, bound to it.
pub(crate) struct Bound {
    pub(crate) skeleton: Skeleton,
    pub(crate) clip: Clip,
}

/// A model's skeleton, a graph compiled against the clips its states name, and those clips
/// bound, in the order the graph was compiled with.
pub(crate) struct BoundGraph {
    pub(crate) skeleton: Skeleton,
    pub(crate) graph: CompiledGraph,
    pub(crate) clips: Vec<Clip>,
}

/// One entity's graph: its parameters and playback state.
pub(crate) struct GraphRun {
    pub(crate) bound: Arc<BoundGraph>,
    pub(crate) params: Params,
    pub(crate) state: GraphState,
}

/// What an animator plays.
pub(crate) enum Source {
    Clip(Arc<Bound>),
    Graph(Box<GraphRun>),
}

impl Source {
    fn skeleton(&self) -> &Skeleton {
        match self {
            Self::Clip(bound) => &bound.skeleton,
            Self::Graph(run) => &run.bound.skeleton,
        }
    }
}

/// A parameter request for an entity's graph, by the name its document gives the parameter.
#[derive(Clone, Debug, PartialEq)]
pub enum ParamCall {
    /// Sets a float parameter.
    Float(String, f64),
    /// Sets a bool parameter.
    Bool(String, bool),
    /// Sets a trigger for the next evaluation.
    Trigger(String),
}

impl ParamCall {
    fn name(&self) -> &str {
        match self {
            Self::Float(name, _) | Self::Bool(name, _) | Self::Trigger(name) => name,
        }
    }

    /// Applies the request to `run`'s parameters.
    fn apply(&self, run: &mut GraphRun) -> Result<()> {
        let graph = &run.bound.graph;
        match self {
            Self::Float(name, value) => run.params.set_float(graph, name, *value as f32),
            Self::Bool(name, value) => run.params.set_bool(graph, name, *value),
            Self::Trigger(name) => run.params.trigger(graph, name),
        }
    }
}

/// The model path, clip name and graph path a source was looked up for.
pub(crate) type Key = (String, String, String);

/// What one animator plays and the pose it was sampled into.
pub(crate) struct Playing {
    pub(crate) key: Option<Key>,
    pub(crate) source: Option<Source>,
    pub(crate) pose: Pose,
    pub(crate) cursor: Cursor,
    /// The states of its [`RootMotion`] its graph was told (`None` without the component).
    pub(crate) roots: Option<String>,
    /// How the last tick moves the entity; `None` without a [`RootMotion`].
    pub(crate) root: Option<Moved>,
    /// The pass of the system that last saw the entity.
    pub(crate) seen: u64,
}

/// The animation of a run, a resource of its simulation: the clips and graphs it loaded, the
/// pose of every animator at the last tick, and the parameter requests waiting for the next.
pub struct Animations {
    /// Where the models, the clips and the graphs are read from.
    pub(crate) source: Arc<dyn ContentSource>,
    pub(crate) library: Library,
    pub(crate) graphs: Graphs,
    pub(crate) playing: BTreeMap<Entity, Playing>,
    /// Parameter requests in arrival order, applied at the next tick.
    pub(crate) pending: Vec<(Entity, ParamCall)>,
    pub(crate) pass: u64,
}

impl Animations {
    fn new(source: Arc<dyn ContentSource>) -> Self {
        Self {
            source,
            library: Library::new(),
            graphs: Graphs::new(),
            playing: BTreeMap::new(),
            pending: Vec::new(),
            pass: 0,
        }
    }

    /// Asks for `call` on the graph of `entity` at the next tick, after the requests already
    /// waiting.
    pub fn set(&mut self, entity: Entity, call: ParamCall) {
        self.pending.push((entity, call));
    }

    /// The pose the animator of `entity` was sampled into at the last tick, in its skeleton's
    /// bone order; `None` for an entity without an animator that plays.
    #[must_use]
    pub fn pose(&self, entity: Entity) -> Option<&Pose> {
        self.playing
            .get(&entity)
            .filter(|p| p.source.is_some())
            .map(|p| &p.pose)
    }

    /// How the animation of `entity` moved its root at the last tick, in the entity's frame,
    /// which its `CharacterController` follows; `None` for an entity without a
    /// [`RootMotion`] or whose animator does not play.
    #[must_use]
    pub fn root_motion(&self, entity: Entity) -> Option<Moved> {
        self.playing.get(&entity)?.root
    }

    /// [`Animations::root_motion`] of every entity that has one.
    #[cfg(feature = "physics")]
    pub(crate) fn root_motions(&self) -> BTreeMap<Entity, Moved> {
        let all = self.playing.iter();
        all.filter_map(|(e, p)| Some((*e, p.root?))).collect()
    }

    /// The name of the graph state the animator of `entity` plays (the one a cross-fade goes
    /// to); `None` for an entity without a graph that plays.
    #[must_use]
    pub fn graph_state(&self, entity: Entity) -> Option<&str> {
        match self.playing.get(&entity)?.source.as_ref()? {
            Source::Graph(run) => run.bound.graph.state_name(run.state.state()),
            Source::Clip(_) => None,
        }
    }

    /// Writes the skinning palette of the pose of `entity` at the last tick into `palette`
    /// (one matrix per joint of its skeleton, in the skin's joint order: what a skinned mesh of
    /// the model is drawn with), using `model` as scratch. Returns `false`, writing nothing,
    /// for an entity without an animator that plays.
    ///
    /// # Errors
    /// `ATL-ANIM-0004` when the pose does not fit the skeleton (it is sampled for it).
    pub fn palette(
        &self,
        entity: Entity,
        model: &mut Vec<Matrix>,
        palette: &mut Vec<Matrix>,
    ) -> Result<bool> {
        let Some((skeleton, pose)) = self
            .playing
            .get(&entity)
            .and_then(|p| Some((p.source.as_ref()?.skeleton(), &p.pose)))
        else {
            return Ok(false);
        };
        local_to_model(skeleton, pose, model)?;
        skinning_palette(skeleton, model, palette)?;
        Ok(true)
    }

    /// Plays the animator of `entity` for one tick of `dt` seconds, after applying `calls` to
    /// its graph; a refused call goes to `refused`. `asked` is what it plays with: the states of
    /// its [`RootMotion`], when it has one, and the calls.
    fn play(
        &mut self,
        entity: Entity,
        animator: &mut Animator,
        dt: f64,
        (roots, calls): (Option<String>, Vec<ParamCall>),
        refused: &mut Vec<(Entity, AtlasError)>,
    ) -> Result<()> {
        let Self {
            source: content,
            library,
            graphs,
            playing,
            pass,
            ..
        } = self;
        let content = content.as_ref();
        let state = playing.entry(entity).or_insert_with(|| Playing {
            key: None,
            source: None,
            pose: Pose::new(0),
            cursor: Cursor::new(),
            roots: None,
            root: None,
            seen: 0,
        });
        state.seen = *pass;
        state.root = None;
        let key = (
            animator.skeleton.clone(),
            animator.clip.clone(),
            animator.graph.clone(),
        );
        if state.key.as_ref() != Some(&key) {
            state.key = Some(key);
            state.source = None;
            state.cursor = Cursor::new();
            state.roots = None;
            state.source = if animator.graph.is_empty() {
                lookup(content, library, &animator.skeleton, &animator.clip)?.map(Source::Clip)
            } else {
                lookup_graph(content, graphs, &animator.skeleton, &animator.graph)?.map(|bound| {
                    Source::Graph(Box::new(GraphRun {
                        params: Params::new(&bound.graph),
                        state: GraphState::new(&bound.graph, bound.skeleton.len()),
                        bound,
                    }))
                })
            };
        }
        let run = match &mut state.source {
            Some(Source::Graph(run)) => Some(run),
            _ => None,
        };
        match run {
            Some(run) => {
                if state.roots != roots {
                    let (graph, playback) = (&run.bound.graph, &mut run.state);
                    if let Err(error) = choose(roots.as_deref(), graph, playback) {
                        refused.push((entity, error));
                    }
                    state.roots.clone_from(&roots);
                }
                for call in calls {
                    if let Err(error) = call.apply(run) {
                        refused.push((entity, error));
                    }
                }
            }
            None => refused.extend(calls.iter().map(|call| (entity, no_graph(call)))),
        }
        match &mut state.source {
            None => Ok(()),
            Some(Source::Clip(bound)) => {
                let clip = &bound.clip;
                let (pose, cursor) = (&mut state.pose, &mut state.cursor);
                let moved = play_clip(clip, animator, dt, roots.is_some(), (pose, cursor))?;
                state.root = moved;
                Ok(())
            }
            Some(Source::Graph(run)) => {
                let step = if animator.playing {
                    (animator.speed * dt).max(0.0)
                } else {
                    0.0
                };
                let bound = &run.bound;
                if state.pose.len() != bound.skeleton.len() {
                    state.pose = Pose::new(bound.skeleton.len());
                }
                evaluate(
                    &bound.graph,
                    &bound.clips,
                    &bound.skeleton,
                    &mut run.params,
                    step as f32,
                    &mut run.state,
                    &mut state.pose,
                )?;
                state.root = roots.map(|_| run.state.root_motion());
                animator.time += step;
                animator.pose_hash = pose_hash(&state.pose);
                Ok(())
            }
        }
    }
}

/// Plays `clip` for one tick of `dt` seconds into `pose`; `driven`, its root stays in place and
/// its motion is given back.
pub(crate) fn play_clip(
    clip: &Clip,
    animator: &mut Animator,
    dt: f64,
    driven: bool,
    (pose, cursor): (&mut Pose, &mut Cursor),
) -> Result<Option<Moved>> {
    let time = advance(animator, clip.duration(), dt);
    let moved = if driven {
        Some(clip_motion(animator, clip, dt, time)?)
    } else {
        None
    };
    animator.time = time;
    if pose.len() != clip.bone_count() {
        *pose = Pose::new(clip.bone_count());
    }
    cursor.sample(clip, time as f32, pose)?;
    if driven {
        root_in_place(clip, time as f32, pose)?;
    }
    animator.pose_hash = pose_hash(pose);
    Ok(moved)
}

/// The refusal of a request for an entity that plays no graph.
fn no_graph(call: &ParamCall) -> AtlasError {
    err!(
        BAD_PARAM,
        name = call.name(),
        reason = "the entity's Animator plays no graph"
    )
}

/// The clip of the pair, loaded on its first use: the error of a pair that cannot play is
/// returned once, later calls give `None`.
pub(crate) fn lookup(
    source: &dyn ContentSource,
    library: &mut Library,
    skeleton: &str,
    clip: &str,
) -> Result<Option<Arc<Bound>>> {
    if let Some(known) = library.get(skeleton).and_then(|m| m.get(clip)) {
        return Ok(known.clone());
    }
    let loaded = load(source, skeleton, clip);
    library
        .entry(skeleton.to_owned())
        .or_default()
        .insert(clip.to_owned(), loaded.as_ref().ok().cloned());
    loaded.map(Some)
}

/// The graph of the pair, loaded on its first use, as [`lookup`] does for clips.
fn lookup_graph(
    source: &dyn ContentSource,
    graphs: &mut Graphs,
    skeleton: &str,
    graph: &str,
) -> Result<Option<Arc<BoundGraph>>> {
    let key = (skeleton.to_owned(), graph.to_owned());
    if let Some(known) = graphs.get(&key) {
        return Ok(known.clone());
    }
    let loaded = load_graph(source, skeleton, graph);
    graphs.insert(key, loaded.as_ref().ok().cloned());
    loaded.map(Some)
}

/// What imports the skeletons and clips of a project folder's models; only
/// [`Imports::of`](crate::Imports::of) makes one, so a run of a pack links no importer.
#[derive(Clone, Copy)]
pub(crate) struct ImportRigs {
    /// The model at a project path of a folder.
    open: fn(&Path, &str) -> Result<Box<ModelAsset>>,
    /// The skeleton of a model and its clip of a name, bound.
    clip: fn(&ModelAsset, &str, &str) -> Result<(Skeleton, Clip)>,
}

impl ImportRigs {
    /// The engine's own.
    pub(crate) fn standard() -> Self {
        Self {
            open: import_rig,
            clip: atlas_import::model_animation,
        }
    }
}

/// The model at the project path `skeleton`, imported from the project folder `dir`.
fn import_rig(dir: &Path, skeleton: &str) -> Result<Box<ModelAsset>> {
    let path = ProjectPath::new(skeleton)?;
    match import_file(&Files::open(dir)?, &ImporterSet::standard(), &path)? {
        Imported::Model(model) => Ok(Box::new(model)),
        _ => Err(err!(
            NO_SKELETON,
            reason = format!("the file `{skeleton}` is not a model")
        )),
    }
}

/// What gives the skeleton and the clips of one model.
enum Rig<'a> {
    /// The model as imported from the project folder.
    Model(Box<ModelAsset>, ImportRigs),
    /// The products of a pack.
    Products(&'a dyn ContentSource),
}

impl<'a> Rig<'a> {
    /// The model at the project path `skeleton` of `source`.
    fn open(source: &'a dyn ContentSource, skeleton: &str) -> Result<Self> {
        if skeleton.is_empty() {
            return Err(err!(
                NO_SKELETON,
                reason = "the Animator's `skeleton` is empty"
            ));
        }
        match (source.folder(), source.imports()) {
            (Some(dir), Some(imports)) => {
                let model = (imports.rigs.open)(dir, skeleton)?;
                Ok(Self::Model(model, imports.rigs))
            }
            _ => Ok(Self::Products(source)),
        }
    }

    /// The skeleton of the model at `skeleton` and its clip `clip`, bound.
    fn clip(&self, skeleton: &str, clip: &str) -> Result<(Skeleton, Clip)> {
        let source = match self {
            Self::Model(model, rigs) => return (rigs.clip)(model, skeleton, clip),
            Self::Products(source) => *source,
        };
        // A damaged entry keeps its own code (`ATL-PACK-0003`).
        let missing = |path: &str| err!(PACK_NOT_IMPORTED, path = path);
        let entry = product_path(skeleton, EntryKind::Skeleton).ok_or_else(|| missing(skeleton))?;
        let bytes = source
            .read(&entry)
            .map_err(|e| refusal_in(&e).unwrap_or_else(|| missing(skeleton)))?;
        let bones = decode_skeleton(&entry, &bytes)?;
        let entry = clip_path(skeleton, clip);
        let bytes = source
            .read(&entry)
            .map_err(|e| refusal_in(&e).unwrap_or_else(|| missing(&entry)))?;
        let clip = decode_clip(&entry, &bones, &bytes)?;
        Ok((bones, clip))
    }
}

/// The skeleton of the model at the project path `skeleton` of `source` and its clip `clip`.
fn load(source: &dyn ContentSource, skeleton: &str, clip: &str) -> Result<Arc<Bound>> {
    let (skeleton, clip) = Rig::open(source, skeleton)?.clip(skeleton, clip)?;
    Ok(Arc::new(Bound { skeleton, clip }))
}

/// Reads and compiles the `anim_graph` document at the project path `graph`, and binds the clips
/// its states name from the model at `skeleton`.
pub(crate) fn load_graph(
    source: &dyn ContentSource,
    skeleton: &str,
    graph: &str,
) -> Result<Arc<BoundGraph>> {
    let rig = Rig::open(source, skeleton)?;
    let text = match source.folder() {
        // The project's door: the path cannot leave the folder.
        Some(dir) => Files::open(dir)?.read(&ProjectPath::new(graph)?)?,
        None => read_text(source, graph)?,
    };
    let (compiled, names) = atlas_import::compiled_graph(graph, &text)?;
    let mut bound_skeleton = None;
    let mut clips = Vec::with_capacity(names.len());
    for name in &names {
        let (bones, clip) = rig.clip(skeleton, name)?;
        bound_skeleton.get_or_insert(bones);
        clips.push(clip);
    }
    // A compiled graph has a state, and every state names a clip.
    let skeleton = bound_skeleton
        .ok_or_else(|| AtlasError::Internal(format!("the graph `{graph}` names no clip")))?;
    Ok(Arc::new(BoundGraph {
        skeleton,
        graph: compiled,
        clips,
    }))
}

/// The time of `animator` after a tick of `dt` seconds in a clip of `duration` seconds.
fn advance(animator: &Animator, duration: f32, dt: f64) -> f64 {
    if !animator.playing {
        return animator.time;
    }
    let duration = f64::from(duration);
    let time = animator.time + animator.speed * dt;
    if animator.looping && duration > 0.0 {
        time.rem_euclid(duration)
    } else {
        time.clamp(0.0, duration)
    }
}

/// The scene id of `entity`, or its slot when it has none.
fn name_of(world: &World, entity: Entity) -> String {
    world
        .get::<SceneId>(entity)
        .map_or_else(|| format!("{entity:?}"), |id| id.0.clone())
}

fn play(ctx: &mut SimContext<'_>) -> Result<()> {
    let dt = ctx.dt;
    let world = &mut *ctx.world;
    let animations = ctx
        .resources
        .get_mut::<Animations>()
        .ok_or_else(|| AtlasError::NotFound("the animations of the run".to_owned()))?;
    animations.pass += 1;
    let mut calls: BTreeMap<Entity, Vec<ParamCall>> = BTreeMap::new();
    for (entity, call) in std::mem::take(&mut animations.pending) {
        calls.entry(entity).or_default().push(call);
    }
    let mut roots: BTreeMap<Entity, String> = BTreeMap::new();
    world.for_each::<(&RootMotion,)>(|entity, (root,)| {
        roots.insert(entity, root.states.clone());
    })?;
    let mut failed: Option<(Entity, AtlasError)> = None;
    let mut refused = Vec::new();
    world.for_each::<(&mut Animator,)>(|entity, (animator,)| {
        let asked = (
            roots.remove(&entity),
            calls.remove(&entity).unwrap_or_default(),
        );
        if let Err(error) = animations.play(entity, animator, dt, asked, &mut refused) {
            failed.get_or_insert((entity, error));
        }
    })?;
    let pass = animations.pass;
    animations.playing.retain(|_, p| p.seen == pass);
    // Requests for entities without an animator.
    for (entity, asked) in calls {
        refused.extend(asked.iter().map(|call| (entity, no_graph(call))));
    }
    for (entity, error) in refused {
        let id = name_of(world, entity);
        let diagnostic = error
            .to_diagnostic()
            .with_context("entity", id.clone())
            .with_subject(format!("system:{ANIM_SYSTEM}/{id}"));
        ctx.diagnostics.report(diagnostic);
    }
    match failed {
        None => Ok(()),
        Some((entity, error)) => {
            let diagnostic = error
                .to_diagnostic()
                .with_context("entity", name_of(world, entity));
            Err(AtlasError::coded(diagnostic))
        }
    }
}

/// The animation requests of a script system's run, kept until the run ends and then queued
/// on the [`Animations`] of the simulation (a run without animators drops them).
#[cfg(any(feature = "scripts", feature = "lua"))]
#[derive(Default)]
pub(crate) struct ScriptAnims {
    calls: std::cell::RefCell<Vec<(Entity, ParamCall)>>,
}

#[cfg(any(feature = "scripts", feature = "lua"))]
impl atlas_script_as::AnimParams for ScriptAnims {
    fn send(&self, entity: Option<Entity>, calls: Vec<atlas_script_as::AnimCall>) {
        // A tick without components has no entity, so no graph to set.
        let Some(entity) = entity else {
            return;
        };
        let mut queued = self.calls.borrow_mut();
        for call in calls {
            queued.push((
                entity,
                match call {
                    atlas_script_as::AnimCall::Float(name, value) => ParamCall::Float(name, value),
                    atlas_script_as::AnimCall::Bool(name, value) => ParamCall::Bool(name, value),
                    atlas_script_as::AnimCall::Trigger(name) => ParamCall::Trigger(name),
                },
            ));
        }
    }
}

#[cfg(any(feature = "scripts", feature = "lua"))]
impl ScriptAnims {
    /// Queues the requests on the run's [`Animations`], in arrival order.
    pub(crate) fn finish(self, resources: &mut atlas_core::Resources) {
        if let Some(animations) = resources.get_mut::<Animations>() {
            animations.pending.extend(self.calls.into_inner());
        }
    }
}

/// Adds the [`Animations`] resource and [`ANIM_SYSTEM`] to `sim` when its world holds an
/// [`Animator`]; a scene without one runs no animation system. The models and graphs are read
/// from `source`: imported from its project folder, or the products of a pack. Returns one warning line per model and clip (or graph) of the scene that
/// cannot play, naming its first animator.
///
/// # Errors
/// A failed query of the world.
pub(crate) fn add_anim(
    source: &Arc<dyn ContentSource>,
    sim: &mut atlas_sim::Simulation,
) -> Result<Vec<String>> {
    let mut found = Vec::new();
    sim.world.for_each::<(&Animator,)>(|entity, (animator,)| {
        found.push((
            entity,
            animator.skeleton.clone(),
            animator.clip.clone(),
            animator.graph.clone(),
        ));
    })?;
    if found.is_empty() {
        return Ok(Vec::new());
    }
    let mut animations = Animations::new(Arc::clone(source));
    let mut lines = Vec::new();
    for (entity, skeleton, clip, graph) in found {
        let loaded = if graph.is_empty() {
            lookup(source.as_ref(), &mut animations.library, &skeleton, &clip).map(|_| ())
        } else {
            lookup_graph(source.as_ref(), &mut animations.graphs, &skeleton, &graph).map(|_| ())
        };
        if let Err(error) = loaded {
            let id = name_of(&sim.world, entity);
            lines.push(format!("atlas run: warning: {id}: {error}"));
        }
    }
    sim.resources.insert(animations);
    sim.add(
        System::new(ANIM_SYSTEM, play)
            .in_group(crate::project::WORLD_GROUP)
            .before(PROPAGATE_SYSTEM)
            .priority(ANIM_PRIORITY),
    );
    Ok(lines)
}

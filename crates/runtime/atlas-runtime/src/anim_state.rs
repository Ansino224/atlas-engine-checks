//! The section `anim` of a save (SV-3, save-games design 19.3; format `anim_state`): per entity
//! with a graph, its model and graph paths, the parameters by name, the state it plays by name
//! with its phase and cycles, the cross-fade (from a state by name, or from the frozen pose with
//! its share of root motion), and the parameter requests still waiting. A clip without a graph
//! needs nothing: its time is in its `Animator`, which the world section keeps.
//!
//! ```text
//! //! atlas anim_state 1
//! { graphs: [ { index: 1, generation: 0, id: "ent_hero1", model: "models/rig.gltf",
//!               graph: "anims/hero.atl", params: [ { name: "speed", float: 1.5 } ],
//!               state: "move", phase: 0.25, cycles: 0,
//!               fade: { from: "idle", from_phase: 0.5, from_cycles: 1, elapsed: 0.05,
//!                       duration: 0.25 } } ],
//!   pending: [ { index: 1, generation: 0, name: "jump", trigger: true } ] }
//! ```
//!
//! A load is a fresh start plus the save: every graph starts again, then takes its saved state.
//! A graph that changed after the save (a state or a parameter it no longer has, another
//! skeleton) starts afresh, and the load names it (`ATL-SAVE-0012`). The pose drawn right after
//! a load is that of the saved tick, for graphs and clips alike.

use std::collections::BTreeMap;
use std::sync::Arc;

use atlas_anim::{
    pose_of, root_in_place, BoneTransform, Cursor, FadeSource, Fading, GraphState, ParamValue,
    Params, Playback, Pose, StateTime,
};
use atlas_core::{err, AtlasError, Diagnostic, Result};
use atlas_ecs::{Entity, World};
use atlas_format::{Document, Header};
use atlas_math::Real;
use atlas_reflect::Value;
use atlas_replay::{own_text, read_own_text};
use atlas_save::errors::{BAD_WORLD, PARTS_AFRESH};
use atlas_sim::Simulation;

use crate::anim::{
    load_graph, lookup, Animations, Animator, BoundGraph, GraphRun, ParamCall, Playing, Source,
};
use crate::anim_root::{choose, RootMotion};
use crate::project::SceneId;
use crate::run_state::{check_finite, Read, Saved, StateSection};

/// The document type in the header.
const ANIM_STATE_TYPE: &str = "anim_state"; // fixed: the format name of formats.toml
/// The version this build writes and reads.
pub(crate) const ANIM_STATE_VERSION: u32 = 1; // fixed: the schema version of the section

/// An entity's exact identifier: its index and generation.
pub(crate) type Key = (u32, u32);

/// Where a graph plays, by the name of its state.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Named {
    pub(crate) state: String,
    pub(crate) phase: f32,
    pub(crate) cycles: u32,
}

/// What a saved fade comes from.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum NamedFrom {
    State(Named),
    /// The frozen pose, one transform a bone, and its share of root motion.
    Frozen(Vec<BoneTransform>, Real),
}

/// A saved cross-fade.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct NamedFade {
    pub(crate) from: NamedFrom,
    pub(crate) elapsed: f32,
    pub(crate) duration: f32,
}

/// The saved state of one graph.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SavedGraph {
    pub(crate) entity: Key,
    /// The scene id of the entity, for the warnings of a load.
    pub(crate) id: String,
    pub(crate) model: String,
    pub(crate) graph: String,
    pub(crate) params: Vec<(String, ParamValue)>,
    pub(crate) current: Named,
    pub(crate) fade: Option<NamedFade>,
}

/// The section `anim`.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct AnimState {
    pub(crate) graphs: Vec<SavedGraph>,
    pub(crate) pending: Vec<(Key, ParamCall)>,
}

/// The animation graphs of the run.
#[rustfmt::skip]
pub(crate) const ANIM: StateSection = StateSection { // fixed: the section of the graphs
    name: "anim",
    capture: |sim| {
        let Some(animations) = sim.resources.get::<Animations>() else {
            return Ok(None);
        };
        let state = anim_state(animations, &sim.world)?;
        anim_state_text(&state).map(|text| Some(text.into_bytes()))
    },
    read,
};

fn key(entity: Entity) -> Key {
    (entity.index(), entity.generation())
}

/// The name of a state of `run`'s graph (every index of a playback is one of its states).
fn named(run: &GraphRun, time: StateTime) -> Result<Named> {
    let state = run.bound.graph.state_name(time.state).ok_or_else(|| {
        AtlasError::Internal(format!(
            "the playback names a state {} it has not",
            time.state
        ))
    })?;
    Ok(Named {
        state: state.to_owned(),
        phase: time.phase,
        cycles: time.cycles,
    })
}

/// What the animations of the run hold that a save keeps.
fn anim_state(animations: &Animations, world: &World) -> Result<AnimState> {
    let mut graphs = Vec::new();
    for (entity, playing) in &animations.playing {
        let (Some((model, _, graph)), Some(Source::Graph(run))) = (&playing.key, &playing.source)
        else {
            continue;
        };
        let playback = run.state.playback();
        let fade = match playback.fade {
            None => None,
            Some(fading) => Some(NamedFade {
                from: match fading.from {
                    FadeSource::State(time) => NamedFrom::State(named(run, time)?),
                    FadeSource::Frozen { pose, root_weight } => {
                        let bones = (0..pose.len()).filter_map(|b| pose.bone(b)).collect();
                        NamedFrom::Frozen(bones, root_weight)
                    }
                },
                elapsed: fading.elapsed,
                duration: fading.duration,
            }),
        };
        let params = run.params.values(&run.bound.graph);
        graphs.push(SavedGraph {
            entity: key(*entity),
            id: world
                .get::<SceneId>(*entity)
                .map_or_else(String::new, |id| id.0.clone()),
            model: model.clone(),
            graph: graph.clone(),
            params: params.into_iter().map(|(n, v)| (n.to_owned(), v)).collect(),
            current: named(run, playback.current)?,
            fade,
        });
    }
    let pending = animations
        .pending
        .iter()
        .map(|(entity, call)| (key(*entity), call.clone()))
        .collect();
    Ok(AnimState { graphs, pending })
}

/// A graph read and bound, waiting for its entity.
struct Prepared {
    saved: SavedGraph,
    bound: Arc<BoundGraph>,
    params: Params,
    state: GraphState,
}

/// A graph of the save on the graph of this run: `Err` with what does not fit, which starts it
/// afresh.
fn bind(saved: &SavedGraph, bound: &Arc<BoundGraph>) -> std::result::Result<Prepared, String> {
    let graph = &bound.graph;
    let index = |named: &Named| {
        graph
            .state_of(&named.state)
            .map(|state| StateTime {
                state,
                phase: named.phase,
                cycles: named.cycles,
            })
            .ok_or_else(|| format!("no state `{}`", short(&named.state)))
    };
    let mut params = Params::new(graph);
    for (name, value) in &saved.params {
        let set = match value {
            ParamValue::Float(v) => params.set_float(graph, name, *v),
            ParamValue::Bool(v) => params.set_bool(graph, name, *v),
            ParamValue::Trigger => params.trigger(graph, name),
        };
        if set.is_err() {
            return Err(format!("no parameter `{}` of that kind", short(name)));
        }
    }
    let fade = match &saved.fade {
        None => None,
        Some(fade) => Some(Fading {
            from: match &fade.from {
                NamedFrom::State(named) => FadeSource::State(index(named)?),
                NamedFrom::Frozen(bones, root_weight) => {
                    if bones.len() != bound.skeleton.len() {
                        return Err("another skeleton".to_owned());
                    }
                    let mut pose = Pose::new(bones.len());
                    for (b, bone) in bones.iter().enumerate() {
                        pose.set_bone(b, *bone);
                    }
                    FadeSource::Frozen {
                        pose,
                        root_weight: *root_weight,
                    }
                }
            },
            elapsed: fade.elapsed,
            duration: fade.duration,
        }),
    };
    let playback = Playback {
        current: index(&saved.current)?,
        fade,
    };
    let mut state = GraphState::new(graph, bound.skeleton.len());
    state
        .set_playback(graph, &playback)
        .map_err(|error| error.to_string())?;
    Ok(Prepared {
        saved: saved.clone(),
        bound: Arc::clone(bound),
        params,
        state,
    })
}

/// The first characters of a name of a save, which may be anything.
fn short(name: &str) -> String {
    name.chars().take(120).collect()
}

fn read(saved: &Saved<'_>, sim: &Simulation) -> Result<Read> {
    let state = match saved.bytes {
        Some(bytes) => anim_state_of(saved.file, bytes)?,
        None => AnimState::default(),
    };
    let animations = sim.resources.get::<Animations>();
    let mut prepared = Vec::new();
    let mut loaded: BTreeMap<(String, String), Option<Arc<BoundGraph>>> = BTreeMap::new();
    let mut warnings = Vec::new();
    if let Some(animations) = animations {
        for graph in &state.graphs {
            let pair = (graph.model.clone(), graph.graph.clone());
            let bound = match animations.graphs.get(&pair) {
                Some(known) => known.clone(),
                None => loaded
                    .entry(pair)
                    .or_insert_with(|| {
                        let source = animations.source.as_ref();
                        load_graph(source, &graph.model, &graph.graph).ok()
                    })
                    .clone(),
            };
            // A graph that cannot play now does not play at the start of a run either.
            let Some(bound) = bound else {
                continue;
            };
            match bind(graph, &bound) {
                Ok(ready) => prepared.push(ready),
                Err(reason) => {
                    let parts = format!(
                        "the animation of `{}` (`{}`: {reason})",
                        short(&graph.id),
                        short(&graph.graph)
                    );
                    let warning = err!(PARTS_AFRESH, file = saved.file, parts = parts);
                    let subject = format!("anim:{}", short(&graph.id));
                    warnings.push(warning.to_diagnostic().with_subject(subject));
                }
            }
        }
    }
    let afresh = saved.bytes.is_none() && animations.is_some();
    let pending = state.pending;
    Ok(Read {
        apply: Box::new(move |sim| {
            let Simulation {
                world, resources, ..
            } = sim;
            match resources.get_mut::<Animations>() {
                Some(animations) => animations.restart(world, prepared, pending, loaded),
                None => Ok(()),
            }
        }),
        afresh,
        warnings: if saved.bytes.is_none() {
            Vec::<Diagnostic>::new()
        } else {
            warnings
        },
    })
}

impl Animations {
    /// Starts every animator of `world` again as at the start of a run, then gives the graphs
    /// of `prepared` their saved state and every animator the pose of the saved tick.
    fn restart(
        &mut self,
        world: &World,
        prepared: Vec<Prepared>,
        pending: Vec<(Key, ParamCall)>,
        loaded: BTreeMap<(String, String), Option<Arc<BoundGraph>>>,
    ) -> Result<()> {
        self.graphs.extend(loaded);
        self.playing.clear();
        let alive: BTreeMap<Key, Entity> = world.iter_entities().map(|e| (key(e), e)).collect();
        self.pending = pending
            .into_iter()
            .filter_map(|(k, call)| Some((*alive.get(&k)?, call)))
            .collect();
        for ready in prepared {
            let Some(&entity) = alive.get(&ready.saved.entity) else {
                continue;
            };
            let Some(animator) = world.get::<Animator>(entity) else {
                continue;
            };
            if animator.skeleton != ready.saved.model || animator.graph != ready.saved.graph {
                continue;
            }
            let mut run = GraphRun {
                bound: ready.bound,
                params: ready.params,
                state: ready.state,
            };
            let roots = world.get::<RootMotion>(entity).map(|r| r.states.clone());
            if roots.is_some() {
                // Its refusal was said when the graph first played.
                let _ = choose(roots.as_deref(), &run.bound.graph, &mut run.state);
            }
            let bound = &run.bound;
            let mut pose = Pose::new(bound.skeleton.len());
            let (graph, clips, skeleton) = (&bound.graph, &bound.clips, &bound.skeleton);
            pose_of(
                graph,
                clips,
                skeleton,
                &run.params,
                &mut run.state,
                &mut pose,
            )?;
            let key = (
                animator.skeleton.clone(),
                animator.clip.clone(),
                animator.graph.clone(),
            );
            self.playing.insert(
                entity,
                self.playing_of(key, Source::Graph(Box::new(run)), pose, roots),
            );
        }
        for entity in world.iter_entities() {
            let Some(animator) = world.get::<Animator>(entity) else {
                continue;
            };
            if !animator.graph.is_empty() || self.playing.contains_key(&entity) {
                continue;
            }
            let source = self.source.as_ref();
            let Ok(Some(bound)) = lookup(
                source,
                &mut self.library,
                &animator.skeleton,
                &animator.clip,
            ) else {
                continue;
            };
            let time = animator.time as f32;
            let mut pose = Pose::new(bound.clip.bone_count());
            let roots = world.get::<RootMotion>(entity).map(|r| r.states.clone());
            let sampled = Cursor::new()
                .sample(&bound.clip, time, &mut pose)
                .and_then(|()| {
                    if roots.is_some() {
                        root_in_place(&bound.clip, time, &mut pose)
                    } else {
                        Ok(())
                    }
                });
            // A time that cannot be sampled is said by the next tick.
            if sampled.is_ok() {
                let key = (
                    animator.skeleton.clone(),
                    animator.clip.clone(),
                    animator.graph.clone(),
                );
                self.playing.insert(
                    entity,
                    self.playing_of(key, Source::Clip(bound), pose, None),
                );
            }
        }
        Ok(())
    }

    fn playing_of(
        &self,
        key: crate::anim::Key,
        source: Source,
        pose: Pose,
        roots: Option<String>,
    ) -> Playing {
        Playing {
            key: Some(key),
            source: Some(source),
            pose,
            cursor: Cursor::new(),
            roots,
            root: None,
            seen: self.pass,
        }
    }
}

/// A number of either precision as written (generic, so one line builds in both).
fn widen<T: Into<f64>>(value: T) -> f64 {
    value.into()
}

fn float(value: f32) -> Value {
    Value::Float(f64::from(value))
}

fn uint(value: u64) -> Value {
    Value::UInt(value)
}

fn text(value: &str) -> Value {
    Value::Str(value.to_owned())
}

fn field(name: &str, value: Value) -> (String, Value) {
    (name.to_owned(), value)
}

fn key_fields(key: Key) -> Vec<(String, Value)> {
    vec![
        field("index", uint(u64::from(key.0))),
        field("generation", uint(u64::from(key.1))),
    ]
}

fn bone_value(bone: &BoneTransform) -> Value {
    let numbers = bone
        .translation
        .iter()
        .chain(&bone.rotation)
        .chain(&bone.scale);
    Value::List(numbers.map(|n| float(*n)).collect())
}

/// The value of a parameter or a request, after its name.
fn param_field(value: ParamValue) -> (String, Value) {
    match value {
        ParamValue::Float(v) => field("float", float(v)),
        ParamValue::Bool(v) => field("bool", Value::Bool(v)),
        ParamValue::Trigger => field("trigger", Value::Bool(true)),
    }
}

/// The text of `state`.
///
/// # Errors
/// `ATL-SAVE-0011` for a number that is not finite, which no load would read.
pub(crate) fn anim_state_text(state: &AnimState) -> Result<String> {
    let graphs = state
        .graphs
        .iter()
        .map(|g| {
            let mut fields = key_fields(g.entity);
            fields.extend([
                field("id", text(&g.id)),
                field("model", text(&g.model)),
                field("graph", text(&g.graph)),
            ]);
            let params = g.params.iter().map(|(name, value)| {
                Value::Struct(vec![field("name", text(name)), param_field(*value)])
            });
            fields.push(field("params", Value::List(params.collect())));
            fields.extend([
                field("state", text(&g.current.state)),
                field("phase", float(g.current.phase)),
                field("cycles", uint(u64::from(g.current.cycles))),
            ]);
            if let Some(fade) = &g.fade {
                let mut of = match &fade.from {
                    NamedFrom::State(from) => vec![
                        field("from", text(&from.state)),
                        field("from_phase", float(from.phase)),
                        field("from_cycles", uint(u64::from(from.cycles))),
                    ],
                    NamedFrom::Frozen(bones, weight) => vec![
                        field(
                            "frozen",
                            Value::List(bones.iter().map(bone_value).collect()),
                        ),
                        field("root_weight", Value::Float(widen(*weight))),
                    ],
                };
                of.extend([
                    field("elapsed", float(fade.elapsed)),
                    field("duration", float(fade.duration)),
                ]);
                fields.push(field("fade", Value::Struct(of)));
            }
            Value::Struct(fields)
        })
        .collect();
    let pending = state
        .pending
        .iter()
        .map(|(key, call)| {
            let mut fields = key_fields(*key);
            let (name, value) = match call {
                ParamCall::Float(name, v) => (name, field("float", Value::Float(*v))),
                ParamCall::Bool(name, v) => (name, field("bool", Value::Bool(*v))),
                ParamCall::Trigger(name) => (name, field("trigger", Value::Bool(true))),
            };
            fields.extend([field("name", text(name)), value]);
            Value::Struct(fields)
        })
        .collect();
    let value = Value::Struct(vec![
        field("graphs", Value::List(graphs)),
        field("pending", Value::List(pending)),
    ]);
    check_finite("the animations", &value)?;
    own_text(&Document {
        header: Header {
            doc_type: ANIM_STATE_TYPE.to_owned(),
            version: ANIM_STATE_VERSION,
            schema: None,
        },
        value,
    })
}

/// A finite number of the document (a float, or a whole number written without a point).
fn number(value: Option<&Value>) -> Option<f64> {
    let wide = match value? {
        Value::Float(f) => *f,
        Value::Int(i) => *i as f64,
        Value::UInt(u) => *u as f64,
        _ => return None,
    };
    wide.is_finite().then_some(wide)
}

/// A number written from an `f32`, read back exactly.
fn single(value: Option<&Value>) -> Option<f32> {
    let wide = number(value)?;
    let narrow = wide as f32;
    narrow.is_finite().then_some(narrow)
}

fn whole32(value: Option<&Value>) -> Option<u32> {
    match value? {
        Value::UInt(u) => u32::try_from(*u).ok(),
        _ => None,
    }
}

fn string(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::Str(s) => Some(s.clone()),
        _ => None,
    }
}

fn key_of(value: &Value) -> Option<Key> {
    Some((
        whole32(value.field("index"))?,
        whole32(value.field("generation"))?,
    ))
}

/// A parameter value or a request after its name: exactly one of `float`, `bool`, `trigger`. A
/// float is checked as a whole number of the document here; a parameter narrows it after.
fn param_of(value: &Value) -> Option<ParamValue> {
    let Value::Struct(fields) = value else {
        return None;
    };
    let mut found = None;
    for (name, v) in fields {
        let this = match (name.as_str(), v) {
            ("float", _) => number(Some(v)).map(|_| ParamValue::Float(0.0))?,
            ("bool", Value::Bool(b)) => ParamValue::Bool(*b),
            ("trigger", Value::Bool(true)) => ParamValue::Trigger,
            ("bool" | "trigger", _) => return None,
            _ => continue,
        };
        if found.replace(this).is_some() {
            return None;
        }
    }
    found
}

fn bone_of(value: &Value) -> Option<BoneTransform> {
    let Value::List(items) = value else {
        return None;
    };
    if items.len() != 10 {
        return None;
    }
    let mut n = [0.0_f32; 10];
    for (slot, item) in n.iter_mut().zip(items) {
        *slot = single(Some(item))?;
    }
    Some(BoneTransform {
        translation: [n[0], n[1], n[2]],
        rotation: [n[3], n[4], n[5], n[6]],
        scale: [n[7], n[8], n[9]],
    })
}

fn fade_of(value: &Value) -> Option<NamedFade> {
    let from = match (value.field("from"), value.field("frozen")) {
        (Some(state), None) => NamedFrom::State(Named {
            state: string(Some(state))?,
            phase: single(value.field("from_phase"))?,
            cycles: whole32(value.field("from_cycles"))?,
        }),
        (None, Some(Value::List(bones))) => NamedFrom::Frozen(
            bones.iter().map(bone_of).collect::<Option<_>>()?,
            number(value.field("root_weight"))? as Real,
        ),
        _ => return None,
    };
    Some(NamedFade {
        from,
        elapsed: single(value.field("elapsed"))?,
        duration: single(value.field("duration"))?,
    })
}

fn graph_of(value: &Value) -> Option<SavedGraph> {
    let Some(Value::List(params)) = value.field("params") else {
        return None;
    };
    let params = params
        .iter()
        .map(|p| {
            let value = match param_of(p)? {
                ParamValue::Float(_) => ParamValue::Float(single(p.field("float"))?),
                other => other,
            };
            Some((string(p.field("name"))?, value))
        })
        .collect::<Option<_>>()?;
    let fade = match value.field("fade") {
        None => None,
        Some(fade) => Some(fade_of(fade)?),
    };
    Some(SavedGraph {
        entity: key_of(value)?,
        id: string(value.field("id"))?,
        model: string(value.field("model"))?,
        graph: string(value.field("graph"))?,
        params,
        current: Named {
            state: string(value.field("state"))?,
            phase: single(value.field("phase"))?,
            cycles: whole32(value.field("cycles"))?,
        },
        fade,
    })
}

fn pending_of(value: &Value) -> Option<(Key, ParamCall)> {
    let name = string(value.field("name"))?;
    let call = match (param_of(value)?, value.field("float")) {
        // A request keeps its number as the script gave it.
        (ParamValue::Float(_), float) => ParamCall::Float(name, number(float)?),
        (ParamValue::Bool(v), _) => ParamCall::Bool(name, v),
        (ParamValue::Trigger, _) => ParamCall::Trigger(name),
    };
    Some((key_of(value)?, call))
}

/// Reads the section of the save `file`.
///
/// # Errors
/// `ATL-SAVE-0010` for a section that is not this document; the errors of the format.
pub(crate) fn anim_state_of(file: &str, bytes: &[u8]) -> Result<AnimState> {
    let bad = || -> AtlasError {
        let reason = "its anim section is not an anim state";
        err!(BAD_WORLD, file = file, reason = reason)
    };
    let text = std::str::from_utf8(bytes).map_err(|_| bad())?;
    let document = read_own_text(file, text)?;
    if document.header.doc_type != ANIM_STATE_TYPE {
        return Err(bad());
    }
    document.expect_version(file, ANIM_STATE_VERSION)?;
    let (Some(Value::List(graphs)), Some(Value::List(pending))) = (
        document.value.field("graphs"),
        document.value.field("pending"),
    ) else {
        return Err(bad());
    };
    Ok(AnimState {
        graphs: graphs
            .iter()
            .map(|g| graph_of(g).ok_or_else(bad))
            .collect::<Result<_>>()?,
        pending: pending
            .iter()
            .map(|p| pending_of(p).ok_or_else(bad))
            .collect::<Result<_>>()?,
    })
}

#[cfg(test)]
#[path = "anim_state_text_tests.rs"]
mod tests;

//! Evaluating a compiled graph (AN-6): one tick advances the playing state (and the state a
//! cross-fade leaves), fires the first transition whose conditions hold, and writes the pose.
//!
//! The order of a tick, which the reference interpreter of the tests follows too:
//! 1. the current state's phase advances by `dt` times its speed over its length (a 1D blend's
//!    length is the mix of its two clips' lengths); a looping state wraps, another holds at its
//!    end; a running fade advances too and ends once its time is up;
//! 2. the first transition from the current state whose exit time has passed and whose
//!    conditions all hold fires (one per tick): the new state starts at phase zero with a fade
//!    from the old one (from a frozen copy of the pose when a fade was already running, so the
//!    pose never jumps);
//! 3. the pose: the current state's motion, mixed under a fade with the source by a smooth step
//!    of the fade's progress (`3t² - 2t³`, so the pose and its velocity are continuous at both
//!    ends; at the tick a transition fires the pose is the source's bit for bit);
//! 4. every trigger is cleared: a trigger lives one tick, so the transition it fired cannot see
//!    it again, and one no transition took does not fire later.
//!
//! The states asked to move the entity ([`GraphState::drive_root`], AN-7; none by default) are
//! sampled with their root in place, and the motion of the tick ([`GraphState::root_motion`]) is
//! the one of step 1, mixed by the fade as the pose is: what the playing state and the fade's
//! source moved during the tick, before a transition fires, so a transition loses no motion. A
//! frozen pose moves nothing.
//!
//! Plain `f32` arithmetic in a fixed order and no allocation after [`GraphState::new`].

use atlas_core::{err, Result};

use crate::blend::{blend, Layer};
use crate::clip::Clip;
use crate::compile::{CompiledGraph, Op};
use crate::errors::{BAD_GRAPH, BAD_PARAM, BAD_TIME, POSE_SIZE};
use crate::graph::{Compare, ParamValue, Test};
use crate::pose::Pose;
use crate::root::{root_in_place, root_motion, RootMotion};
use crate::sample::Cursor;
use crate::skeleton::Skeleton;

/// A parameter's current value.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Value {
    Float(f32),
    Bool(bool),
    /// Whether the trigger is set.
    Trigger(bool),
}

/// The parameters of one character's graph, written by the game between ticks.
#[derive(Clone, Debug, PartialEq)]
pub struct Params {
    values: Vec<Value>,
}

impl Params {
    /// The defaults of `graph`'s parameters; no trigger set.
    #[must_use]
    pub fn new(graph: &CompiledGraph) -> Self {
        let values = graph
            .params
            .iter()
            .map(|(_, v)| match v {
                ParamValue::Float(f) => Value::Float(*f),
                ParamValue::Bool(b) => Value::Bool(*b),
                ParamValue::Trigger => Value::Trigger(false),
            })
            .collect();
        Self { values }
    }

    /// The slot of `name`, which must hold a `want`.
    fn slot(&mut self, graph: &CompiledGraph, name: &str, want: &str) -> Result<&mut Value> {
        let refuse = |reason: String| err!(BAD_PARAM, name = name, reason = reason);
        let index = graph
            .param(name)
            .ok_or_else(|| refuse("the graph has no parameter of that name".to_owned()))?;
        let slot = self
            .values
            .get_mut(index)
            .ok_or_else(|| refuse("the parameters were made for another graph".to_owned()))?;
        let have = match slot {
            Value::Float(_) => "float",
            Value::Bool(_) => "bool",
            Value::Trigger(_) => "trigger",
        };
        if have != want {
            return Err(refuse(format!("it is a {have} parameter, not a {want}")));
        }
        Ok(slot)
    }

    /// Sets the float parameter `name`.
    ///
    /// # Errors
    /// `ATL-ANIM-0011` when the graph has no float parameter `name` or `value` is not finite.
    pub fn set_float(&mut self, graph: &CompiledGraph, name: &str, value: f32) -> Result<()> {
        if !value.is_finite() {
            let reason = format!("the value {value} is not finite");
            return Err(err!(BAD_PARAM, name = name, reason = reason));
        }
        *self.slot(graph, name, "float")? = Value::Float(value);
        Ok(())
    }

    /// Sets the bool parameter `name`.
    ///
    /// # Errors
    /// `ATL-ANIM-0011` when the graph has no bool parameter `name`.
    pub fn set_bool(&mut self, graph: &CompiledGraph, name: &str, value: bool) -> Result<()> {
        *self.slot(graph, name, "bool")? = Value::Bool(value);
        Ok(())
    }

    /// Sets the trigger `name` for the next tick.
    ///
    /// # Errors
    /// `ATL-ANIM-0011` when the graph has no trigger `name`.
    pub fn trigger(&mut self, graph: &CompiledGraph, name: &str) -> Result<()> {
        *self.slot(graph, name, "trigger")? = Value::Trigger(true);
        Ok(())
    }

    /// The value of the float parameter `name`.
    #[must_use]
    pub fn float(&self, graph: &CompiledGraph, name: &str) -> Option<f32> {
        match self.values.get(graph.param(name)?)? {
            Value::Float(f) => Some(*f),
            _ => None,
        }
    }

    /// The value of the bool parameter `name`.
    #[must_use]
    pub fn bool(&self, graph: &CompiledGraph, name: &str) -> Option<bool> {
        match self.values.get(graph.param(name)?)? {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }

    fn float_at(&self, index: usize) -> f32 {
        match self.values.get(index) {
            Some(Value::Float(f)) => *f,
            _ => 0.0,
        }
    }

    /// Whether the condition `test` on parameter `index` holds.
    fn holds(&self, index: usize, test: Test) -> bool {
        match (self.values.get(index), test) {
            (Some(Value::Float(x)), Test::Float(op, v)) => match op {
                Compare::Less => *x < v,
                Compare::LessEq => *x <= v,
                Compare::Greater => *x > v,
                Compare::GreaterEq => *x >= v,
            },
            (Some(Value::Bool(x)), Test::Bool(v)) => *x == v,
            (Some(Value::Trigger(set)), Test::Trigger) => *set,
            _ => false,
        }
    }

    fn drop_triggers(&mut self) {
        for value in &mut self.values {
            if let Value::Trigger(set) = value {
                *set = false;
            }
        }
    }
}

/// A state being played: which, how far into its length (0 to 1) and how many times it wrapped.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Playing {
    state: usize,
    phase: f32,
    cycles: u32,
}

/// A cross-fade: from a state still playing, or (`None`) from the frozen pose.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Fade {
    from: Option<Playing>,
    elapsed: f32,
    duration: f32,
}

/// The playback state of one character's graph and its scratch poses.
#[derive(Clone, Debug, PartialEq)]
pub struct GraphState {
    current: Playing,
    fade: Option<Fade>,
    frozen: Pose,
    source: Pose,
    target: Pose,
    a: Pose,
    b: Pose,
    cursors: Vec<Cursor>,
    /// Whether each state of the graph moves the entity by its root (AN-7).
    roots: Vec<bool>,
    /// The root motion of the last tick.
    root: RootMotion,
    /// The share of the frozen pose that moved the entity when it was frozen.
    frozen_root: RootMotion,
}

impl GraphState {
    /// The start of `graph` (its first state at phase zero) for a skeleton of `bones` bones.
    #[must_use]
    pub fn new(graph: &CompiledGraph, bones: usize) -> Self {
        Self {
            current: Playing {
                state: 0,
                phase: 0.0,
                cycles: 0,
            },
            fade: None,
            frozen: Pose::new(bones),
            source: Pose::new(bones),
            target: Pose::new(bones),
            a: Pose::new(bones),
            b: Pose::new(bones),
            cursors: vec![Cursor::new(); graph.clip_count()],
            roots: vec![false; graph.state_count()],
            root: RootMotion::default(),
            frozen_root: RootMotion::default(),
        }
    }

    /// The state playing (the one a fade goes to).
    #[must_use]
    pub fn state(&self) -> usize {
        self.current.state
    }

    /// How far into its length the playing state is, from 0 to 1.
    #[must_use]
    pub fn phase(&self) -> f32 {
        self.current.phase
    }

    /// Whether a cross-fade is running.
    #[must_use]
    pub fn fading(&self) -> bool {
        self.fade.is_some()
    }

    /// Whether the state `state` moves the entity by its root from the next tick on (`on`), with
    /// its pose left in place, or keeps its root motion in the pose (how every state starts).
    /// Returns `false`, changing nothing, for a state the graph does not have.
    pub fn drive_root(&mut self, state: usize, on: bool) -> bool {
        let slot = self.roots.get_mut(state);
        let known = slot.is_some();
        if let Some(slot) = slot {
            *slot = on;
        }
        known
    }

    /// How the last tick moves the entity: the motion of the states [`GraphState::drive_root`]
    /// chose, by their share of the pose.
    #[must_use]
    pub fn root_motion(&self) -> RootMotion {
        self.root
    }

    /// The storage this state holds, in elements: it does not grow after the first tick.
    #[must_use]
    pub fn capacity(&self) -> usize {
        let poses = [&self.frozen, &self.source, &self.target, &self.a, &self.b];
        poses.iter().map(|p| p.capacity()).sum::<usize>()
            + self.cursors.capacity()
            + self.cursors.iter().map(Cursor::capacity).sum::<usize>()
    }
}

#[path = "eval_playback.rs"]
mod playback;
pub use playback::{FadeSource, Fading, Playback, StateTime};

/// Writes into `out` the pose of `state` as it stands, without a tick (the pose of the last
/// tick, for a playback just put in place).
///
/// # Errors
/// Those of [`evaluate`].
pub fn pose_of(
    graph: &CompiledGraph,
    clips: &[Clip],
    skeleton: &Skeleton,
    params: &Params,
    state: &mut GraphState,
    out: &mut Pose,
) -> Result<()> {
    check(graph, clips, skeleton, 0.0, state, out)?;
    for (cursor, clip) in state.cursors.iter_mut().zip(clips) {
        cursor.prepare(clip);
    }
    output(graph, clips, skeleton, params, state, out)
}

/// The two clips of a motion and the weight of the second (`None`: the first alone).
fn parts(graph: &CompiledGraph, params: &Params, op: Op) -> (usize, Option<(usize, f32)>) {
    let (param, first, count) = match op {
        Op::Clip { clip } => return (clip, None),
        Op::Blend1d {
            param,
            first,
            count,
        } => (param, first, count),
    };
    let points = graph.points.get(first..first + count).unwrap_or(&[]);
    let v = params.float_at(param);
    let (Some(&(low, low_clip)), Some(&(high, high_clip))) = (points.first(), points.last()) else {
        return (0, None);
    };
    if v <= low {
        return (low_clip, None);
    }
    if v >= high {
        return (high_clip, None);
    }
    for pair in points.windows(2) {
        if let [(a, ca), (b, cb)] = pair {
            if v < *b {
                return (*ca, Some((*cb, (v - a) / (b - a))));
            }
        }
    }
    (high_clip, None)
}

fn clip_duration(clips: &[Clip], clip: usize) -> f32 {
    clips.get(clip).map_or(0.0, Clip::duration)
}

/// Advances `playing` by `dt`.
fn advance(
    graph: &CompiledGraph,
    clips: &[Clip],
    params: &Params,
    playing: Playing,
    dt: f32,
) -> Playing {
    let (Some(state), Some(op)) = (
        graph.states.get(playing.state),
        graph.ops.get(playing.state),
    ) else {
        return playing;
    };
    let (a, mix) = parts(graph, params, *op);
    let da = clip_duration(clips, a);
    let duration = match mix {
        Some((b, w)) => da + (clip_duration(clips, b) - da) * w,
        None => da,
    };
    let next = playing.phase + dt * state.speed / duration;
    if !(duration > 0.0 && next.is_finite()) {
        return playing;
    }
    if !state.looping {
        return Playing {
            phase: next.min(1.0),
            ..playing
        };
    }
    let rest = next % 1.0;
    Playing {
        phase: rest,
        cycles: playing.cycles.saturating_add((next - rest) as u32),
        ..playing
    }
}

/// How far into a cross-fade the pose is, from its source (0) to the playing state (1).
fn fade_weight(fade: Fade) -> f32 {
    let t = (fade.elapsed / fade.duration).min(1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The root motion of one state from `before` to `after`, the same state a tick later: none
/// when it does not move the entity.
fn moved(
    graph: &CompiledGraph,
    clips: &[Clip],
    params: &Params,
    roots: &[bool],
    (before, after): (Playing, Playing),
) -> Result<RootMotion> {
    let drives = roots.get(after.state).copied().unwrap_or(false);
    let (true, Some(op)) = (drives, graph.ops.get(after.state)) else {
        return Ok(RootMotion::default());
    };
    let cycles = i64::from(after.cycles) - i64::from(before.cycles);
    let of = |clip: usize| {
        clips.get(clip).map_or(Ok(RootMotion::default()), |clip| {
            let length = clip.duration();
            root_motion(clip, before.phase * length, after.phase * length, cycles)
        })
    };
    let (a, mix) = parts(graph, params, *op);
    match mix {
        None => of(a),
        Some((b, w)) => Ok(of(a)?.mix(of(b)?, w)),
    }
}

/// The buffers a motion is sampled with, and the states whose root stays in place.
struct Scratch<'a> {
    a: &'a mut Pose,
    b: &'a mut Pose,
    cursors: &'a mut [Cursor],
    roots: &'a [bool],
}

/// Writes the pose of `playing` into `out`.
fn motion(
    graph: &CompiledGraph,
    clips: &[Clip],
    skeleton: &Skeleton,
    params: &Params,
    playing: Playing,
    scratch: &mut Scratch<'_>,
    out: &mut Pose,
) -> Result<()> {
    let missing = || {
        err!(
            BAD_GRAPH,
            path = "clips",
            reason = "a clip index is out of range"
        )
    };
    let op = graph.ops.get(playing.state).copied().ok_or_else(missing)?;
    let (a, mix) = parts(graph, params, op);
    let in_place = scratch.roots.get(playing.state).copied().unwrap_or(false);
    let mut play = |clip: usize, pose: &mut Pose| -> Result<()> {
        let clip_ref = clips.get(clip).ok_or_else(missing)?;
        let cursor = scratch.cursors.get_mut(clip).ok_or_else(missing)?;
        let time = playing.phase * clip_ref.duration();
        cursor.sample(clip_ref, time, pose)?;
        if in_place {
            root_in_place(clip_ref, time, pose)?;
        }
        Ok(())
    };
    let Some((b, w)) = mix else {
        return play(a, out);
    };
    play(a, scratch.a)?;
    play(b, scratch.b)?;
    let layers = [
        Layer {
            pose: scratch.a,
            weight: 1.0 - w,
            mask: None,
        },
        Layer {
            pose: scratch.b,
            weight: w,
            mask: None,
        },
    ];
    blend(skeleton, &layers, out)
}

/// Writes the pose of the tick into `out`: the playing state, under a fade mixed with its
/// source.
fn output(
    graph: &CompiledGraph,
    clips: &[Clip],
    skeleton: &Skeleton,
    params: &Params,
    st: &mut GraphState,
    out: &mut Pose,
) -> Result<()> {
    let GraphState {
        current,
        fade,
        frozen,
        source,
        target,
        a,
        b,
        cursors,
        roots,
        ..
    } = st;
    let mut scratch = Scratch {
        a,
        b,
        cursors,
        roots,
    };
    let Some(fade) = fade else {
        return motion(graph, clips, skeleton, params, *current, &mut scratch, out);
    };
    motion(
        graph,
        clips,
        skeleton,
        params,
        *current,
        &mut scratch,
        target,
    )?;
    let from: &Pose = match fade.from {
        Some(playing) => {
            motion(
                graph,
                clips,
                skeleton,
                params,
                playing,
                &mut scratch,
                source,
            )?;
            source
        }
        None => frozen,
    };
    let w = fade_weight(*fade);
    let layers = [
        Layer {
            pose: from,
            weight: 1.0 - w,
            mask: None,
        },
        Layer {
            pose: target,
            weight: w,
            mask: None,
        },
    ];
    blend(skeleton, &layers, out)
}

/// Checks that the inputs of [`evaluate`] fit together.
fn check(
    graph: &CompiledGraph,
    clips: &[Clip],
    skeleton: &Skeleton,
    dt: f32,
    st: &GraphState,
    out: &Pose,
) -> Result<()> {
    if clips.len() != graph.clips {
        let reason = format!(
            "it was compiled for {} clips and is given {}",
            graph.clips,
            clips.len()
        );
        return Err(err!(BAD_GRAPH, path = "clips", reason = reason));
    }
    if st.cursors.len() != graph.clips || st.current.state >= graph.states.len() {
        let reason = "the playback state was made for another graph";
        return Err(err!(BAD_GRAPH, path = "state", reason = reason));
    }
    let bones = skeleton.len();
    for got in [out.len(), st.frozen.len(), st.a.len()] {
        if got != bones {
            return Err(err!(POSE_SIZE, got = got, expected = bones));
        }
    }
    if !(dt.is_finite() && dt >= 0.0) {
        return Err(err!(BAD_TIME, time = dt));
    }
    Ok(())
}

/// Plays one tick of `dt` seconds of `graph` and writes the pose into `out`. `clips` are the
/// clips named at [`compile`](crate::compile), in that order, bound to `skeleton`.
///
/// # Errors
/// `ATL-ANIM-0010` when `clips` or `state` do not belong to `graph`, `ATL-ANIM-0004` for a pose
/// or state of another skeleton size, `ATL-ANIM-0005` for a `dt` that is negative or not
/// finite, and the errors of sampling and blending.
pub fn evaluate(
    graph: &CompiledGraph,
    clips: &[Clip],
    skeleton: &Skeleton,
    params: &mut Params,
    dt: f32,
    state: &mut GraphState,
    out: &mut Pose,
) -> Result<()> {
    check(graph, clips, skeleton, dt, state, out)?;
    for (cursor, clip) in state.cursors.iter_mut().zip(clips) {
        cursor.prepare(clip);
    }
    let before = state.current;
    state.current = advance(graph, clips, params, before, dt);
    state.root = moved(graph, clips, params, &state.roots, (before, state.current))?;
    if let Some(fade) = state.fade {
        let elapsed = fade.elapsed + dt;
        state.fade = (elapsed < fade.duration).then(|| Fade {
            from: fade
                .from
                .map(|playing| advance(graph, clips, params, playing, dt)),
            elapsed,
            ..fade
        });
        if let Some(now) = state.fade {
            let source = match (fade.from, now.from) {
                (Some(a), Some(b)) => moved(graph, clips, params, &state.roots, (a, b))?,
                _ => state.frozen_root,
            };
            state.root = source.mix(state.root, fade_weight(now));
        }
    }
    let current = state.current;
    let fired = graph.transitions.iter().find(|t| {
        let exit = t
            .exit_time
            .is_none_or(|e| current.cycles as f32 + current.phase >= e);
        let checks = graph.checks.get(t.first..t.first + t.count).unwrap_or(&[]);
        t.from == current.state && exit && checks.iter().all(|c| params.holds(c.param, c.test))
    });
    if let Some(t) = fired {
        state.fade = if t.fade > 0.0 {
            let from = if state.fade.is_some() {
                output(graph, clips, skeleton, params, state, out)?;
                state.frozen.copy_from(out);
                state.frozen_root = RootMotion {
                    weight: state.root.weight,
                    ..RootMotion::default()
                };
                None
            } else {
                Some(current)
            };
            Some(Fade {
                from,
                elapsed: 0.0,
                duration: t.fade,
            })
        } else {
            None
        };
        state.current = Playing {
            state: t.to,
            phase: 0.0,
            cycles: 0,
        };
    }
    output(graph, clips, skeleton, params, state, out)?;
    params.drop_triggers();
    Ok(())
}

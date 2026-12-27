//! Compiling a graph document (AN-6, the design's "Animation refinements"): every name is
//! resolved once to an index (parameters, states, clips), every number checked, and each state's
//! motion becomes one flat operation, so evaluation never looks up a name or fails on the data.
//! A name that does not resolve is a coded error with its path in the document
//! (`transitions[1].when[0].param`).

use atlas_core::{err, AtlasError, Result};

use crate::errors::BAD_GRAPH;
use crate::graph::{Condition, GraphDesc, Motion, ParamValue, StateDesc, Test, TransitionDesc};

/// The operation that makes a state's pose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    /// Samples the clip at this index of the clip list at the state's phase.
    Clip {
        /// Index in the clip list given to [`compile`].
        clip: usize,
    },
    /// A 1D blend by the float parameter `param` over `count` points of
    /// [`CompiledGraph::points`] from `first`.
    Blend1d {
        /// Index of the float parameter.
        param: usize,
        /// The first point.
        first: usize,
        /// How many points (one or more).
        count: usize,
    },
}

/// A state after compiling.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct State {
    pub(crate) name: String,
    pub(crate) speed: f32,
    pub(crate) looping: bool,
}

/// A condition after compiling: the parameter by index.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Check {
    pub(crate) param: usize,
    pub(crate) test: Test,
}

/// A transition after compiling: states by index, its conditions a range of `checks`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Transition {
    pub(crate) from: usize,
    pub(crate) to: usize,
    pub(crate) first: usize,
    pub(crate) count: usize,
    pub(crate) exit_time: Option<f32>,
    pub(crate) fade: f32,
}

/// A checked graph with every name resolved; evaluation reads only indices.
#[derive(Clone, Debug, PartialEq)]
pub struct CompiledGraph {
    pub(crate) params: Vec<(String, ParamValue)>,
    pub(crate) states: Vec<State>,
    pub(crate) ops: Vec<Op>,
    pub(crate) points: Vec<(f32, usize)>,
    pub(crate) transitions: Vec<Transition>,
    pub(crate) checks: Vec<Check>,
    pub(crate) clips: usize,
}

impl CompiledGraph {
    /// The operation of each state, in state order.
    #[must_use]
    pub fn ops(&self) -> &[Op] {
        &self.ops
    }

    /// The points of every 1D blend: (parameter value, clip index).
    #[must_use]
    pub fn points(&self) -> &[(f32, usize)] {
        &self.points
    }

    /// The index of the state called `name`.
    #[must_use]
    pub fn state_of(&self, name: &str) -> Option<usize> {
        self.states.iter().position(|s| s.name == name)
    }

    /// The name of state `state`.
    #[must_use]
    pub fn state_name(&self, state: usize) -> Option<&str> {
        self.states.get(state).map(|s| s.name.as_str())
    }

    /// The number of states.
    #[must_use]
    pub fn state_count(&self) -> usize {
        self.states.len()
    }

    /// The index of the parameter called `name`.
    #[must_use]
    pub fn param(&self, name: &str) -> Option<usize> {
        self.params.iter().position(|p| p.0 == name)
    }

    /// The number of transitions.
    #[must_use]
    pub fn transition_count(&self) -> usize {
        self.transitions.len()
    }

    /// The number of clips the graph was compiled against.
    #[must_use]
    pub fn clip_count(&self) -> usize {
        self.clips
    }
}

fn bad(path: impl Into<String>, reason: impl Into<String>) -> AtlasError {
    err!(BAD_GRAPH, path = path.into(), reason = reason.into())
}

/// Whether `value` is finite and zero or more.
fn non_negative(value: f32) -> bool {
    value.is_finite() && value >= 0.0
}

/// The kind of a parameter as the document names it.
fn kind(value: ParamValue) -> &'static str {
    match value {
        ParamValue::Float(_) => "float",
        ParamValue::Bool(_) => "bool",
        ParamValue::Trigger => "trigger",
    }
}

/// The kind of parameter a test needs.
fn kind_of_test(test: Test) -> &'static str {
    match test {
        Test::Float(..) => "float",
        Test::Bool(_) => "bool",
        Test::Trigger => "trigger",
    }
}

/// Compiles `desc` against the clips named `clips` (the model's clip names, in the order the
/// clips will be given to [`evaluate`](crate::evaluate)).
///
/// # Errors
/// `ATL-ANIM-0010` with the path of the first problem: no state; a name empty or declared twice;
/// a parameter, state or clip that is not declared; a condition or a 1D blend on a parameter of
/// another kind; a number that is not finite; a negative speed, fade or exit time; blend points
/// missing or not strictly increasing.
pub fn compile(desc: &GraphDesc, clips: &[&str]) -> Result<CompiledGraph> {
    if desc.states.is_empty() {
        return Err(bad("states", "a graph has at least one state"));
    }
    let mut params: Vec<(String, ParamValue)> = Vec::with_capacity(desc.parameters.len());
    for (i, p) in desc.parameters.iter().enumerate() {
        if p.name.is_empty() {
            return Err(bad(format!("parameters[{i}].name"), "the name is empty"));
        }
        if params.iter().any(|q| q.0 == p.name) {
            let reason = format!("a second parameter is named `{}`", p.name);
            return Err(bad(format!("parameters[{i}]"), reason));
        }
        if let ParamValue::Float(v) = p.default {
            if !v.is_finite() {
                let reason = format!("the default {v} is not finite");
                return Err(bad(format!("parameters[{i}].default"), reason));
            }
        }
        params.push((p.name.clone(), p.default));
    }
    let mut graph = CompiledGraph {
        params,
        states: Vec::with_capacity(desc.states.len()),
        ops: Vec::with_capacity(desc.states.len()),
        points: Vec::new(),
        transitions: Vec::with_capacity(desc.transitions.len()),
        checks: Vec::new(),
        clips: clips.len(),
    };
    for (i, s) in desc.states.iter().enumerate() {
        add_state(&mut graph, i, s, clips)?;
    }
    for (i, t) in desc.transitions.iter().enumerate() {
        add_transition(&mut graph, i, t)?;
    }
    Ok(graph)
}

/// The index of the clip `name`, or the error at `path`.
fn clip_index(clips: &[&str], name: &str, path: String) -> Result<usize> {
    clips.iter().position(|c| *c == name).ok_or_else(|| {
        let known = clips.join(", ");
        bad(path, format!("no clip `{name}`; the clips are: {known}"))
    })
}

/// The index of the parameter `name` of kind `want`, or the error at `path`.
fn param_index(graph: &CompiledGraph, name: &str, want: &str, path: String) -> Result<usize> {
    let Some(index) = graph.param(name) else {
        return Err(bad(path, format!("no parameter `{name}`")));
    };
    let have = graph.params.get(index).map_or("", |p| kind(p.1));
    if have != want {
        let reason = format!("`{name}` is a {have} parameter, not a {want}");
        return Err(bad(path, reason));
    }
    Ok(index)
}

fn add_state(graph: &mut CompiledGraph, i: usize, s: &StateDesc, clips: &[&str]) -> Result<()> {
    if s.name.is_empty() {
        return Err(bad(format!("states[{i}].name"), "the name is empty"));
    }
    let at = format!("states[{}]", s.name);
    if graph.state_of(&s.name).is_some() {
        return Err(bad(at, "a second state has this name"));
    }
    if !non_negative(s.speed) {
        let reason = format!(
            "the speed {} is not a finite number of zero or more",
            s.speed
        );
        return Err(bad(format!("{at}.speed"), reason));
    }
    let op = match &s.motion {
        Motion::Clip(name) => Op::Clip {
            clip: clip_index(clips, name, format!("{at}.clip"))?,
        },
        Motion::Blend1d { param, points } => {
            let param = param_index(graph, param, "float", format!("{at}.blend.by"))?;
            if points.is_empty() {
                return Err(bad(
                    format!("{at}.blend.points"),
                    "a blend has a point at least",
                ));
            }
            let first = graph.points.len();
            let mut previous = f32::NEG_INFINITY;
            for (k, p) in points.iter().enumerate() {
                if !(p.at.is_finite() && p.at > previous) {
                    let reason = format!(
                        "the point at {} is not finite or does not come after the one before",
                        p.at
                    );
                    return Err(bad(format!("{at}.blend.points[{k}].at"), reason));
                }
                previous = p.at;
                let clip = clip_index(clips, &p.clip, format!("{at}.blend.points[{k}].clip"))?;
                graph.points.push((p.at, clip));
            }
            Op::Blend1d {
                param,
                first,
                count: points.len(),
            }
        }
    };
    graph.ops.push(op);
    graph.states.push(State {
        name: s.name.clone(),
        speed: s.speed,
        looping: s.looping,
    });
    Ok(())
}

fn add_check(graph: &mut CompiledGraph, at: &str, c: &Condition) -> Result<()> {
    let want = kind_of_test(c.test);
    let Some(param) = graph.param(&c.param) else {
        return Err(bad(
            format!("{at}.param"),
            format!("no parameter `{}`", c.param),
        ));
    };
    let have = graph.params.get(param).map_or("", |p| kind(p.1));
    if have != want {
        let reason = format!(
            "`{}` is a {have} parameter; the condition tests a {want}",
            c.param
        );
        return Err(bad(at.to_owned(), reason));
    }
    if let Test::Float(_, v) = c.test {
        if !v.is_finite() {
            return Err(bad(format!("{at}.value"), format!("{v} is not finite")));
        }
    }
    graph.checks.push(Check {
        param,
        test: c.test,
    });
    Ok(())
}

fn add_transition(graph: &mut CompiledGraph, i: usize, t: &TransitionDesc) -> Result<()> {
    let at = format!("transitions[{i}]");
    let state = |name: &str, field: &str| {
        graph
            .state_of(name)
            .ok_or_else(|| bad(format!("{at}.{field}"), format!("no state `{name}`")))
    };
    let from = state(&t.from, "from")?;
    let to = state(&t.to, "to")?;
    if let Some(exit) = t.exit_time {
        if !non_negative(exit) {
            let reason = format!("the exit time {exit} is not a finite number of zero or more");
            return Err(bad(format!("{at}.exit_time"), reason));
        }
    }
    if !non_negative(t.fade) {
        let reason = format!("the fade {} is not a finite number of zero or more", t.fade);
        return Err(bad(format!("{at}.fade"), reason));
    }
    let first = graph.checks.len();
    for (j, c) in t.conditions.iter().enumerate() {
        add_check(graph, &format!("{at}.when[{j}]"), c)?;
    }
    graph.transitions.push(Transition {
        from,
        to,
        first,
        count: t.conditions.len(),
        exit_time: t.exit_time,
        fade: t.fade,
    });
    Ok(())
}

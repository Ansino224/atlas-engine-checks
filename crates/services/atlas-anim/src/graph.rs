//! The animation graph document (AN-6): parameters, states and transitions by name, as a file
//! declares them. [`compile`](crate::compile) checks it and resolves every name once; nothing
//! here is read in a tick.
//!
//! The text form is the `anim_graph` `.atl` document, read by `atlas-import`
//! (`anim_graph_of`); this crate only holds the data, so it stays free of the document format.

/// The kind and default value of a parameter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ParamValue {
    /// A number (a speed, a direction).
    Float(f32),
    /// A flag (grounded).
    Bool(bool),
    /// A one-tick event (jump): set by a script, consumed by the transition it fires and
    /// dropped at the end of the tick otherwise.
    Trigger,
}

/// One parameter the game writes.
#[derive(Clone, Debug, PartialEq)]
pub struct ParamDesc {
    /// The name scripts and conditions use.
    pub name: String,
    /// Its kind and the value it starts with.
    pub default: ParamValue,
}

/// One point of a 1D blend: the clip that plays alone when the parameter is `at`.
#[derive(Clone, Debug, PartialEq)]
pub struct BlendPoint {
    /// The parameter value of this point; points are strictly increasing.
    pub at: f32,
    /// The clip, by the model's name for it.
    pub clip: String,
}

/// What a state plays.
#[derive(Clone, Debug, PartialEq)]
pub enum Motion {
    /// One clip, by the model's name for it.
    Clip(String),
    /// A 1D blend: the two points around the float parameter `param` mix by where it lies
    /// between them; below the first point or above the last, that point plays alone.
    Blend1d {
        /// The float parameter that picks the mix.
        param: String,
        /// The points, strictly increasing in `at`.
        points: Vec<BlendPoint>,
    },
}

/// One state.
#[derive(Clone, Debug, PartialEq)]
pub struct StateDesc {
    /// Its name, unique in the graph.
    pub name: String,
    /// What it plays.
    pub motion: Motion,
    /// Playback speed (1 is the clips' own speed; finite, zero or more).
    pub speed: f32,
    /// Whether it starts again at its end (otherwise it holds its last pose).
    pub looping: bool,
}

/// How a float condition compares the parameter with its value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compare {
    /// `<`
    Less,
    /// `<=`
    LessEq,
    /// `>`
    Greater,
    /// `>=`
    GreaterEq,
}

/// What a condition tests; its kind must be the parameter's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Test {
    /// A float parameter compared with a value.
    Float(Compare, f32),
    /// A bool parameter equal to the value.
    Bool(bool),
    /// A trigger that is set.
    Trigger,
}

/// One condition of a transition.
#[derive(Clone, Debug, PartialEq)]
pub struct Condition {
    /// The parameter, by name.
    pub param: String,
    /// The test.
    pub test: Test,
}

/// A transition: from one state to another when every condition holds (and the exit time has
/// passed, if it has one), cross-fading over `fade` seconds.
#[derive(Clone, Debug, PartialEq)]
pub struct TransitionDesc {
    /// The state it leaves.
    pub from: String,
    /// The state it enters.
    pub to: String,
    /// Every one must hold; none means the transition only waits for its exit time.
    pub conditions: Vec<Condition>,
    /// How much of the state must have played first, in lengths of the state (1 is once
    /// through); `None` fires at any time.
    pub exit_time: Option<f32>,
    /// The cross-fade in seconds (zero switches at once).
    pub fade: f32,
}

/// A whole graph. The first state is where it starts; among the transitions that can fire in a
/// tick, the first in this list does.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GraphDesc {
    /// The parameters.
    pub parameters: Vec<ParamDesc>,
    /// The states; the first is the start.
    pub states: Vec<StateDesc>,
    /// The transitions, in priority order.
    pub transitions: Vec<TransitionDesc>,
}

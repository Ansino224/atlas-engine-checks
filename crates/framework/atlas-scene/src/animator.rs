//! The animation component of a scene as data (AN-4): [`Animator`] plays a clip of a skinned
//! model at the fixed tick (`atlas-runtime`, feature `anim`); the Studio edits it.
//!
//! ```text
//! { id: "ent_hero1", transform: { position: [0.0, 0.0, 0.0] },
//!   Animator: { skeleton: "models/hero.glb", clip: "Walk", speed: 1.0, time: 0.0,
//!               playing: true, looping: true, pose_hash: 0 } }
//! ```

/// Plays the clip `clip` of the model at `skeleton` (a project path; its first skin is the
/// skeleton): while `playing`, `time` moves by `speed` seconds per second of simulation, and
/// wraps at the clip's end when `looping` (it stops at either end otherwise). `pose_hash` is
/// written by the run every tick: the hash of the pose sampled at `time` (read only).
///
/// With `graph` set (AN-6r), the animator plays that `anim_graph` document instead of `clip`:
/// its states name clips of the same model, scripts set its parameters, `time` counts the graph
/// time played (`speed` times the step per tick while `playing`; a negative speed holds) and
/// `looping` is the graph's business.
#[derive(Clone, Debug, PartialEq)]
pub struct Animator {
    /// The project path of the model whose skin is the skeleton.
    pub skeleton: String,
    /// The name of one of the model's animations.
    pub clip: String,
    /// The project path of an `anim_graph` document to play instead of `clip`; empty for none.
    pub graph: String,
    /// Seconds of clip per second of simulation (negative plays backwards).
    pub speed: f64,
    /// The time in the clip, in seconds (`f64` like the tick's step, whatever `Real` is).
    pub time: f64,
    /// Whether `time` moves.
    pub playing: bool,
    /// Whether `time` wraps at the clip's end.
    pub looping: bool,
    /// The hash of the pose at `time` (`atlas_anim::pose_hash`), written by the run.
    pub pose_hash: u64,
}

impl Default for Animator {
    /// No model yet, playing forwards at normal speed and looping.
    fn default() -> Self {
        Self {
            skeleton: String::new(),
            clip: String::new(),
            graph: String::new(),
            speed: 1.0,
            time: 0.0,
            playing: true,
            looping: true,
            pose_hash: 0,
        }
    }
}
atlas_reflect::reflect!(Animator: Persisted {
    skeleton: String,
    clip: String,
    graph: String [default(String::new())],
    speed: f64 [range(-100.0, 100.0), step(0.05), default(1.0)],
    time: f64 [range(0.0, 1.0e6), step(0.01), unit("s")],
    playing: bool [default(true)],
    looping: bool [default(true)],
    pose_hash: u64
});

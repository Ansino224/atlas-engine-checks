//! The playback of a graph as a save keeps it (SV-3, save-games design 19.3): where the graph
//! plays and its cross-fade, read with [`GraphState::playback`] and put in place, checked, with
//! [`GraphState::set_playback`]; the parameters by name with [`Params::values`].

use atlas_core::{err, Result};
use atlas_math::Real;

use super::{Fade, GraphState, Params, Playing, Value};
use crate::compile::CompiledGraph;
use crate::errors::BAD_GRAPH;
use crate::graph::ParamValue;
use crate::pose::Pose;
use crate::root::RootMotion;

/// Where a graph plays: a state, how far into its length (0 to 1) and how many times it wrapped.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StateTime {
    /// The state, by its index in the graph.
    pub state: usize,
    /// How far into its length.
    pub phase: f32,
    /// How many times it wrapped.
    pub cycles: u32,
}

/// What a cross-fade comes from.
#[derive(Clone, Debug, PartialEq)]
pub enum FadeSource {
    /// A state that still plays.
    State(StateTime),
    /// The pose frozen when the fade began during another one, and the share of it that moved
    /// the entity by its root.
    Frozen {
        /// The frozen pose.
        pose: Pose,
        /// Its share of root motion, from 0 to 1.
        root_weight: Real,
    },
}

/// A cross-fade in progress.
#[derive(Clone, Debug, PartialEq)]
pub struct Fading {
    /// What it comes from.
    pub from: FadeSource,
    /// The seconds it has run.
    pub elapsed: f32,
    /// The seconds it lasts.
    pub duration: f32,
}

/// The playback of a graph as a save keeps it ([`GraphState::playback`]): the scratch poses and
/// the clip cursors are left out, because the next tick writes them again.
#[derive(Clone, Debug, PartialEq)]
pub struct Playback {
    /// The state playing (the one a fade goes to).
    pub current: StateTime,
    /// The cross-fade in progress.
    pub fade: Option<Fading>,
}

impl From<Playing> for StateTime {
    fn from(p: Playing) -> Self {
        Self {
            state: p.state,
            phase: p.phase,
            cycles: p.cycles,
        }
    }
}

impl GraphState {
    /// The playback now.
    #[must_use]
    pub fn playback(&self) -> Playback {
        Playback {
            current: self.current.into(),
            fade: self.fade.map(|fade| Fading {
                from: match fade.from {
                    Some(playing) => FadeSource::State(playing.into()),
                    None => FadeSource::Frozen {
                        pose: self.frozen.clone(),
                        root_weight: self.frozen_root.weight,
                    },
                },
                elapsed: fade.elapsed,
                duration: fade.duration,
            }),
        }
    }

    /// Puts `playback` in place: the next tick goes on from it as from the tick it was taken
    /// at. The states each drive the root as they did ([`GraphState::drive_root`] is the
    /// caller's).
    ///
    /// # Errors
    /// `ATL-ANIM-0010` for a playback that is not of `graph` and this skeleton: a state it does
    /// not have, a phase that is not finite, a fade whose time is not within its length, a root
    /// share outside 0 to 1, or a frozen pose of another size. Nothing changes then.
    pub fn set_playback(&mut self, graph: &CompiledGraph, playback: &Playback) -> Result<()> {
        let refuse = |reason: &str| err!(BAD_GRAPH, path = "playback", reason = reason);
        let playing = |time: StateTime| {
            if time.state >= graph.state_count() {
                return Err(refuse("it names a state the graph does not have"));
            }
            if !time.phase.is_finite() {
                return Err(refuse("a phase is not finite"));
            }
            Ok(Playing {
                state: time.state,
                phase: time.phase,
                cycles: time.cycles,
            })
        };
        let current = playing(playback.current)?;
        let mut frozen = None;
        let fade = match &playback.fade {
            None => None,
            Some(fading) => {
                let (elapsed, duration) = (fading.elapsed, fading.duration);
                if !(duration.is_finite() && duration > 0.0) {
                    return Err(refuse("a fade has no length"));
                }
                if !(elapsed >= 0.0 && elapsed < duration) {
                    return Err(refuse("a fade is not within its length"));
                }
                let from = match &fading.from {
                    FadeSource::State(time) => Some(playing(*time)?),
                    FadeSource::Frozen { pose, root_weight } => {
                        if pose.len() != self.frozen.len() {
                            return Err(refuse("the frozen pose is of another skeleton"));
                        }
                        if !(0.0..=1.0).contains(root_weight) {
                            return Err(refuse("the share of root motion is not within 0 and 1"));
                        }
                        frozen = Some((pose, *root_weight));
                        None
                    }
                };
                Some(Fade {
                    from,
                    elapsed,
                    duration,
                })
            }
        };
        if let Some((pose, weight)) = frozen {
            self.frozen.copy_from(pose);
            self.frozen_root = RootMotion {
                weight,
                ..RootMotion::default()
            };
        }
        self.current = current;
        self.fade = fade;
        Ok(())
    }
}

impl Params {
    /// The value of every float and bool parameter by name, in the order of the graph. Triggers
    /// live one tick and are left out.
    #[must_use]
    pub fn values<'g>(&self, graph: &'g CompiledGraph) -> Vec<(&'g str, ParamValue)> {
        graph
            .params
            .iter()
            .zip(&self.values)
            .filter_map(|((name, _), value)| match value {
                Value::Float(f) => Some((name.as_str(), ParamValue::Float(*f))),
                Value::Bool(b) => Some((name.as_str(), ParamValue::Bool(*b))),
                Value::Trigger(_) => None,
            })
            .collect()
    }
}

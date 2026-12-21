//! The follow rig: a camera that stands at an offset from a point that trails its target with
//! damping, so a sudden move of the target is followed smoothly while a turn of the offset (an
//! orbit) applies at once.

use atlas_core::{err, Result};
use atlas_math::{det, Real, Vec3};

use crate::errors::NOT_FINITE;
use crate::lens::{CameraState, Lens};

/// Moves `current` towards `goal` as a decay with half-life `half_life` seconds over `dt`
/// seconds: after one half-life half the distance is left. Two steps of `dt / 2` give the same
/// place as one of `dt` (up to rounding), so the motion does not depend on the tick rate. A
/// half-life of 0 or less is rigid (the goal at once). It uses the deterministic `exp` of
/// `atlas-math`, so the result is the same bits on every machine.
#[must_use]
pub fn damp(current: Vec3, goal: Vec3, half_life: Real, dt: Real) -> Vec3 {
    if half_life <= 0.0 {
        return goal;
    }
    let left = det::exp(-std::f64::consts::LN_2 * widen(dt) / widen(half_life)) as Real;
    goal + (current - goal) * left
}

/// A `Real` as the `f64` of `det::exp`: the value itself in an f64 build, widened (exactly) in an
/// f32 one. Generic so the same line builds in both precisions.
fn widen<T: Into<f64>>(value: T) -> f64 {
    value.into()
}

/// How a camera follows its target.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Follow {
    /// Where the camera stands, relative to the target (world axes).
    pub offset: Vec3,
    /// Seconds for the followed point to cover half the way to the target (0: rigid). Only the
    /// target's moves are damped, never a change of `offset`.
    pub half_life: Real,
}

/// A follow rig and the point it follows now: the camera stands at that point plus the offset.
/// Damping the point and not the camera keeps an orbit (a turning offset) on its circle and
/// without delay (owner report 2026-12-11: the camera turned after the body).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FollowRig {
    follow: Follow,
    point: Option<Vec3>,
}

fn finite(v: Vec3) -> bool {
    v.is_finite()
}

impl FollowRig {
    /// A rig that has not placed its camera yet.
    #[must_use]
    pub fn new(follow: Follow) -> Self {
        Self {
            follow,
            point: None,
        }
    }

    /// How the rig follows.
    #[must_use]
    pub fn follow(&self) -> Follow {
        self.follow
    }

    /// Changes how the rig follows. A new offset applies at once: the camera stands at the
    /// followed point plus the new offset.
    pub fn set_follow(&mut self, follow: Follow) {
        self.follow = follow;
    }

    /// Where the camera is (`None` before the first step).
    #[must_use]
    pub fn position(&self) -> Option<Vec3> {
        self.point.map(|point| point + self.follow.offset)
    }

    /// One tick of `dt` seconds with the target at `target`: the followed point moves towards
    /// the target (the first step puts it there) and the camera's new position, the point plus
    /// the offset, is returned.
    ///
    /// # Errors
    /// `ATL-CAMERA-0002` when the target or `dt` is not finite; the rig keeps its position.
    pub fn step(&mut self, target: Vec3, dt: Real) -> Result<Vec3> {
        if !finite(target) {
            return Err(err!(NOT_FINITE, what = "target"));
        }
        if !dt.is_finite() {
            return Err(err!(NOT_FINITE, what = "dt"));
        }
        let next = match self.point {
            Some(current) => damp(current, target, self.follow.half_life, dt),
            None => target,
        };
        self.point = Some(next);
        Ok(next + self.follow.offset)
    }

    /// The camera of the rig looking at `target` with `lens` (at the target plus the offset
    /// before the first step).
    #[must_use]
    pub fn state(&self, target: Vec3, lens: Lens) -> CameraState {
        let position = self.position().unwrap_or(target + self.follow.offset);
        CameraState::looking_at(position, target, Vec3::Y, lens)
    }
}

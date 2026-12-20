//! The follow rig: a camera that stands at an offset from a target and moves towards it with
//! damping, so a sudden move of the target is followed smoothly.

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
    let left = det::exp(-std::f64::consts::LN_2 * dt / half_life);
    goal + (current - goal) * left
}

/// How a camera follows its target.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Follow {
    /// Where the camera stands, relative to the target (world axes).
    pub offset: Vec3,
    /// Seconds for the camera to cover half the way to where it should stand (0: rigid).
    pub half_life: Real,
}

/// A follow rig and where its camera is now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FollowRig {
    follow: Follow,
    position: Option<Vec3>,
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
            position: None,
        }
    }

    /// How the rig follows.
    #[must_use]
    pub fn follow(&self) -> Follow {
        self.follow
    }

    /// Changes how the rig follows; the camera stays where it is and moves towards the new goal
    /// from the next step.
    pub fn set_follow(&mut self, follow: Follow) {
        self.follow = follow;
    }

    /// Where the camera is (`None` before the first step).
    #[must_use]
    pub fn position(&self) -> Option<Vec3> {
        self.position
    }

    /// One tick of `dt` seconds with the target at `target`: the camera moves towards
    /// `target + offset` (the first step puts it there) and the new position is returned.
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
        let goal = target + self.follow.offset;
        let next = match self.position {
            Some(current) => damp(current, goal, self.follow.half_life, dt),
            None => goal,
        };
        self.position = Some(next);
        Ok(next)
    }

    /// The camera of the rig looking at `target` with `lens` (at the goal before the first
    /// step).
    #[must_use]
    pub fn state(&self, target: Vec3, lens: Lens) -> CameraState {
        let position = self.position.unwrap_or(target + self.follow.offset);
        CameraState::looking_at(position, target, Vec3::Y, lens)
    }
}

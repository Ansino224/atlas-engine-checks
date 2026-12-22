//! Root motion (AN-7): how far a clip moves and turns its root bone, as a change of place for
//! the character that plays it, and the clip's pose without it.
//!
//! The root is the skeleton's first bone (parents first, so it has no parent). Its **planar
//! frame** at a time is its horizontal translation (x, z) and its yaw: the part of its rotation
//! about `y`, which needs square roots only. [`carried`] is the place an entity takes, from the
//! place it had at the start of the clip, so that the root stands where the clip puts it; the
//! motion between two times is the difference of two such places, and a whole loop is the one
//! at the clip's end, so the deltas of any steps add up to the clip's displacement and a wrap
//! is a step like any other. Height, pitch and roll stay in the pose ([`root_in_place`]).
//!
//! The places are `Real`, because they move an entity in the world; the keys stay `f32`.

use atlas_core::{err, Result};
use atlas_math::{Quat, Real, Vec3};

use crate::clip::Clip;
use crate::errors::{BAD_TIME, POSE_SIZE};
use crate::pose::Pose;
use crate::sample::root_of;

/// A key as the engine's scalar. Generic, because where `Real` is `f32` a plain conversion says
/// nothing and is refused by the lints.
fn wide<T: From<f32>>(v: f32) -> T {
    T::from(v)
}

/// The key nearest to a scalar of either precision.
fn single(v: impl Into<f64>) -> f32 {
    v.into() as f32
}

/// The change of place a tick of animation asks of the entity, in the entity's own frame at the
/// start of the tick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RootMotion {
    /// The way it goes, horizontal (`y` is 0), in metres.
    pub dt_pos: Vec3,
    /// The turn about `y`.
    pub dt_rot: Quat,
    /// The share of the pose that moves the entity, from 0 (none) to 1: below 1 under a
    /// cross-fade with a state that does not, whose part of `dt_pos` and `dt_rot` is no motion.
    pub weight: Real,
}

impl RootMotion {
    /// This motion mixed with `other`, which takes part by `w` (0 to 1): the places linearly,
    /// the turns by a normalised lerp.
    pub(crate) fn mix(self, other: Self, w: f32) -> Self {
        let w: Real = wide(w);
        let turn = self.dt_rot * (1.0 - w) + other.dt_rot * w;
        Self {
            dt_pos: self.dt_pos * (1.0 - w) + other.dt_pos * w,
            dt_rot: unit(turn),
            weight: self.weight * (1.0 - w) + other.weight * w,
        }
    }
}

/// A place on the ground plane: `position.y` is 0 and `rotation` turns about `y` only.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Planar {
    position: Vec3,
    rotation: Quat,
}

impl Planar {
    const START: Self = Self {
        position: Vec3::ZERO,
        rotation: Quat::IDENTITY,
    }; // fixed: the identity

    /// `next`, given in this frame.
    fn then(self, next: Self) -> Self {
        Self {
            position: self.position + self.rotation * next.position,
            rotation: unit(self.rotation * next.rotation),
        }
    }

    fn inverse(self) -> Self {
        let rotation = self.rotation.conjugate();
        Self {
            position: -(rotation * self.position),
            rotation,
        }
    }

    /// `n` times this one after another (its inverse for a negative `n`), by squaring.
    fn times(self, n: i64) -> Self {
        let mut left = n.unsigned_abs();
        let mut square = if n < 0 { self.inverse() } else { self };
        let mut out = Self::START;
        while left > 0 {
            if left & 1 == 1 {
                out = out.then(square);
            }
            square = square.then(square);
            left >>= 1;
        }
        out
    }
}

/// `q` at unit length and with `w` not negative (the same turn has one spelling, so turns mix
/// along the shortest arc); the identity when it has no length.
fn unit(q: Quat) -> Quat {
    let length = q.length();
    if length > 0.0 {
        q * (if q.w < 0.0 { -1.0 } else { 1.0 } / length)
    } else {
        Quat::IDENTITY
    }
}

/// The planar frame of the root of `clip` at `time`.
fn frame(clip: &Clip, time: f32) -> Planar {
    let root = root_of(clip, time);
    let [x, _, z] = root.translation;
    let [_, y, _, w] = root.rotation;
    Planar {
        position: Vec3::new(wide(x), 0.0, wide(z)),
        rotation: unit(Quat::from_xyzw(0.0, wide(y), 0.0, wide(w))),
    }
}

/// The place of the entity at `time`, from its place at the start of `clip`.
fn carried(clip: &Clip, time: f32) -> Planar {
    let (start, now) = (frame(clip, 0.0), frame(clip, time));
    if now == start {
        return Planar::START;
    }
    now.then(start.inverse())
}

fn check(time: f32) -> Result<()> {
    if time.is_finite() {
        Ok(())
    } else {
        Err(err!(BAD_TIME, time = time))
    }
}

/// How `clip` moves the entity that plays it from the time `from` to the time `to` (seconds in
/// the clip), having gone past its end `cycles` times on the way (negative: past its start,
/// backwards).
///
/// # Errors
/// `ATL-ANIM-0005` for a time that is not finite.
pub fn root_motion(clip: &Clip, from: f32, to: f32, cycles: i64) -> Result<RootMotion> {
    check(from)?;
    check(to)?;
    let loops = if cycles == 0 {
        Planar::START
    } else {
        carried(clip, clip.duration()).times(cycles)
    };
    let step = carried(clip, from)
        .inverse()
        .then(loops)
        .then(carried(clip, to));
    Ok(RootMotion {
        dt_pos: step.position,
        dt_rot: step.rotation,
        weight: 1.0,
    })
}

/// Takes the root motion of `clip` out of `pose`, its pose at `time`: the root goes back to the
/// place and the yaw it has at the start of the clip and keeps its height, pitch and roll. An
/// entity moved by [`root_motion`] and drawn with this pose shows the clip's own pose.
///
/// # Errors
/// `ATL-ANIM-0004` for a pose of another size, `ATL-ANIM-0005` for a time that is not finite.
pub fn root_in_place(clip: &Clip, time: f32, pose: &mut Pose) -> Result<()> {
    check(time)?;
    if pose.len() != clip.bone_count() {
        return Err(err!(
            POSE_SIZE,
            got = pose.len(),
            expected = clip.bone_count()
        ));
    }
    let moved = carried(clip, time);
    let Some(mut root) = pose.bone(0) else {
        return Ok(());
    };
    if moved == Planar::START {
        return Ok(());
    }
    let back = moved.inverse();
    let [x, _, z] = root.translation;
    let place = back.position + back.rotation * Vec3::new(wide(x), 0.0, wide(z));
    root.translation[0] = single(place.x);
    root.translation[2] = single(place.z);
    let turned = back.rotation * Quat::from_array(root.rotation.map(wide));
    root.rotation = turned.to_array().map(single);
    pose.set_bone(0, root);
    Ok(())
}

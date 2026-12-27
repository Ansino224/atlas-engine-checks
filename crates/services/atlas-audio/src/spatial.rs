//! 3D sound v0 (audio-system section 7, the panning and distance part): a [`Listener`] with a
//! place and an orientation, emitters with a place, a minimum distance and a range.
//!
//! - **Distance**: [`attenuation`] is the inverse-distance curve `min / d`, shifted and scaled
//!   so it is 1 at the minimum distance and reaches 0 exactly at the range (a plain `min / d`
//!   cut at the range would jump to silence there and click).
//! - **Pan**: [`spatial_pan`] is the sideways part of the direction to the emitter in the
//!   listener's frame (the listener hears along its `-Z` with `+X` to its right): -1 is left,
//!   1 right, 0 ahead, behind or on the listener. Front and back sound the same in v0.
//! - **Gains**: [`pan_gains`] is the constant-power law `sqrt((1 -/+ pan) / 2)`, so the sum of
//!   the squared gains is 1 at every pan; a spatial voice is mixed to mono first.
//!
//! Only IEEE operations (no platform `sin` or `cos`), so a render is the same on every machine.

use atlas_math::{Quat, Real, Vec3};

/// Where the sound is heard from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Listener {
    /// Place in the world.
    pub position: Vec3,
    /// Orientation, listener to world: it hears along its `-Z`, `+X` is its right.
    pub rotation: Quat,
}

impl Default for Listener {
    /// At the origin, hearing along `-Z`.
    fn default() -> Self {
        Self {
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
        }
    }
}

/// Where a spatial voice sounds from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Emitter {
    /// Place in the world.
    pub position: Vec3,
    /// Distance within which the voice is at full gain (above 0).
    pub min_distance: Real,
    /// Distance where it fades to silence (above `min_distance`).
    pub range: Real,
}

/// The gain at `distance` of an emitter with `min_distance` and `range` (see the module
/// documentation): 1 up to `min_distance`, 0 from `range` on, the shifted inverse distance
/// between.
#[must_use]
pub fn attenuation(distance: Real, min_distance: Real, range: Real) -> f32 {
    if distance <= min_distance {
        return 1.0;
    }
    if distance >= range {
        return 0.0;
    }
    let floor = min_distance / range;
    ((min_distance / distance - floor) / (1.0 - floor)) as f32
}

/// The pan of a sound at `position` heard by `listener` (see the module documentation).
#[must_use]
pub fn spatial_pan(listener: &Listener, position: Vec3) -> f32 {
    let local = listener.rotation.inverse() * (position - listener.position);
    let length = local.length();
    if length <= Real::EPSILON {
        return 0.0;
    }
    (local.x / length).clamp(-1.0, 1.0) as f32
}

/// The left and right gains of a mono sound at `pan` (-1 left to 1 right), at constant power.
#[must_use]
pub fn pan_gains(pan: f32) -> (f32, f32) {
    let pan = pan.clamp(-1.0, 1.0);
    (((1.0 - pan) * 0.5).sqrt(), ((1.0 + pan) * 0.5).sqrt())
}

/// The left and right gains of a stereo sound at `pan`: the far channel is turned down, the
/// near one kept (balance).
#[must_use]
pub fn balance_gains(pan: f32) -> (f32, f32) {
    let pan = pan.clamp(-1.0, 1.0);
    ((1.0 - pan).min(1.0), (1.0 + pan).min(1.0))
}

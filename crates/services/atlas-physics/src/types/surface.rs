//! What the surface of a collider does to what touches it beyond friction (PH-14): a one-way
//! collider holds from one side only, and a surface that moves carries what rests on it.

use atlas_core::{err, Result};
use atlas_math::{Real, Vec3};

use crate::errors::INVALID_VALUE;

/// Makes a collider hold from one side only (a platform jumped through from below): it stops
/// what meets it on the side `direction` points to and lets through what comes another way.
///
/// What is inside it is let through too, until it is out on that side: nothing is pushed out of
/// a one-way collider it entered from below, and what has landed is held however hard it is
/// pressed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OneWay {
    /// The way out of the side that holds, in the collider frame (any length; up by default).
    pub direction: Vec3,
    /// How far (radians, below a right angle) the surface met may lean from `direction` and
    /// still hold (45 degrees).
    pub angle: Real,
}

impl Default for OneWay {
    fn default() -> Self {
        Self {
            direction: Vec3::Y,
            angle: std::f64::consts::FRAC_PI_4 as Real,
        }
    }
}

impl OneWay {
    pub(super) fn validate(&self) -> Result<()> {
        let long = self.direction.length_squared();
        if !long.is_finite() || long <= Real::MIN_POSITIVE {
            return Err(err!(INVALID_VALUE, what = "one-way direction"));
        }
        let angle: f64 = wide(self.angle);
        if !(0.0..std::f64::consts::FRAC_PI_2).contains(&angle) {
            return Err(err!(INVALID_VALUE, what = "one-way angle"));
        }
        Ok(())
    }
}

/// A `Real` of either precision as an `f64` (widening `f32` is exact).
fn wide<T: Into<f64>>(value: T) -> f64 {
    value.into()
}

/// How a query meets the one-way colliders ([`OneWay`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum OneWayQuery {
    /// As solid from every side (the default).
    #[default]
    Solid,
    /// As a body does: only from the side that holds. A shape that starts inside one by more
    /// than `margin` (m), beyond how far the collider came towards it in the last step, goes
    /// through; a ray that starts inside always does.
    Sided {
        /// How deep a shape may start inside and still be held (m).
        margin: Real,
    },
    /// They are not there.
    Ignored,
}

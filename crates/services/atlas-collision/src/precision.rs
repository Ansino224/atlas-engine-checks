//! `Real` widened to `f64` in either precision, for the settings and the deterministic sine.
//!
//! With the default f64 `Real` this is the identity; with `precision-f32` it widens exactly.
//! A plain `f64::from` would be a useless conversion in f64 and a cast a lossless-cast lint in
//! f32, so the precision picks the implementation.

use atlas_math::Real;

/// A scalar of either precision, widened exactly to `f64`.
trait Widen {
    fn widen(self) -> f64;
}

impl Widen for f32 {
    fn widen(self) -> f64 {
        f64::from(self)
    }
}

impl Widen for f64 {
    fn widen(self) -> f64 {
        self
    }
}

/// `x` as an `f64`, exactly.
pub(crate) fn wide(x: Real) -> f64 {
    x.widen()
}

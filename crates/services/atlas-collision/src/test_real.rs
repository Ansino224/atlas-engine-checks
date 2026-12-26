//! Test helpers that read the same in either precision of `Real` (L-physics-06).

use atlas_math::Real;

/// `x` as a `Real`: exact for the small integers and f64 values the tests use in f64, the
/// nearest f32 with `precision-f32`.
pub(crate) fn real(x: impl Into<f64>) -> Real {
    let wide: f64 = x.into();
    wide as Real
}

/// A test tolerance (or a small offset that must survive rounding): `x` itself in f64, so the
/// f64 tests are unchanged; at least `1e-4` with `precision-f32`, a few rounding steps of the
/// values up to a thousand the tests use.
pub(crate) fn tol(x: f64) -> Real {
    if Real::MANTISSA_DIGITS > f32::MANTISSA_DIGITS {
        x as Real
    } else {
        x.max(1e-4) as Real
    }
}

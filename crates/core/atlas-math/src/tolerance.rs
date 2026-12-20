//! Approximate equality with explicit, symmetric tolerances.
//!
//! Godot compares with one global absolute epsilon and a relative test that looks only at the
//! left operand, so `eq(a, b)` can differ from `eq(b, a)` and the tolerance means nothing at
//! large coordinates or in a double-precision build. Here a tolerance is a value (`Tol`) with an
//! absolute and a relative part derived from the precision of [`Real`], the test is symmetric,
//! and an epsilon never hides inside an algorithm.

use crate::Real;

/// A tolerance: two values are equal when their distance is at most `abs`, or at most `rel`
/// times the larger magnitude (whichever is bigger).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tol {
    /// Absolute slack, for values near zero.
    pub abs: Real,
    /// Relative slack, as a fraction of the larger magnitude.
    pub rel: Real,
}

impl Tol {
    /// A few units in the last place and no absolute slack: for tests of the math itself.
    pub const STRICT: Self = Self {
        abs: 0.0,
        rel: 4.0 * Real::EPSILON,
    };

    /// For checks of unit quantities (a length that should be one, a dot product that should
    /// be zero): about 16 rounding steps on both parts.
    pub const UNIT: Self = Self {
        abs: 16.0 * Real::EPSILON,
        rel: 16.0 * Real::EPSILON,
    };

    /// For geometry at a characteristic size `scale` (the extent of the query or the scene):
    /// the absolute slack grows with the scale, the relative part stays at 16 rounding steps.
    #[must_use]
    pub fn geom(scale: Real) -> Self {
        Self {
            abs: 64.0 * Real::EPSILON * scale.abs(),
            rel: 16.0 * Real::EPSILON,
        }
    }
}

impl Default for Tol {
    fn default() -> Self {
        Self::UNIT
    }
}

/// Returns whether `a` and `b` are equal within `tol`. Symmetric; a value equals itself
/// (infinities included); NaN equals nothing; an infinity equals only the same infinity.
#[must_use]
pub fn approx_eq(a: Real, b: Real, tol: Tol) -> bool {
    if a == b {
        return true;
    }
    if !a.is_finite() || !b.is_finite() {
        return false;
    }
    (a - b).abs() <= tol.abs.max(tol.rel * a.abs().max(b.abs()))
}

/// The floats of one precision in a single increasing order, as integers: adjacent floats
/// differ by one and `-0.0` and `+0.0` coincide.
fn ordered(x: Real) -> i128 {
    #[cfg(not(feature = "precision-f32"))]
    let (bits, min) = (
        i128::from(i64::from_ne_bytes(x.to_bits().to_ne_bytes())),
        i128::from(i64::MIN),
    );
    #[cfg(feature = "precision-f32")]
    let (bits, min) = (
        i128::from(i32::from_ne_bytes(x.to_bits().to_ne_bytes())),
        i128::from(i32::MIN),
    );
    if bits < 0 {
        min - bits
    } else {
        bits
    }
}

/// Returns how many representable floats lie between `a` and `b` (0 when equal, 1 for neighbours),
/// or `None` if either is NaN. Symmetric.
#[must_use]
pub fn ulps_between(a: Real, b: Real) -> Option<u64> {
    if a.is_nan() || b.is_nan() {
        return None;
    }
    u64::try_from((ordered(a) - ordered(b)).unsigned_abs()).ok()
}

/// Asserts two [`Real`] values are approximately equal (default tolerance [`Tol::UNIT`]); the
/// failure message shows both values, the tolerance, their bit patterns and their distance in
/// units in the last place.
#[macro_export]
macro_rules! assert_approx {
    ($a:expr, $b:expr) => {
        $crate::assert_approx!($a, $b, $crate::Tol::UNIT)
    };
    ($a:expr, $b:expr, $tol:expr) => {{
        let (a, b, tol): ($crate::Real, $crate::Real, $crate::Tol) = ($a, $b, $tol);
        assert!(
            $crate::approx_eq(a, b, tol),
            "{a:?} is not approximately {b:?} (tolerance {tol:?}): bits {:#x} and {:#x}, {:?} ulps apart",
            a.to_bits(),
            b.to_bits(),
            $crate::ulps_between(a, b)
        );
    }};
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::{approx_eq, ulps_between, Tol};
    use crate::Real;

    fn next_up(x: Real) -> Real {
        Real::from_bits(x.to_bits() + 1)
    }

    proptest! {
        #[test]
        fn equality_is_symmetric(a in -1.0e6..1.0e6_f64, b in -1.0e6..1.0e6_f64, scale in 0.001..1.0e3_f64) {
            let (a, b) = (a as Real, b as Real);
            for tol in [Tol::STRICT, Tol::UNIT, Tol::geom(scale as Real)] {
                prop_assert_eq!(approx_eq(a, b, tol), approx_eq(b, a, tol));
            }
        }

        #[test]
        fn a_value_equals_itself(a in -1.0e30..1.0e30_f64) {
            prop_assert!(approx_eq(a as Real, a as Real, Tol::STRICT));
        }

        #[test]
        fn ulps_are_symmetric_and_zero_for_equal_values(a in -1.0e6..1.0e6_f64, b in -1.0e6..1.0e6_f64) {
            let (a, b) = (a as Real, b as Real);
            prop_assert_eq!(ulps_between(a, b), ulps_between(b, a));
            prop_assert_eq!(ulps_between(a, a), Some(0));
        }
    }

    #[test]
    fn nan_is_never_equal_and_infinities_only_to_themselves() {
        let tol = Tol::geom(1.0);
        assert!(!approx_eq(Real::NAN, Real::NAN, tol));
        assert!(!approx_eq(Real::NAN, 1.0, tol));
        assert!(approx_eq(Real::INFINITY, Real::INFINITY, tol));
        assert!(!approx_eq(Real::INFINITY, Real::NEG_INFINITY, tol));
        assert!(!approx_eq(Real::INFINITY, Real::MAX, tol));
    }

    #[test]
    fn the_relative_part_scales_with_the_magnitude() {
        let tol = Tol {
            abs: 0.0,
            rel: 1.0e-3,
        };
        let big: Real = 1.0e6;
        assert!(approx_eq(big, big * 1.0004, tol));
        assert!(!approx_eq(big, big * 1.002, tol));
        let small: Real = 1.0e-3;
        assert!(approx_eq(small, small * 1.0004, tol));
        assert!(!approx_eq(small, small * 1.002, tol));
    }

    #[test]
    fn the_absolute_part_decides_near_zero() {
        let tol = Tol {
            abs: 1.0e-6,
            rel: 0.0,
        };
        assert!(approx_eq(0.0, 5.0e-7, tol));
        assert!(!approx_eq(0.0, 2.0e-6, tol));
        assert!(
            !approx_eq(0.0, Real::MIN_POSITIVE, Tol::STRICT),
            "strict has no absolute slack"
        );
        assert!(approx_eq(0.0, -0.0, Tol::STRICT));
    }

    #[test]
    fn presets_are_ordered_and_derive_from_the_precision() {
        // black_box: these are compile-time constants, the point is the relation between them.
        let (strict, unit) = (
            std::hint::black_box(Tol::STRICT),
            std::hint::black_box(Tol::UNIT),
        );
        assert!(strict.rel < unit.rel);
        assert!(strict.abs <= unit.abs);
        assert!(
            unit.rel > Real::EPSILON,
            "never tighter than one rounding step"
        );
        assert!(
            Tol::geom(1000.0).abs > Tol::geom(1.0).abs,
            "the absolute slack follows the scale"
        );
        assert_eq!(Tol::default(), Tol::UNIT);
    }

    #[test]
    fn adjacent_floats_are_one_ulp_apart_across_zero_too() {
        let one: Real = 1.0;
        assert_eq!(ulps_between(one, next_up(one)), Some(1));
        assert_eq!(ulps_between(-0.0, 0.0), Some(0));
        let tiny = Real::from_bits(1); // smallest subnormal
        assert_eq!(ulps_between(-tiny, tiny), Some(2));
        assert_eq!(ulps_between(Real::NAN, 1.0), None);
        assert_eq!(ulps_between(1.0, Real::NAN), None);
    }

    #[test]
    fn assert_approx_passes_when_close_and_reports_bits_when_far() {
        crate::assert_approx!(1.0, 1.0 + Real::EPSILON);
        crate::assert_approx!(100.0, 100.4, Tol { abs: 1.0, rel: 0.0 });
        let result = std::panic::catch_unwind(|| crate::assert_approx!(1.0, 2.0));
        let message = result
            .err()
            .and_then(|e| e.downcast_ref::<String>().cloned())
            .unwrap_or_default();
        assert!(
            message.contains("bits") && message.contains("ulps"),
            "{message}"
        );
    }
}

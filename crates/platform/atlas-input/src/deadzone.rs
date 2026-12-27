//! Dead zones: ignore the small values that analogue devices report at rest.
//!
//! A dead zone must not make the value jump when it ends, so the part above it is rescaled to
//! start from zero: `(|v| - dz) / (1 - dz)`. For two axes the zone is a circle, not a square,
//! otherwise a stick pushed slightly on both axes would be cut on each one separately and
//! diagonal motion would feel stiff.

/// Applies a dead zone `dz` (in `[0, 1)`) to one value: zero inside the zone, then rescaled so
/// that the output is continuous at the edge of the zone and reaches 1 where the input does.
/// Values beyond 1 keep growing on the same line (mouse motion is not limited to 1).
#[must_use]
pub fn linear(value: f64, dz: f64) -> f64 {
    let dz = dz.clamp(0.0, 0.999);
    let magnitude = value.abs();
    if magnitude <= dz {
        0.0
    } else {
        value.signum() * (magnitude - dz) / (1.0 - dz)
    }
}

/// Applies a circular dead zone to a two-axis value. The input is first limited to the unit
/// circle (a diagonal of a square pad reports about 1.41), then rescaled radially, so the
/// direction is preserved and the output length is 0 inside the zone and 1 at the rim.
#[must_use]
pub fn circular(x: f64, y: f64, dz: f64) -> (f64, f64) {
    let dz = dz.clamp(0.0, 0.999);
    let length = (x * x + y * y).sqrt();
    if length <= dz || length == 0.0 {
        return (0.0, 0.0);
    }
    let limited = length.min(1.0);
    let scale = (limited - dz) / (1.0 - dz) / length;
    (x * scale, y * scale)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::{circular, linear};

    #[test]
    fn the_zone_is_ignored_and_the_rest_is_rescaled_from_zero() {
        assert!((linear(0.1, 0.2)).abs() < f64::EPSILON);
        assert!(
            (linear(-0.2, 0.2)).abs() < f64::EPSILON,
            "the edge itself is inside"
        );
        assert!((linear(1.0, 0.2) - 1.0).abs() < 1e-12);
        assert!((linear(-1.0, 0.2) + 1.0).abs() < 1e-12);
        assert!((linear(0.6, 0.2) - 0.5).abs() < 1e-12);
        assert!(
            (linear(0.5, 0.0) - 0.5).abs() < f64::EPSILON,
            "no zone leaves the value alone"
        );
    }

    #[test]
    fn a_diagonal_is_limited_to_the_unit_circle_and_keeps_its_direction() {
        let (x, y) = circular(1.0, 1.0, 0.0);
        assert!(((x * x + y * y).sqrt() - 1.0).abs() < 1e-12);
        assert!((x - y).abs() < 1e-12);
        assert_eq!(circular(0.1, 0.1, 0.25), (0.0, 0.0));
        assert_eq!(circular(0.0, 0.0, 0.25), (0.0, 0.0));
    }

    proptest! {
        #[test]
        fn the_linear_zone_is_monotonic_odd_and_continuous(
            a in 0.0..2.0_f64, b in 0.0..2.0_f64, dz in 0.0..0.95_f64
        ) {
            let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
            prop_assert!(linear(lo, dz) <= linear(hi, dz) + 1e-12);
            prop_assert!((linear(-hi, dz) + linear(hi, dz)).abs() < 1e-12);
            // No jump at the edge of the zone: just above it the output is still tiny.
            prop_assert!(linear(dz + 1e-9, dz) < 1e-6);
        }

        #[test]
        fn the_circular_zone_keeps_direction_and_never_exceeds_one(
            x in -1.5..1.5_f64, y in -1.5..1.5_f64, dz in 0.0..0.95_f64
        ) {
            let (ox, oy) = circular(x, y, dz);
            prop_assert!((ox * ox + oy * oy).sqrt() <= 1.0 + 1e-12);
            // Same direction: cross product with the input vanishes, and no sign flip.
            prop_assert!((ox * y - oy * x).abs() < 1e-9);
            prop_assert!(ox * x >= -1e-12 && oy * y >= -1e-12);
        }

        #[test]
        fn the_circular_output_length_grows_with_the_input_length(
            angle in 0.0..std::f64::consts::TAU, l1 in 0.0..1.4_f64, l2 in 0.0..1.4_f64, dz in 0.0..0.9_f64
        ) {
            let (short, long) = if l1 <= l2 { (l1, l2) } else { (l2, l1) };
            let out = |l: f64| { let (x, y) = circular(l * angle.cos(), l * angle.sin(), dz); (x * x + y * y).sqrt() };
            prop_assert!(out(short) <= out(long) + 1e-9);
        }
    }
}

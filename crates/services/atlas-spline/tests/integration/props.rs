//! Property tests of the maths laws over random knots: the length matches dense sampling, a
//! distance turns into a point that far along, frames stay orthonormal, and the curve passes
//! through every knot.

use atlas_math::{Real, Vec3};
use atlas_spline::{Knot, KnotMode, Spline, SplineSettings};
use proptest::prelude::*;

use crate::{dense_length, tol, wide};

fn coord() -> impl Strategy<Value = Real> {
    (-50.0..50.0_f64).prop_map(|x| x as Real)
}

fn vector(range: f64) -> impl Strategy<Value = Vec3> {
    (-range..range, -range..range, -range..range)
        .prop_map(|(x, y, z)| Vec3::new(x as Real, y as Real, z as Real))
}

fn knot() -> impl Strategy<Value = Knot> {
    (
        (coord(), coord(), coord()),
        vector(10.0),
        vector(10.0),
        -180.0..180.0_f64,
        0..4_u8,
    )
        .prop_map(|((x, y, z), tangent_in, tangent_out, tilt, mode)| Knot {
            position: Vec3::new(x, y, z),
            tangent_in,
            tangent_out,
            tilt: tilt as Real,
            mode: match mode {
                0 => KnotMode::Auto,
                1 => KnotMode::Bezier,
                2 => KnotMode::Mirrored,
                _ => KnotMode::Linear,
            },
        })
}

fn spline() -> impl Strategy<Value = Spline> {
    (prop::collection::vec(knot(), 2..7), any::<bool>())
        .prop_filter_map("a spline of length zero", |(knots, closed)| {
            Spline::new(knots, closed, SplineSettings::default()).ok()
        })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn arc_length_matches_dense_sampling_for_any_knots(spline in spline()) {
        let dense = dense_length(&spline, 2048);
        let measured = wide(spline.length());
        let relative = (measured - dense).abs() / dense;
        prop_assert!(relative <= wide(tol(1e-6, 1e-4)), "{measured} against {dense}");
    }

    #[test]
    fn a_distance_lands_that_far_along(spline in spline(), at in 0.0..1.0_f64, step in 1e-3..1e-2_f64) {
        // A short step along the curve gives a chord no longer than the step and nearly equal
        // to it (a chord falls short of its arc only by the square of the bend).
        let s = spline.length() * at as Real;
        let h = step as Real;
        prop_assume!(s + h <= spline.length());
        let chord = (spline.position_at(s + h) - spline.position_at(s)).length();
        prop_assert!(chord <= h + tol(1e-9, 1e-4), "chord {chord} over {h}");
        // Cusps (a zero-speed point) may fold a short step: only check smooth places.
        let bend = spline.tangent_at(s).dot(spline.tangent_at(s + h));
        // With f32 the rounding of a distance near 100 m is a few micrometres.
        let slack = tol(0.0, 1e-6) * (spline.length() + 100.0);
        if bend > 0.999 {
            prop_assert!(chord >= h * 0.999 - slack, "chord {chord} over {h}");
        }
    }

    #[test]
    fn frames_stay_orthonormal_for_any_knots(spline in spline(), at in prop::collection::vec(0.0..1.0_f64, 16)) {
        let within = tol(1e-9, 1e-4);
        for a in at {
            let f = spline.frame_at(spline.length() * a as Real);
            for axis in [f.forward, f.up, f.right] {
                prop_assert!((axis.length() - 1.0).abs() <= within);
            }
            prop_assert!(f.forward.dot(f.up).abs() <= within);
            prop_assert!(f.forward.dot(f.right).abs() <= within);
            prop_assert!(f.up.dot(f.right).abs() <= within);
        }
    }

    #[test]
    fn the_curve_passes_through_every_knot(spline in spline()) {
        let scale = spline.knots().iter().map(|k| k.position.length()).fold(1.0, Real::max);
        for (index, knot) in spline.knots().iter().enumerate() {
            let s = spline.knot_distance(index).unwrap();
            let p = spline.position_at(s);
            prop_assert!((p - knot.position).length() <= tol(1e-9, 1e-4) * scale, "knot {index}");
        }
    }
}

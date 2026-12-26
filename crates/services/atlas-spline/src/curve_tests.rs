//! Tests of the table and the curve kernels that the public API cannot see: the pieces, the
//! direction at a zero speed and the distance solve.

use atlas_math::{Real, Vec3};

use crate::curve::{arc, direction, MAX_TURN_COS};
use crate::frames::wide;
use crate::{Knot, Spline, SplineSettings};

fn v(x: Real, y: Real, z: Real) -> Vec3 {
    Vec3::new(x, y, z)
}

/// A segment with a cusp at `t = 0.5` (the speed is zero there).
fn cusp_knots() -> Vec<Knot> {
    vec![
        Knot::bezier(v(0.0, 0.0, 0.0), Vec3::ZERO, v(1.0, 1.0, 0.0)),
        Knot::bezier(v(1.0, 0.0, 0.0), v(-1.0, 1.0, 0.0), Vec3::ZERO),
    ]
}

/// A segment with a cusp at `t = 1/3`, which no halving of `[0, 1]` reaches: the piece that
/// holds it turns by 180 degrees at every depth, so only the depth limit ends its split.
fn third_cusp_knots() -> Vec<Knot> {
    vec![
        Knot::bezier(v(0.0, 0.0, 0.0), Vec3::ZERO, v(1.0, 1.0, 0.0)),
        Knot::bezier(v(0.0, -3.0, 0.0), v(0.0, 4.0, 0.0), Vec3::ZERO),
    ]
}

fn helix() -> Vec<Knot> {
    (0..=16)
        .map(|i| {
            let angle = f64::from(i) * std::f64::consts::TAU / 8.0;
            let (sin, cos) = angle.sin_cos();
            Knot::auto(Vec3::new(
                (5.0 * cos) as Real,
                (f64::from(i) * 0.5) as Real,
                (5.0 * sin) as Real,
            ))
        })
        .collect()
}

fn splines() -> Vec<Spline> {
    let tight = vec![
        Knot::bezier(v(0.0, 0.0, 0.0), Vec3::ZERO, v(4.0, 0.0, 0.0)),
        Knot::bezier(v(0.0, 0.0, 1.0), v(4.0, 0.0, 0.0), Vec3::ZERO),
    ];
    [helix(), cusp_knots(), third_cusp_knots(), tight]
        .into_iter()
        .map(|knots| Spline::new(knots, false, SplineSettings::default()).unwrap())
        .collect()
}

#[test]
fn pieces_are_short_turn_little_and_join_up() {
    let within: Real = if std::mem::size_of::<Real>() == 8 {
        1e-9
    } else {
        1e-4
    };
    for spline in splines() {
        let interval = spline.settings().interval;
        let mut last_s1: Real = 0.0;
        let mut previous_end: Option<(usize, Real)> = None;
        for piece in &spline.pieces {
            let p = &spline.segments[piece.segment];
            assert!(piece.s1 - piece.s0 <= interval * (1.0 + within));
            // (With f32 a piece at the cusp can be shorter than the rounding of its distance.)
            assert!(piece.s1 >= piece.s0);
            assert_eq!(piece.s0.to_bits(), last_s1.to_bits(), "distances join up");
            last_s1 = piece.s1;
            if let Some((segment, t1)) = previous_end {
                if segment == piece.segment {
                    assert_eq!(t1.to_bits(), piece.t0.to_bits(), "parameters join up");
                }
            }
            previous_end = Some((piece.segment, piece.t1));
            // Away from the cusp every piece turns by at most 5 degrees from its middle.
            let tm = (piece.t0 + piece.t1) * 0.5;
            let cosine = MAX_TURN_COS as Real - within;
            let (a, m, b) = (
                direction(p, piece.t0).unwrap(),
                direction(p, tm).unwrap(),
                direction(p, piece.t1).unwrap(),
            );
            let near = |c: Real| (piece.t0 - c).abs() < 1e-3 || (piece.t1 - c).abs() < 1e-3;
            let near_cusp = near(0.5) || near(1.0 / 3.0);
            if !near_cusp {
                assert!(
                    a.dot(m) >= cosine && m.dot(b) >= cosine,
                    "a piece turns too much"
                );
            }
        }
        assert_eq!(last_s1.to_bits(), spline.length().to_bits());
        let least = (spline.length() / interval).ceil() as usize;
        assert!(spline.piece_count() >= least);
    }
}

#[test]
fn the_distance_solve_lands_on_the_distance() {
    for spline in splines() {
        let steps = 997_u16;
        for k in 0..=steps {
            let s = spline.length() * Real::from(k) / Real::from(steps);
            let (piece, t, used) = spline.locate(s);
            assert!(
                t >= piece.t0 && t <= piece.t1,
                "the parameter stays in its piece"
            );
            let p = &spline.segments[piece.segment];
            let measured = piece.s0 + arc(p, piece.t0, t);
            let within = if std::mem::size_of::<Real>() == 8 {
                1e-12
            } else {
                1e-5
            } * spline.length();
            assert!(
                (measured - used).abs() <= within,
                "{measured} against {used}"
            );
        }
    }
}

/// Two optional directions agree to near rounding.
fn same(a: Option<Vec3>, b: Option<Vec3>) -> bool {
    let within: Real = if std::mem::size_of::<Real>() == 8 {
        1e-12
    } else {
        1e-6
    };
    match (a, b) {
        (Some(a), Some(b)) => (a - b).length() <= within,
        (None, None) => true,
        _ => false,
    }
}

#[test]
fn direction_at_zero_speed_follows_the_curve() {
    let a = v(1.0, 2.0, 3.0);
    let b = v(7.0, -1.0, 5.0);
    let c = v(2.0, 6.0, -4.0);
    // A zero handle at the start: the curve leaves towards the far handle.
    let start = [a, a, c, b];
    assert!(same(direction(&start, 0.0), (c - a).try_normalize()));
    // A zero handle at the end: the curve arrives from the near handle.
    let end = [a, c, b, b];
    assert!(same(direction(&end, 1.0), (b - c).try_normalize()));
    // Two zero handles at the start: the third derivative.
    let flat = [a, a, a, b];
    assert!(same(direction(&flat, 0.0), (b - a).try_normalize()));
    let flat_end = [a, b, b, b];
    assert!(same(direction(&flat_end, 1.0), (b - a).try_normalize()));
    // An interior cusp: the second derivative.
    let cusp = [
        v(0.0, 0.0, 0.0),
        v(1.0, 1.0, 0.0),
        v(0.0, 1.0, 0.0),
        v(1.0, 0.0, 0.0),
    ];
    assert!(same(direction(&cusp, 0.5), Some(v(0.0, -1.0, 0.0))));
    // A segment that is one point has no direction.
    assert!(same(direction(&[a, a, a, a], 0.3), None));
}

#[test]
fn a_cusp_keeps_the_length_and_the_table_bounded() {
    for knots in [cusp_knots(), third_cusp_knots()] {
        cusp_length_and_table(knots);
    }
}

fn cusp_length_and_table(knots: Vec<Knot>) {
    let spline = Spline::new(knots, false, SplineSettings::default()).unwrap();
    // Dense chords of the cusp segment, in f64.
    let p = spline.segments[0];
    let point = |t: f64| {
        let u = 1.0 - t;
        let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
        let mut out = [0.0_f64; 3];
        for (q, weight) in p.iter().zip(w) {
            out[0] += wide(q.x) * weight;
            out[1] += wide(q.y) * weight;
        }
        out
    };
    let n = 200_000_u32;
    let mut dense = 0.0;
    let mut last = point(0.0);
    for k in 1..=n {
        let next = point(f64::from(k) / f64::from(n));
        dense += ((next[0] - last[0]).powi(2) + (next[1] - last[1]).powi(2)).sqrt();
        last = next;
    }
    let measured = wide(spline.length());
    let within = if std::mem::size_of::<Real>() == 8 {
        1e-6
    } else {
        1e-4
    };
    assert!(
        (measured - dense).abs() / dense <= within,
        "{measured} against {dense}"
    );
    // The depth limit of 24 gives 36 pieces for the cusp at 1/2 and 46 for the one at 1/3 (one
    // piece a level beside the cusp); one level more, or no limit, gives more.
    assert!(
        spline.piece_count() < 48,
        "the cusp is split only to the depth limit"
    );
}

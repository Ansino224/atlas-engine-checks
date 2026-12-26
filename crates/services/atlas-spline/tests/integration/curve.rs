//! Knots, lengths, distances and picking.

use atlas_math::{Ray, Real, Vec3};
use atlas_spline::{Knot, KnotMode, Spline, SplineSettings, Up};

use crate::{build, dense_length, helix_knots, real, tol, v, wide};

fn code(result: atlas_core::Result<Spline>) -> String {
    result.unwrap_err().code().to_string()
}

fn close(a: Vec3, b: Vec3, within: Real) -> bool {
    (a - b).length() <= within
}

#[test]
fn arc_length_matches_dense_sampling() {
    let mixed = vec![
        Knot::auto(v(0.0, 0.0, 0.0)),
        Knot::bezier(v(10.0, 2.0, 0.0), v(-3.0, 0.0, -4.0), v(2.0, 1.0, 6.0)),
        Knot::mirrored(v(12.0, -1.0, 15.0), v(0.0, 0.0, 5.0)),
        Knot::linear(v(0.0, 0.0, 20.0)),
        Knot::auto(v(-8.0, 3.0, 9.0)),
    ];
    for (knots, closed) in [
        (helix_knots(2), false),
        (mixed.clone(), false),
        (mixed, true),
    ] {
        let spline = build(knots, closed);
        let dense = dense_length(&spline, 4096);
        let measured = wide(spline.length());
        let relative = (measured - dense).abs() / dense;
        assert!(
            relative <= wide(tol(1e-6, 1e-4)),
            "length {measured} against dense {dense}"
        );
    }
}

#[test]
fn equal_distance_steps_have_equal_chords() {
    // On a smooth curve a chord of a 1 cm step differs from 1 cm by far less than 1e-6 m, so
    // every step measures the distance the solve was asked for.
    let spline = build(helix_knots(1), false);
    let step = 0.01;
    let mut s = 0.0;
    let mut last = spline.position_at(0.0);
    while s + step <= spline.length() {
        s += step;
        let next = spline.position_at(s);
        let chord = (next - last).length();
        assert!(
            (chord - step).abs() <= tol(1e-6, 1e-3),
            "chord {chord} at {s}"
        );
        last = next;
    }
}

#[test]
fn auto_tangents_pass_through_every_knot() {
    let knots = vec![
        Knot::auto(v(0.0, 0.0, 0.0)),
        Knot::auto(v(4.0, 1.0, 0.0)),
        Knot::auto(v(5.0, 1.0, 7.0)),
        Knot::auto(v(-2.0, 0.0, 9.0)),
        Knot::auto(v(-6.0, -2.0, 3.0)),
    ];
    for closed in [false, true] {
        let spline = build(knots.clone(), closed);
        let mut previous = -1.0;
        for (index, knot) in knots.iter().enumerate() {
            let s = spline.knot_distance(index).unwrap();
            assert!(s > previous, "knot distances increase");
            previous = s;
            assert!(close(spline.position_at(s), knot.position, tol(1e-9, 1e-3)));
            // Auto tangents are smooth: the tangent just before a knot meets the one after.
            let interior = closed || (index > 0 && index + 1 < knots.len());
            if interior && s > 0.0 {
                let before = spline.tangent_at(s - 1e-4);
                let after = spline.tangent_at(s + 1e-4);
                assert!(
                    close(before, after, tol(1e-3, 1e-2)),
                    "smooth at knot {index}"
                );
            }
        }
        assert_eq!(spline.knot_distance(knots.len()), None);
    }
}

#[test]
fn linear_knots_make_straight_segments_at_constant_speed() {
    let a = v(0.0, 0.0, 0.0);
    let b = v(3.0, 0.0, 4.0);
    let c = v(3.0, 12.0, 4.0);
    let spline = build(
        vec![Knot::linear(a), Knot::linear(b), Knot::linear(c)],
        false,
    );
    assert!((spline.length() - 17.0).abs() <= tol(1e-12, 1e-4));
    for s in [0.0, 1.0, 2.5, 5.0, 9.0, 17.0] {
        let expected = if s <= 5.0 {
            a + (b - a) * (s / 5.0)
        } else {
            b + (c - b) * ((s - 5.0) / 12.0)
        };
        assert!(
            close(spline.position_at(s), expected, tol(1e-12, 1e-4)),
            "at {s}"
        );
    }
    assert!(close(
        spline.tangent_at(1.0),
        v(0.6, 0.0, 0.8),
        tol(1e-12, 1e-5)
    ));
    assert!(close(
        spline.tangent_at(9.0),
        v(0.0, 1.0, 0.0),
        tol(1e-12, 1e-5)
    ));
}

#[test]
fn modes_set_the_handles_of_the_segments() {
    let out = v(1.0, 2.0, 0.0);
    let knots = vec![
        Knot::mirrored(v(0.0, 0.0, 0.0), out),
        Knot::bezier(v(6.0, 0.0, 0.0), v(-1.0, 0.0, 1.0), v(1.0, 0.0, 2.0)),
        Knot::linear(v(6.0, 0.0, 9.0)),
        Knot::auto(v(0.0, 0.0, 9.0)),
    ];
    let spline = build(knots, false);
    assert_eq!(spline.segment_count(), 3);
    let first = spline.segment(0).unwrap();
    assert_eq!(
        first,
        [v(0.0, 0.0, 0.0), out, v(5.0, 0.0, 1.0), v(6.0, 0.0, 0.0)]
    );
    let second = spline.segment(1).unwrap();
    // A linear knot's handle lies a third of the way to its neighbour.
    assert_eq!(
        second,
        [
            v(6.0, 0.0, 0.0),
            v(7.0, 0.0, 2.0),
            v(6.0, 0.0, 6.0),
            v(6.0, 0.0, 9.0)
        ]
    );
    let third = spline.segment(2).unwrap();
    // An open end's auto handle lies a third of the way to its only neighbour.
    assert_eq!(
        third,
        [
            v(6.0, 0.0, 9.0),
            v(4.0, 0.0, 9.0),
            v(2.0, 0.0, 9.0),
            v(0.0, 0.0, 9.0)
        ]
    );
    assert_eq!(spline.segment(3), None);
    // A mirrored knot ignores a stored in tangent.
    let mut knot = Knot::mirrored(v(0.0, 0.0, 0.0), out);
    knot.tangent_in = v(9.0, 9.0, 9.0);
    let spline = build(vec![knot, Knot::linear(v(6.0, 0.0, 0.0))], true);
    assert_eq!(spline.segment(1).unwrap()[2], -out);
    assert_eq!(knot.mode, KnotMode::Mirrored);
}

#[test]
fn auto_handles_follow_the_neighbours_and_their_spacing() {
    // Interior auto knot: the handle direction is from the previous to the next knot, each side
    // a third of the distance to that neighbour.
    let spline = build(
        vec![
            Knot::linear(v(0.0, 0.0, 0.0)),
            Knot::auto(v(3.0, 0.0, 0.0)),
            Knot::linear(v(3.0, 0.0, 12.0)),
        ],
        false,
    );
    let dir = v(3.0, 0.0, 12.0).normalize();
    let first = spline.segment(0).unwrap();
    let second = spline.segment(1).unwrap();
    assert!(close(first[2], v(3.0, 0.0, 0.0) - dir, tol(1e-12, 1e-5)));
    assert!(close(
        second[1],
        v(3.0, 0.0, 0.0) + dir * 4.0,
        tol(1e-12, 1e-5)
    ));
    // Neighbours on the same spot give no direction: flat handles.
    let spline = build(
        vec![Knot::auto(v(0.0, 0.0, 0.0)), Knot::auto(v(2.0, 0.0, 0.0))],
        true,
    );
    assert_eq!(spline.segment(0).unwrap()[1], v(0.0, 0.0, 0.0));
    assert_eq!(spline.segment(0).unwrap()[2], v(2.0, 0.0, 0.0));
}

#[test]
fn open_spline_clamps_and_closed_spline_wraps() {
    let open = build(helix_knots(1), false);
    let length = open.length();
    assert_eq!(open.position_at(-3.0), open.position_at(0.0));
    assert_eq!(open.position_at(length + 3.0), open.position_at(length));
    assert_eq!(open.position_at(Real::NAN), open.position_at(0.0));
    let knots = vec![
        Knot::auto(v(0.0, 0.0, 0.0)),
        Knot::auto(v(10.0, 0.0, 0.0)),
        Knot::auto(v(10.0, 0.0, 10.0)),
        Knot::auto(v(0.0, 0.0, 10.0)),
    ];
    let closed = build(knots, true);
    let length = closed.length();
    assert!(close(
        closed.position_at(length),
        closed.position_at(0.0),
        tol(1e-9, 1e-3)
    ));
    for s in [0.5, 7.0, 21.0] {
        assert!(close(
            closed.position_at(s + length),
            closed.position_at(s),
            tol(1e-9, 1e-3)
        ));
        assert!(close(
            closed.position_at(s - length),
            closed.position_at(s),
            tol(1e-9, 1e-3)
        ));
    }
    assert_eq!(closed.segment_count(), 4);
    assert!(closed.is_closed());
}

#[test]
fn invalid_splines_are_refused_with_a_coded_error() {
    let s = SplineSettings::default();
    let one = vec![Knot::auto(v(0.0, 0.0, 0.0))];
    assert_eq!(code(Spline::new(vec![], false, s)), "ATL-LEVEL-0006");
    assert_eq!(code(Spline::new(one.clone(), false, s)), "ATL-LEVEL-0006");
    assert_eq!(code(Spline::new(one, true, s)), "ATL-LEVEL-0006");
    let two = |a: Knot| vec![a, Knot::auto(v(1.0, 0.0, 0.0))];
    let nan = Real::NAN;
    let inf = Real::INFINITY;
    assert_eq!(
        code(Spline::new(
            two(Knot::auto(v(0.0, 0.0, 0.0) * nan)),
            false,
            s
        )),
        "ATL-LEVEL-0006"
    );
    let bad_tangent = Knot::bezier(Vec3::ZERO, Vec3::ZERO, Vec3::new(inf, 0.0, 0.0));
    assert_eq!(
        code(Spline::new(two(bad_tangent), false, s)),
        "ATL-LEVEL-0006"
    );
    let bad_in = Knot::bezier(Vec3::ZERO, Vec3::new(0.0, nan, 0.0), Vec3::ZERO);
    assert_eq!(code(Spline::new(two(bad_in), false, s)), "ATL-LEVEL-0006");
    assert_eq!(
        code(Spline::new(
            two(Knot::auto(Vec3::ZERO).with_tilt(nan)),
            false,
            s
        )),
        "ATL-LEVEL-0006"
    );
    let same = vec![Knot::auto(Vec3::ONE), Knot::auto(Vec3::ONE)];
    assert_eq!(code(Spline::new(same, false, s)), "ATL-LEVEL-0006");
    let ok = two(Knot::auto(Vec3::ZERO));
    for interval in [0.0, -1.0, nan, inf] {
        let settings = SplineSettings {
            interval,
            up: Up::Frames,
        };
        assert_eq!(
            code(Spline::new(ok.clone(), false, settings)),
            "ATL-LEVEL-0006"
        );
    }
    // Too many samples for the interval.
    let tiny = SplineSettings {
        interval: 1e-9,
        up: Up::Frames,
    };
    assert_eq!(code(Spline::new(ok.clone(), false, tiny)), "ATL-LEVEL-0006");
    assert!(Spline::new(ok, false, s).is_ok());
}

#[test]
fn nearest_point_to_a_ray_is_on_the_curve() {
    let spline = build(helix_knots(2), false);
    let rays = [
        Ray::new(v(0.0, 20.0, 0.0), v(0.1, -1.0, 0.05)),
        Ray::new(v(30.0, 3.0, 2.0), v(-1.0, 0.0, 0.0)),
        Ray::new(v(-20.0, -5.0, 9.0), v(1.0, 0.4, -0.3)),
    ];
    for ray in rays {
        let hit = spline.nearest_to_ray(&ray).unwrap();
        assert!(close(
            spline.position_at(hit.distance),
            hit.point,
            tol(1e-9, 1e-3)
        ));
        assert!(hit.ray_t >= 0.0);
        let on_ray = ray.at(hit.ray_t);
        assert!(((on_ray - hit.point).length() - hit.gap).abs() <= tol(1e-9, 1e-3));
        // No point of the curve is nearer the ray than the answer.
        let mut best = Real::INFINITY;
        let steps = 20_000;
        for k in 0..=steps {
            let p = spline.position_at(spline.length() * real(k) / real(steps));
            let t = (p - ray.origin).dot(ray.dir).max(0.0);
            best = best.min((ray.at(t) - p).length());
        }
        assert!(
            hit.gap <= best + tol(1e-9, 1e-3),
            "gap {} against {best}",
            hit.gap
        );
    }
    // A ray through a point of the curve finds that point (it starts below the next turn,
    // which passes over the same spot 4 m higher, so the point is the only one on the ray).
    let target = spline.position_at(7.3);
    let ray = Ray::new(target + v(0.0, 2.0, 0.0), v(0.0, -1.0, 0.0));
    let hit = spline.nearest_to_ray(&ray).unwrap();
    assert!(hit.gap <= tol(1e-9, 1e-3));
    assert!(close(hit.point, target, tol(1e-6, 1e-2)));
    // A ray without a direction finds nothing.
    assert_eq!(
        spline.nearest_to_ray(&Ray::new(Vec3::ZERO, Vec3::ZERO)),
        None
    );
}

#[test]
fn building_twice_gives_the_same_bits() {
    let a = build(helix_knots(2), false);
    let b = build(helix_knots(2), false);
    assert_eq!(a.length().to_bits(), b.length().to_bits());
    for k in 0..100 {
        let s = a.length() * real(k) / 99.0;
        assert_eq!(a.position_at(s), b.position_at(s));
        assert_eq!(a.frame_at(s), b.frame_at(s));
    }
}

#[test]
fn facts_follow_the_knots_and_settings() {
    let out = v(1.0, 2.0, 0.0);
    let knot = Knot::mirrored(v(0.0, 0.0, 0.0), out);
    assert_eq!(knot.tangent_in, -out);
    let settings = SplineSettings {
        interval: 0.5,
        up: Up::WorldY,
    };
    let spline = Spline::new(vec![knot, Knot::linear(v(6.0, 0.0, 0.0))], false, settings).unwrap();
    assert!(!spline.is_closed());
    assert_eq!(spline.settings(), settings);
    assert_eq!(spline.knots()[0], knot);
    assert!(spline.piece_count() >= 13, "at most 0.5 m a piece");
}

#[test]
fn a_corner_knot_gives_the_outgoing_tangent() {
    let spline = build(
        vec![
            Knot::linear(v(0.0, 0.0, 0.0)),
            Knot::linear(v(4.0, 0.0, 0.0)),
            Knot::linear(v(4.0, 0.0, 3.0)),
        ],
        false,
    );
    assert!(close(
        spline.tangent_at(4.0),
        v(0.0, 0.0, 1.0),
        tol(1e-12, 1e-6)
    ));
    assert!(close(
        spline.tangent_at(3.9),
        v(1.0, 0.0, 0.0),
        tol(1e-12, 1e-6)
    ));
    assert!(close(
        spline.tangent_at(7.0),
        v(0.0, 0.0, 1.0),
        tol(1e-12, 1e-6)
    ));
}

#[test]
fn nearest_to_a_ray_at_the_ends() {
    // Past the open end, the end itself is nearest.
    let open = build(
        vec![
            Knot::linear(v(0.0, 0.0, 0.0)),
            Knot::linear(v(5.0, 0.0, 0.0)),
        ],
        false,
    );
    let hit = open
        .nearest_to_ray(&Ray::new(v(9.0, 3.0, 0.0), v(0.0, 0.0, 1.0)))
        .unwrap();
    assert!(close(hit.point, v(5.0, 0.0, 0.0), tol(1e-9, 1e-5)));
    assert!((hit.distance - open.length()).abs() <= tol(1e-9, 1e-5));
    // A ray through the first knot of a closed spline: the start and the end of the loop are
    // the same point; the first wins.
    let square = build(
        vec![
            Knot::linear(v(0.0, 0.0, 0.0)),
            Knot::linear(v(4.0, 0.0, 0.0)),
            Knot::linear(v(4.0, 0.0, 4.0)),
            Knot::linear(v(0.0, 0.0, 4.0)),
        ],
        true,
    );
    let hit = square
        .nearest_to_ray(&Ray::new(v(0.0, 5.0, 0.0), v(0.0, -1.0, 0.0)))
        .unwrap();
    assert!(hit.gap <= tol(1e-12, 1e-6));
    assert!(hit.distance <= tol(1e-9, 1e-4), "distance {}", hit.distance);
}

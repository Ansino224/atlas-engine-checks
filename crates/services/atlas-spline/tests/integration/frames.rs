//! Rotation-minimising frames, tilt and the closing twist.

use atlas_math::{Real, Vec3};
use atlas_spline::{Frame, Knot, Spline, SplineSettings, Up};

use crate::{build, helix_knots, real, tol, v};

fn assert_orthonormal(frame: &Frame, within: Real) {
    for axis in [frame.forward, frame.up, frame.right] {
        assert!((axis.length() - 1.0).abs() <= within, "unit axis {axis}");
    }
    assert!(frame.forward.dot(frame.up).abs() <= within);
    assert!(frame.forward.dot(frame.right).abs() <= within);
    assert!(frame.up.dot(frame.right).abs() <= within);
    // Right-handed: right is forward x up.
    assert!((frame.forward.cross(frame.up) - frame.right).length() <= within);
}

fn close(a: Vec3, b: Vec3, within: Real) -> bool {
    (a - b).length() <= within
}

#[test]
fn frames_stay_orthonormal_along_a_helix() {
    let spline = build(helix_knots(3), false);
    let steps = 2_000;
    for k in 0..=steps {
        let s = spline.length() * real(k) / real(steps);
        let frame = spline.frame_at(s);
        assert_orthonormal(&frame, tol(1e-12, 1e-5));
        assert_eq!(frame.position, spline.position_at(s));
        assert!(close(frame.forward, spline.tangent_at(s), tol(1e-12, 1e-5)));
    }
}

#[test]
fn frames_turn_smoothly_along_a_helix() {
    // A rotation-minimising frame has no sudden roll: over a 1 cm step the up vector moves
    // by a few thousandths (the helix bends about 0.2 rad a metre), not by a flip.
    let spline = build(helix_knots(3), false);
    let step = 0.01;
    let mut last = spline.frame_at(0.0);
    let mut s = 0.0;
    while s + step <= spline.length() {
        s += step;
        let frame = spline.frame_at(s);
        assert!(
            close(frame.up, last.up, tol(5e-3, 6e-3)),
            "up jumped at {s}"
        );
        last = frame;
    }
}

#[test]
fn a_planar_curve_keeps_its_plane_normal_as_up() {
    // The rotation-minimising frame of a curve in a plane keeps the plane's normal: no twist.
    let knots = vec![
        Knot::auto(v(0.0, 2.0, 0.0)),
        Knot::auto(v(10.0, 2.0, 3.0)),
        Knot::auto(v(14.0, 2.0, 15.0)),
        Knot::bezier(v(4.0, 2.0, 20.0), v(5.0, 0.0, 1.0), v(-5.0, 0.0, -1.0)),
        Knot::auto(v(-6.0, 2.0, 8.0)),
    ];
    let spline = build(knots, false);
    for k in 0..=500 {
        let s = spline.length() * real(k) / 500.0;
        assert!(
            close(spline.frame_at(s).up, Vec3::Y, tol(1e-9, 1e-4)),
            "at {s}"
        );
    }
}

#[test]
fn closed_spline_frame_meets_itself() {
    // A closed loop that rises and falls unevenly: its rotation-minimising frame does not
    // close by itself (about 0.24 rad), so the twist is spread over the length.
    let knots = vec![
        Knot::auto(v(0.0, 0.0, 0.0)),
        Knot::auto(v(10.0, 5.0, 0.0)),
        Knot::auto(v(10.0, 0.0, 10.0)),
        Knot::auto(v(0.0, 8.0, 10.0)),
        Knot::auto(v(-4.0, 12.0, 4.0)),
    ];
    let spline = build(knots, true);
    assert!(
        spline.closing_twist().abs() > 0.01,
        "the loop has a twist to spread"
    );
    let start = spline.frame_at(0.0);
    let end = spline.frame_at(spline.length());
    assert!(close(start.position, end.position, tol(1e-9, 1e-3)));
    assert!(close(start.forward, end.forward, tol(1e-9, 1e-4)));
    assert!(
        close(start.up, end.up, tol(1e-9, 1e-4)),
        "{} against {}",
        start.up,
        end.up
    );
    // And just across the seam the frame is continuous.
    let before = spline.frame_at(spline.length() - 1e-3);
    let after = spline.frame_at(1e-3);
    assert!(close(before.up, after.up, tol(1e-3, 3e-3)));
    // An open copy of the same knots keeps no twist correction.
    let open = Spline::new(spline.knots().to_vec(), false, SplineSettings::default()).unwrap();
    assert_eq!(open.closing_twist(), 0.0);
}

#[test]
fn tilt_rolls_the_frame_about_the_curve() {
    let flat: Vec<Knot> = helix_knots(1);
    let tilted: Vec<Knot> = flat.iter().map(|k| k.with_tilt(90.0)).collect();
    let plain = build(flat, false);
    let rolled = build(tilted, false);
    for k in 0..=50 {
        let s = plain.length() * real(k) / 50.0;
        let a = plain.frame_at(s);
        let b = rolled.frame_at(s);
        // A positive tilt turns up towards right (a right-handed turn about forward).
        assert!(close(b.up, a.right, tol(1e-12, 1e-5)), "at {s}");
        assert!(close(b.right, -a.up, tol(1e-12, 1e-5)));
    }
    // Tilt is interpolated by distance between knots: halfway between 0 and 60 degrees is 30.
    let knots = vec![
        Knot::linear(v(0.0, 0.0, 0.0)),
        Knot::linear(v(10.0, 0.0, 0.0)).with_tilt(60.0),
    ];
    let spline = build(knots, false);
    let frame = spline.frame_at(5.0);
    let (sin, cos) = (30.0_f64.to_radians().sin(), 30.0_f64.to_radians().cos());
    let base = spline.frame_at(0.0);
    let expected = base.up * cos as Real + base.right * sin as Real;
    assert!(close(frame.up, expected, tol(1e-12, 1e-5)));
}

#[test]
fn world_up_keeps_the_frame_level() {
    let settings = SplineSettings {
        up: Up::WorldY,
        ..SplineSettings::default()
    };
    let spline = Spline::new(helix_knots(2), false, settings).unwrap();
    for k in 0..=200 {
        let s = spline.length() * real(k) / 200.0;
        let frame = spline.frame_at(s);
        assert_orthonormal(&frame, tol(1e-12, 1e-5));
        // The right vector is level and up leans towards +Y.
        assert!(frame.right.y.abs() <= tol(1e-12, 1e-5));
        assert!(frame.up.y > 0.0);
    }
    // A vertical stretch has no level right vector: the frame falls back to the
    // rotation-minimising one and stays orthonormal.
    let column = vec![
        Knot::linear(v(0.0, 0.0, 0.0)),
        Knot::linear(v(0.0, 5.0, 0.0)),
    ];
    let spline = Spline::new(column, false, settings).unwrap();
    assert_orthonormal(&spline.frame_at(2.0), tol(1e-12, 1e-5));
}

#[test]
fn a_corner_turns_up_by_the_smallest_rotation() {
    // Along +X, then a corner to +Z (a turn about Y: up stays +Y), then a corner to -X... up
    // still +Y; then a corner to +Y turns up from +Y to +X (the smallest rotation that takes -X
    // to +Y is about Z and takes +Y to +X).
    let spline = build(
        vec![
            Knot::linear(v(0.0, 0.0, 0.0)),
            Knot::linear(v(4.0, 0.0, 0.0)),
            Knot::linear(v(4.0, 0.0, 4.0)),
            Knot::linear(v(0.0, 0.0, 4.0)),
            Knot::linear(v(0.0, 4.0, 4.0)),
        ],
        false,
    );
    for (s, up) in [
        (2.0, Vec3::Y),
        (6.0, Vec3::Y),
        (10.0, Vec3::Y),
        (14.0, Vec3::X),
    ] {
        let frame = spline.frame_at(s);
        assert!(
            close(frame.up, up, tol(1e-12, 1e-6)),
            "at {s}: {}",
            frame.up
        );
    }
    // An oblique corner, +X to (0, 1, 1): the turn is 90 degrees about (0, -1, 1), which takes
    // +Y to (-0.707, 0.5, -0.5) (Rodrigues); projecting +Y across the new tangent would give
    // (0, 0.707, -0.707) instead.
    let spline = build(
        vec![
            Knot::linear(v(0.0, 0.0, 0.0)),
            Knot::linear(v(4.0, 0.0, 0.0)),
            Knot::linear(v(4.0, 3.0, 3.0)),
        ],
        false,
    );
    let expected = v(-std::f64::consts::FRAC_1_SQRT_2, 0.5, -0.5);
    let frame = spline.frame_at(5.0);
    assert!(close(frame.up, expected, tol(1e-12, 1e-6)), "{}", frame.up);
}

#[test]
fn frames_match_a_fine_projection_reference() {
    // An independent reference: carry the up vector in steps of 1 mm, each step projecting it
    // across the next tangent (the projection method, which converges to the rotation-minimising
    // frame as the step shrinks), and compare every metre.
    let knots = vec![
        Knot::auto(v(0.0, 0.0, 0.0)),
        Knot::auto(v(6.0, 3.0, 1.0)),
        Knot::auto(v(9.0, -2.0, 8.0)),
        // Smooth (no corner): the projection reference holds only for small turns.
        Knot::mirrored(v(2.0, 4.0, 12.0), v(-3.0, 2.0, 1.0)),
        Knot::auto(v(-5.0, 0.0, 6.0)),
    ];
    for spline in [build(helix_knots(2), false), build(knots, false)] {
        let mut up = spline.frame_at(0.0).up;
        let step = 0.001;
        let mut s = 0.0;
        let mut next_check = 1.0;
        while s + step <= spline.length() {
            s += step;
            let t = spline.tangent_at(s);
            up = (up - t * t.dot(up)).normalize();
            if s >= next_check {
                let frame = spline.frame_at(s);
                assert!(
                    close(frame.up, up, tol(2e-3, 2e-2)),
                    "at {s}: {} against {up}",
                    frame.up
                );
                next_check += 1.0;
            }
        }
    }
}

#[test]
fn tilt_follows_the_knots_of_every_segment() {
    let knots = vec![
        Knot::linear(v(0.0, 0.0, 0.0)),
        Knot::linear(v(4.0, 0.0, 0.0)),
        Knot::linear(v(14.0, 0.0, 0.0)).with_tilt(60.0),
    ];
    let spline = build(knots, false);
    let base = spline.frame_at(0.0);
    let (sin, cos) = (0.5_f64, 0.75_f64.sqrt());
    let expected = base.up * cos as Real + base.right * sin as Real;
    // Halfway along the second segment the tilt is 30 degrees.
    assert!(close(spline.frame_at(9.0).up, expected, tol(1e-12, 1e-5)));
    assert!(close(spline.frame_at(2.0).up, base.up, tol(1e-12, 1e-5)));
    // Two knots in one place with different tilts: the frame stays finite.
    let knots = vec![
        Knot::linear(v(0.0, 0.0, 0.0)),
        Knot::linear(v(4.0, 0.0, 0.0)).with_tilt(10.0),
        Knot::linear(v(4.0, 0.0, 0.0)).with_tilt(50.0),
        Knot::linear(v(8.0, 0.0, 0.0)),
    ];
    let spline = build(knots, false);
    for s in [3.9, 4.0, 4.1] {
        let frame = spline.frame_at(s);
        assert!(frame.up.is_finite() && frame.right.is_finite(), "at {s}");
    }
}

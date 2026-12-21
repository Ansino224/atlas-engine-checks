//! Tests of the lens, the follow rig, the director and shake.

#![expect(
    clippy::float_cmp,
    reason = "cuts, ends of blends and rest values are exact"
)]

use atlas_math::{Quat, Real, Vec3};
use proptest::prelude::*;

use crate::{damp, CameraDirector, CameraState, Candidate, Follow, FollowRig, Lens, Shake};

const DT: Real = 1.0 / 60.0;

fn code(error: &atlas_core::AtlasError) -> String {
    error.code().to_string()
}

fn at(x: Real) -> CameraState {
    CameraState {
        position: Vec3::new(x, 0.0, 0.0),
        rotation: Quat::IDENTITY,
        lens: Lens::default(),
    }
}

#[test]
fn camera_follow_rig_damps_toward_target() {
    let mut rig = FollowRig::new(Follow {
        offset: Vec3::new(0.0, 2.0, 5.0),
        half_life: 0.25,
    });
    assert_eq!(rig.position(), None);
    // The first step places the camera at the goal: there is nothing to damp from.
    let first = rig.step(Vec3::ZERO, DT).unwrap();
    assert_eq!(first, Vec3::new(0.0, 2.0, 5.0));
    // The target jumps 10 m along x: after one half-life the camera has covered half the way,
    // always towards the goal and never past it.
    let target = Vec3::new(10.0, 0.0, 0.0);
    let mut previous = first.x;
    for _ in 0..15 {
        let x = rig.step(target, DT).unwrap().x;
        assert!(x > previous && x < 10.0, "{previous} -> {x}");
        previous = x;
    }
    assert!((previous - 5.0).abs() < 1e-9, "{previous}");
    let position = rig.position().unwrap();
    assert!((position.y - 2.0).abs() < 1e-12 && (position.z - 5.0).abs() < 1e-12);
    // A state that is looked at from the rig faces the target.
    let state = rig.state(target, Lens::default());
    let forward = state.forward();
    let to_target = (target - position).normalize();
    assert!(forward.dot(to_target) > 1.0 - 1e-9, "{forward:?}");
}

#[test]
fn a_new_offset_applies_at_once_and_the_target_stays_damped() {
    // An orbit: the offset turns a quarter about the target. The camera stands on the new
    // offset at once, at the same distance, instead of cutting the chord over several half-lives
    // (the camera lagging the turn, owner report 2026-12-11).
    let behind = Follow {
        offset: Vec3::new(0.0, 3.0, 6.0),
        half_life: 0.15,
    };
    let mut rig = FollowRig::new(behind);
    rig.step(Vec3::ZERO, DT).unwrap();
    let right = Follow {
        offset: Vec3::new(6.0, 3.0, 0.0),
        ..behind
    };
    rig.set_follow(right);
    assert_eq!(rig.follow(), right);
    assert_eq!(rig.position(), Some(right.offset), "the orbit is at once");
    assert_eq!(rig.step(Vec3::ZERO, DT).unwrap(), right.offset);
    // The target is still followed with damping: half the way after one half-life (9 ticks).
    let target = Vec3::new(10.0, 0.0, 0.0);
    let mut x = 0.0;
    for _ in 0..9 {
        x = rig.step(target, DT).unwrap().x - right.offset.x;
    }
    assert!((x - 5.0).abs() < 1e-9, "{x}");
    // While it is followed, a new offset moves the camera by the change of the offset alone.
    let before = rig.position().unwrap();
    rig.set_follow(behind);
    let after = rig.position().unwrap();
    assert!((after - before - (behind.offset - right.offset)).length() < 1e-12);
}

#[test]
fn damping_does_not_depend_on_the_step() {
    let (from, goal) = (Vec3::new(1.0, -2.0, 3.0), Vec3::new(-4.0, 6.0, 0.5));
    let once = damp(from, goal, 0.3, DT);
    let twice = damp(damp(from, goal, 0.3, DT / 2.0), goal, 0.3, DT / 2.0);
    assert!((once - twice).length() < 1e-12, "{once:?} {twice:?}");
    assert_eq!(damp(from, goal, 0.0, DT), goal, "no half-life is rigid");
    assert_eq!(damp(from, goal, 0.3, 0.0), from, "no time, no motion");
}

#[test]
fn a_target_that_is_not_finite_keeps_the_rig_and_is_a_coded_error() {
    let mut rig = FollowRig::new(Follow {
        offset: Vec3::ZERO,
        half_life: 0.1,
    });
    rig.step(Vec3::new(1.0, 1.0, 1.0), DT).unwrap();
    for bad in [Real::NAN, Real::INFINITY] {
        let error = rig.step(Vec3::new(bad, 0.0, 0.0), DT).unwrap_err();
        assert_eq!(code(&error), "ATL-CAMERA-0002", "{error}");
        assert_eq!(rig.position(), Some(Vec3::new(1.0, 1.0, 1.0)));
    }
    let error = rig.step(Vec3::ZERO, Real::NAN).unwrap_err();
    assert_eq!(code(&error), "ATL-CAMERA-0002");
}

#[test]
fn a_lens_is_checked() {
    assert!(Lens::default().validate().is_ok());
    let good_ortho = Lens::Orthographic {
        height: 10.0,
        near: 0.0,
        far: 100.0,
    };
    assert!(good_ortho.validate().is_ok());
    for bad in [
        Lens::Perspective {
            fov_y: 0.0,
            near: 0.1,
            far: 10.0,
        },
        Lens::Perspective {
            fov_y: std::f64::consts::PI,
            near: 0.1,
            far: 10.0,
        },
        Lens::Perspective {
            fov_y: 1.0,
            near: 0.0,
            far: 10.0,
        },
        Lens::Perspective {
            fov_y: 1.0,
            near: 1.0,
            far: 1.0,
        },
        Lens::Perspective {
            fov_y: Real::NAN,
            near: 0.1,
            far: 10.0,
        },
        Lens::Orthographic {
            height: 0.0,
            near: 0.0,
            far: 1.0,
        },
        Lens::Orthographic {
            height: 1.0,
            near: -1.0,
            far: 1.0,
        },
        Lens::Orthographic {
            height: 1.0,
            near: 2.0,
            far: 1.0,
        },
    ] {
        let error = bad.validate().unwrap_err();
        assert_eq!(code(&error), "ATL-CAMERA-0001", "{bad:?}");
    }
}

#[test]
fn camera_priority_blend_switches_smoothly() {
    let mut director = CameraDirector::new(0.5);
    let a = |priority| Candidate {
        key: 1,
        priority,
        state: at(0.0),
    };
    let b = |priority| Candidate {
        key: 2,
        priority,
        state: at(10.0),
    };
    assert_eq!(director.update(&[], DT), None);
    let first = director.update(&[a(1), b(0)], DT).unwrap();
    assert_eq!(
        first.position.x, 0.0,
        "the highest priority is live, with no blend"
    );
    assert_eq!(director.live(), Some(1));
    assert!(!director.blending());
    // B rises above A: the output moves from A to B over half a second, a little each tick.
    let mut previous = 0.0;
    for tick in 1..=30 {
        let x = director.update(&[a(1), b(2)], DT).unwrap().position.x;
        assert!(x > previous, "tick {tick}: {previous} -> {x}");
        assert!(x - previous < 0.6, "no jump: {previous} -> {x}");
        previous = x;
    }
    assert_eq!(director.live(), Some(2));
    assert!((previous - 10.0).abs() < 1e-9, "{previous}");
    assert!(!director.blending());
    assert_eq!(director.update(&[a(1), b(2)], DT).unwrap(), at(10.0));
    // Interrupted half way back to A, the next blend starts from where the camera is.
    for _ in 0..15 {
        previous = director.update(&[a(3), b(2)], DT).unwrap().position.x;
    }
    assert!(director.blending());
    let back = director.update(&[a(3), b(4)], DT).unwrap().position.x;
    assert!(
        (back - previous).abs() < 0.6,
        "no pop: {previous} -> {back}"
    );
    // Equal priorities: the lower key wins, whatever the order of the candidates.
    let mut tie = CameraDirector::new(0.0);
    assert_eq!(tie.update(&[b(5), a(5)], DT), Some(at(0.0)));
    // With no blend time a switch is a cut.
    assert_eq!(tie.update(&[b(6), a(5)], DT), Some(at(10.0)));
}

#[test]
fn a_blend_eases_in_and_out() {
    let (from, to) = (at(0.0), at(1.0));
    assert_eq!(from.blend(&to, 0.0), from);
    assert_eq!(from.blend(&to, 1.0), to);
    let quarter = CameraDirector::ease(0.25);
    assert!((quarter - 0.15625).abs() < 1e-12, "smoothstep: {quarter}");
    assert_eq!(CameraDirector::ease(-1.0), 0.0);
    assert_eq!(CameraDirector::ease(2.0), 1.0);
    // Rotation takes the short way and stays a unit quaternion.
    let turned = CameraState {
        rotation: -Quat::from_rotation_y(0.5),
        ..from
    };
    let half = from.blend(&turned, 0.5);
    assert!((half.rotation.length() - 1.0).abs() < 1e-12);
    assert!(half.rotation.angle_between(Quat::from_rotation_y(0.25)) < 1e-9);
    // Lenses of one kind blend; of two kinds the later one is taken from the middle on.
    let wide = Lens::Perspective {
        fov_y: 1.0,
        near: 0.1,
        far: 100.0,
    };
    let narrow = Lens::Perspective {
        fov_y: 0.5,
        near: 0.3,
        far: 300.0,
    };
    let Lens::Perspective { fov_y, near, far } = wide.blend(&narrow, 0.5) else {
        panic!("one kind blends to the same kind");
    };
    assert!((fov_y - 0.75).abs() < 1e-12 && (near - 0.2).abs() < 1e-12);
    assert!((far - 200.0).abs() < 1e-9);
    let flat = Lens::Orthographic {
        height: 4.0,
        near: 0.0,
        far: 50.0,
    };
    assert_eq!(wide.blend(&flat, 0.49), wide);
    assert_eq!(wide.blend(&flat, 0.5), flat);
    let tall = Lens::Orthographic {
        height: 8.0,
        near: 0.0,
        far: 50.0,
    };
    assert_eq!(
        flat.blend(&tall, 0.25),
        Lens::Orthographic {
            height: 5.0,
            near: 0.0,
            far: 50.0
        }
    );
}

#[test]
fn camera_shake_is_deterministic_in_sim() {
    let shake = Shake {
        amplitude: 0.5,
        ticks: 60,
        seed: 42,
    };
    let run = || (0..90).map(|t| shake.offset(t)).collect::<Vec<_>>();
    let first = run();
    assert_eq!(
        first,
        run(),
        "the same seed and ticks give the same offsets"
    );
    let other = Shake { seed: 43, ..shake };
    assert_ne!(first[3], other.offset(3), "another seed, another shake");
    assert!(first[..60].iter().any(|o| *o != Vec3::ZERO));
    for (tick, offset) in first.iter().enumerate() {
        let envelope = (1.0 - tick as Real / 60.0).max(0.0);
        let limit = 0.5 * envelope + 1e-12;
        assert!(
            offset.x.abs() <= limit && offset.y.abs() <= limit && offset.z.abs() <= limit,
            "tick {tick}: {offset:?}"
        );
    }
    assert!(
        first[60..].iter().all(|o| *o == Vec3::ZERO),
        "over after its duration"
    );
    let none = Shake { ticks: 0, ..shake };
    assert_eq!(none.offset(0), Vec3::ZERO);
}

#[test]
fn looking_at_faces_the_target_and_repairs_degenerate_input() {
    let state = CameraState::looking_at(
        Vec3::new(0.0, 0.0, 5.0),
        Vec3::ZERO,
        Vec3::Y,
        Lens::default(),
    );
    assert!((state.forward() - Vec3::NEG_Z).length() < 1e-12);
    let same = CameraState::looking_at(Vec3::ONE, Vec3::ONE, Vec3::Y, Lens::default());
    assert!((same.forward() - Vec3::NEG_Z).length() < 1e-12);
    let down = CameraState::looking_at(Vec3::Y, Vec3::ZERO, Vec3::Y, Lens::default());
    assert!((down.forward() - Vec3::NEG_Y).length() < 1e-12);
    assert!(down.rotation.is_finite());
}

proptest! {
    #[test]
    fn a_damped_step_never_overshoots(
        from in -100.0..100.0_f64, goal in -100.0..100.0_f64,
        half_life in 0.001..5.0_f64, dt in 0.0..1.0_f64,
    ) {
        let x = damp(Vec3::splat(from), Vec3::splat(goal), half_life, dt).x;
        let (lo, hi) = if from <= goal { (from, goal) } else { (goal, from) };
        prop_assert!(x >= lo - 1e-9 && x <= hi + 1e-9);
    }

    #[test]
    fn a_blend_stays_between_its_ends(t in 0.0..1.0_f64, a in -50.0..50.0_f64, b in -50.0..50.0_f64) {
        let x = at(a).blend(&at(b), t).position.x;
        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
        prop_assert!(x >= lo - 1e-9 && x <= hi + 1e-9);
    }
}

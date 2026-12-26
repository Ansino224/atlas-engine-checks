//! Body parameters (PX-3): gravity scale, damping, sleep, locked axes and a total mass.
#![expect(
    clippy::float_cmp,
    reason = "an untouched speed, a held axis and a default stay bit for bit"
)]

use atlas_jobs::JobSystem;
use atlas_math::{Quat, Real, Vec3};
use atlas_physics::{Axes, BodyDesc, BodyKind, Mass, MassProperties, PhysicsBackend, Shape};

use crate::common::{
    angle_between, cube, ground, per_precision, pyramid, run, tol, weightless, world,
};

fn unit_cube() -> Shape {
    Shape::Box {
        half_extents: Vec3::splat(0.5),
    }
}

/// A dynamic unit cube at `position`, changed by `edit`.
fn body(position: Vec3, edit: impl Fn(&mut BodyDesc)) -> BodyDesc {
    let mut desc = BodyDesc::new(BodyKind::Dynamic, unit_cube(), position);
    edit(&mut desc);
    desc
}

/// How far a cube with `scale` falls in `ticks` from rest (negative: it rises).
fn fall(scale: Real, ticks: u32) -> Real {
    let mut world = world();
    let start = Vec3::new(0.0, 100.0, 0.0);
    let id = world
        .add_body(&body(start, |d| d.gravity_scale = scale))
        .unwrap();
    run(&mut world, ticks);
    start.y - world.body(id).unwrap().position.y
}

#[test]
fn gravity_scale_zero_floats() {
    let mut world = world();
    let start = Vec3::new(0.0, 5.0, 0.0);
    let floating = world
        .add_body(&body(start, |d| d.gravity_scale = 0.0))
        .unwrap();
    run(&mut world, 120);
    let state = world.body(floating).unwrap();
    assert_eq!(state.position, start, "{state:?}");
    assert_eq!(state.linear_velocity, Vec3::ZERO);
    // The scale multiplies gravity: twice the scale, twice the fall; a negative one rises.
    let once = fall(1.0, 30);
    assert!(once > 1.0, "{once}");
    assert!((fall(2.0, 30) / once - 2.0).abs() < tol(1e-9), "double");
    assert!((fall(-0.5, 30) / once + 0.5).abs() < tol(1e-9), "rises");
}

/// The speed of a weightless cube sent at 4 m/s along x (and spun at 4 rad/s about y) with
/// `linear` and `angular` damping, after each second of `seconds`.
fn damped(linear: Real, angular: Real, seconds: usize) -> Vec<(Real, Real)> {
    let mut world = weightless();
    let id = world
        .add_body(&body(Vec3::ZERO, |d| {
            d.linear_velocity = Vec3::new(4.0, 0.0, 0.0);
            d.angular_velocity = Vec3::new(0.0, 4.0, 0.0);
            d.linear_damping = linear;
            d.angular_damping = angular;
        }))
        .unwrap();
    let ticks_per_second = (1.0 / world.settings().dt).round() as u32;
    let mut out = Vec::new();
    for _ in 0..seconds {
        run(&mut world, ticks_per_second);
        let state = world.body(id).unwrap();
        out.push((state.linear_velocity.x, state.angular_velocity.y));
    }
    out
}

/// How far the gyroscopic step of a free spin moves it in two seconds.
fn spin_rounding() -> Real {
    per_precision(1e-9, 1e-3)
}

#[test]
fn linear_damping_slows_a_free_body_exponentially() {
    // Undamped, the speed stays and the spin too (but for a gyroscopic rounding of 1e-12,
    // 3e-4 in f32).
    let still = damped(0.0, 0.0, 2);
    assert!(
        still
            .iter()
            .all(|(v, w)| *v == 4.0 && (*w - 4.0).abs() < spin_rounding()),
        "{still:?}"
    );
    let speeds = damped(1.0, 0.0, 2);
    let (one, two) = (speeds[0].0, speeds[1].0);
    // About 4 e^-1 after one second, and the same ratio in each second: an exponential.
    let expected = 4.0 * (-1.0_f64).exp() as Real;
    assert!((one - expected).abs() < 0.05 * expected, "{one} {expected}");
    assert!((two / one - one / 4.0).abs() < tol(1e-9), "{one} {two}");
    // Linear damping leaves the spin alone; angular damping slows only the spin.
    assert!((speeds[1].1 - 4.0).abs() < spin_rounding(), "{speeds:?}");
    let spin = damped(0.0, 2.0, 1)[0];
    assert_eq!(spin.0, 4.0);
    let expected = 4.0 * (-2.0_f64).exp() as Real;
    assert!((spin.1 - expected).abs() < 0.05 * expected, "{spin:?}");
}

#[test]
fn a_locked_rotation_never_turns() {
    let all = Axes {
        x: true,
        y: true,
        z: true,
    };
    let mut world = weightless();
    let tilt = Quat::from_rotation_z(0.3);
    let locked = world
        .add_body(&body(Vec3::ZERO, |d| {
            d.rotation = tilt;
            d.lock_rotation = all;
        }))
        .unwrap();
    let free = world
        .add_body(&body(Vec3::new(5.0, 0.0, 0.0), |d| d.rotation = tilt))
        .unwrap();
    let push = Vec3::new(300.0, 200.0, 100.0);
    let at = Vec3::new(0.5, 0.3, 0.1);
    world.apply_impulse_at_point(locked, push, at).unwrap();
    world
        .apply_impulse_at_point(free, push, at + Vec3::new(5.0, 0.0, 0.0))
        .unwrap();
    let before = world.body(locked).unwrap().rotation;
    assert!(angle_between(before, tilt) < 1e-6);
    run(&mut world, 60);
    let state = world.body(locked).unwrap();
    // Exactly as it was but for the last bit of Rapier's renormalisation.
    let drift = (state.rotation - before).length();
    assert!(drift < tol(1e-12), "{drift} {state:?}");
    assert_eq!(state.angular_velocity, Vec3::ZERO);
    assert!(state.linear_velocity.x > 0.1, "it still moves: {state:?}");
    assert!(world.body(free).unwrap().angular_velocity.length() > 0.01);

    // One axis left free: the spin stays about it.
    let mut world = weightless();
    let only_y = world
        .add_body(&body(Vec3::ZERO, |d| {
            d.lock_rotation = Axes {
                x: true,
                y: false,
                z: true,
            };
        }))
        .unwrap();
    world.apply_impulse_at_point(only_y, push, at).unwrap();
    run(&mut world, 10);
    let spin = world.body(only_y).unwrap().angular_velocity;
    assert!(
        spin.x == 0.0 && spin.z == 0.0 && spin.y.abs() > 0.01,
        "{spin:?}"
    );

    // A locked position: gravity does not move it along y, the push moves it along x.
    let mut world = self::world();
    let start = Vec3::new(0.0, 5.0, 0.0);
    let held = world
        .add_body(&body(start, |d| {
            d.lock_position = Axes {
                x: false,
                y: true,
                z: false,
            };
            d.linear_velocity = Vec3::new(1.0, 0.0, 0.0);
        }))
        .unwrap();
    run(&mut world, 60);
    let state = world.body(held).unwrap();
    assert_eq!(state.position.y, start.y, "{state:?}");
    assert!(state.position.x > 0.9, "{state:?}");
}

#[test]
fn a_body_that_cannot_sleep_stays_awake() {
    let mut world = world();
    ground(&mut world);
    let sleepy = cube(&mut world, Vec3::new(0.0, 0.5, 0.0));
    let awake = world
        .add_body(&body(Vec3::new(3.0, 0.5, 0.0), |d| d.can_sleep = false))
        .unwrap();
    for _ in 0..300 {
        run(&mut world, 1);
        assert!(!world.body(awake).unwrap().sleeping);
    }
    assert!(world.body(sleepy).unwrap().sleeping, "the default sleeps");
    let rest = world.body(awake).unwrap();
    assert!((rest.position.y - 0.5).abs() < 0.01, "{rest:?}");
}

#[test]
fn a_total_mass_replaces_the_shape_mass() {
    let mut world = weightless();
    let shaped = cube(&mut world, Vec3::ZERO);
    assert!((world.body(shaped).unwrap().mass - 1000.0).abs() < tol(1e-9));
    let light = world
        .add_body(&body(Vec3::new(3.0, 0.0, 0.0), |d| {
            d.mass = Mass::Total(5.0);
        }))
        .unwrap();
    assert!((world.body(light).unwrap().mass - 5.0).abs() < tol(1e-9));
    // Spread over two colliders of different density, the total is still the one given.
    let mut two = BodyDesc::with_colliders(
        BodyKind::Dynamic,
        vec![
            atlas_physics::ColliderDesc::new(unit_cube()),
            atlas_physics::ColliderDesc {
                position: Vec3::new(1.0, 0.0, 0.0),
                ..atlas_physics::ColliderDesc::new(Shape::Sphere { radius: 0.5 })
            },
        ],
        Vec3::new(-3.0, 0.0, 0.0),
    );
    two.colliders[1].material.density = 50.0;
    two.mass = Mass::Total(80.0);
    let pair = world.add_body(&two).unwrap();
    assert!((world.body(pair).unwrap().mass - 80.0).abs() < tol(1e-9));
    // The same impulse moves the light body 200 times faster than the shaped one.
    world.apply_impulse(shaped, Vec3::X).unwrap();
    world.apply_impulse(light, Vec3::X).unwrap();
    let ratio = world.body(light).unwrap().linear_velocity.x
        / world.body(shaped).unwrap().linear_velocity.x;
    assert!((ratio - 200.0).abs() < tol(1e-6), "{ratio}");
}

#[test]
fn bad_body_parameters_are_coded_errors() {
    let mut world = world();
    let bad: [&dyn Fn(&mut BodyDesc); 7] = [
        &|d| d.gravity_scale = Real::NAN,
        &|d| d.gravity_scale = Real::INFINITY,
        &|d| d.linear_damping = -0.1,
        &|d| d.angular_damping = Real::NAN,
        &|d| d.mass = Mass::Total(0.0),
        &|d| d.mass = Mass::Total(-1.0),
        &|d| d.mass = Mass::Total(Real::NAN),
    ];
    for (i, edit) in bad.iter().enumerate() {
        let error = world.add_body(&body(Vec3::ZERO, edit)).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-PHYS-0002", "case {i}");
    }
    // A total mass on a body made only of sensors has nothing to spread over.
    let mut sensors = body(Vec3::ZERO, |d| d.mass = Mass::Total(1.0));
    sensors.colliders[0].sensor = true;
    assert_eq!(
        world.add_body(&sensors).unwrap_err().code().to_string(),
        "ATL-PHYS-0002"
    );
    // Nor does one over solid colliders whose density is 0 (no shape mass to scale).
    let mut empty = body(Vec3::ZERO, |d| d.mass = Mass::Total(1.0));
    empty.colliders[0].material.density = 0.0;
    assert_eq!(
        world.add_body(&empty).unwrap_err().code().to_string(),
        "ATL-PHYS-0002"
    );
    // An explicit inertia frame that is finite but not a unit quaternion is refused too.
    let tilted = body(Vec3::ZERO, |d| {
        d.mass = Mass::Explicit(MassProperties {
            mass: 1.0,
            center_of_mass: Vec3::ZERO,
            principal_inertia: Vec3::ONE,
            inertia_frame: Quat::from_xyzw(0.0, 0.0, 0.0, 2.0),
        });
    });
    assert_eq!(
        world.add_body(&tilted).unwrap_err().code().to_string(),
        "ATL-PHYS-0002"
    );
    // Zero damping and a negative gravity scale are values, not errors.
    world
        .add_body(&body(Vec3::ZERO, |d| {
            d.linear_damping = 0.0;
            d.gravity_scale = -3.0;
        }))
        .unwrap();
}

#[test]
fn the_body_defaults_are_the_design_defaults() {
    let desc = BodyDesc::new(BodyKind::Dynamic, unit_cube(), Vec3::ZERO);
    assert_eq!(desc.mass, Mass::FromShape);
    assert_eq!(desc.gravity_scale, 1.0);
    assert_eq!(desc.linear_damping, 0.0);
    assert_eq!(desc.angular_damping, 0.0);
    assert!(desc.can_sleep);
    assert_eq!(desc.lock_position, Axes::default());
    assert_eq!(desc.lock_rotation, Axes::default());
    assert_eq!(
        Axes::default(),
        Axes {
            x: false,
            y: false,
            z: false
        }
    );
}

/// The scene of the PX-1 golden (`materials.rs`): a pile of cubes, a ball and a slider, with
/// `edit` applied to the ball and the slider; the hash after 180 ticks.
fn mixed_scene_hash(edit: impl Fn(&mut BodyDesc)) -> u64 {
    let mut world = world();
    pyramid(&mut world, 3);
    let mut ball = BodyDesc::new(
        BodyKind::Dynamic,
        Shape::Sphere { radius: 0.4 },
        Vec3::new(0.6, 6.0, 0.1),
    );
    ball.colliders[0].material.friction = 0.2;
    ball.colliders[0].material.restitution = 0.7;
    edit(&mut ball);
    world.add_body(&ball).unwrap();
    let mut slider = BodyDesc::new(
        BodyKind::Dynamic,
        Shape::Box {
            half_extents: Vec3::new(0.5, 0.2, 0.5),
        },
        Vec3::new(-6.0, 0.21, 3.0),
    );
    slider.linear_velocity = Vec3::new(4.0, 0.0, 0.0);
    slider.colliders[0].material.friction = 0.9;
    slider.colliders[0].material.restitution = 0.2;
    edit(&mut slider);
    world.add_body(&slider).unwrap();
    run(&mut world, 180);
    world.state_hash()
}

/// The PX-1 golden of the same scene (f64, Rapier 0.36.1, main at 0323db1e).
const BEFORE_PX1: u64 = 0xfa3a_8198_5b74_a2c0; // fixed: the golden of main before PX-1

#[test]
fn default_body_parameters_keep_the_state_hash() {
    let reference = mixed_scene_hash(|_| {});
    if Real::MANTISSA_DIGITS > f32::MANTISSA_DIGITS {
        assert_eq!(reference, BEFORE_PX1, "{reference:#x}");
    }
    let spelled = mixed_scene_hash(|d| {
        d.gravity_scale = 1.0;
        d.linear_damping = 0.0;
        d.angular_damping = 0.0;
        d.can_sleep = true;
        d.lock_position = Axes::default();
        d.lock_rotation = Axes::default();
    });
    assert_eq!(spelled, reference);
    // Each parameter reaches the simulation: another value gives another hash.
    let changed: [&dyn Fn(&mut BodyDesc); 6] = [
        &|d| d.gravity_scale = 0.5,
        &|d| d.linear_damping = 0.5,
        &|d| d.angular_damping = 0.5,
        &|d| {
            d.lock_rotation = Axes {
                x: false,
                y: true,
                z: false,
            }
        },
        &|d| {
            d.lock_position = Axes {
                x: false,
                y: false,
                z: true,
            }
        },
        &|d| d.mass = Mass::Total(3.0),
    ];
    for (i, edit) in changed.iter().enumerate() {
        assert_ne!(mixed_scene_hash(edit), reference, "parameter {i}");
    }
    // The same hash at 1 and 4 threads, with parameters other than the defaults.
    let other = |d: &mut BodyDesc| {
        d.gravity_scale = 0.7;
        d.linear_damping = 0.3;
        d.angular_damping = 0.2;
        d.can_sleep = false;
    };
    let once = mixed_scene_hash(other);
    for threads in [1, 4] {
        let jobs = JobSystem::new(threads).unwrap();
        let mut hashes = vec![0_u64; 4];
        jobs.parallel_for_each_mut(&mut hashes, |hash| *hash = mixed_scene_hash(other));
        assert!(hashes.iter().all(|h| *h == once), "{threads} threads");
    }
}

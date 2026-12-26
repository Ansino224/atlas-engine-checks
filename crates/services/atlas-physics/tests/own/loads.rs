//! Loads for the next step ([`BodyLoad`]): what fields, wind, water and thrusters give a body.

use atlas_math::{Quat, Real, Vec3};
use atlas_physics::own::OwnBackend;
use atlas_physics::{BodyDesc, BodyId, BodyKind, BodyLoad, PhysicsBackend, PhysicsSettings};

use crate::common::{ball, boxed, dynamic, ground, pile, place, run, tol, weightless, world};

fn load() -> BodyLoad {
    BodyLoad::default()
}

fn speeds(world: &OwnBackend, body: BodyId) -> (Vec3, Vec3) {
    let state = world.body(body).unwrap();
    (state.linear_velocity, state.angular_velocity)
}

/// The length of a substep.
fn substep(world: &OwnBackend) -> Real {
    let settings = world.settings();
    settings.dt / Real::from(settings.solver.substeps as u16)
}

/// The state hash after each of `steps`, with `work` before it.
fn hashes(world: &mut OwnBackend, steps: u16, mut work: impl FnMut(&mut OwnBackend)) -> Vec<u64> {
    (0..steps)
        .map(|_| {
            work(world);
            world.step().unwrap();
            world.state_hash()
        })
        .collect()
}

/// The hashes of the scenes without loads are pinned in `parts.rs`; here gravity comes as an
/// acceleration for each body instead, and every bit is the same.
#[test]
fn one_gravity_gives_the_hash_it_had() {
    let mut had = world();
    pile(&mut had);
    let had = hashes(&mut had, 180, |_| {});
    let mut each = weightless();
    let bodies = pile(&mut each);
    let pull = load().with_acceleration(PhysicsSettings::default().gravity);
    let loads: Vec<_> = bodies.into_iter().map(|body| (body, pull)).collect();
    let each = hashes(&mut each, 180, |world| world.add_loads(&loads).unwrap());
    assert_eq!(had, each);
}

/// Two centres that each pull their own body with 5 m/s² from where it is.
#[test]
fn two_bodies_fall_to_two_centres() {
    let mut world = weightless();
    let centres = [-20.0 * Vec3::X, Vec3::new(10.0, 15.0, 0.0)];
    let starts = [-10.0 * Vec3::X, Vec3::new(10.0, 5.0, 0.0)];
    let bodies = starts.map(|at| dynamic(&mut world, ball(0.5), at));
    for _ in 0..60 {
        let loads = [0, 1].map(|i| {
            let to = (centres[i] - place(&world, bodies[i])).normalize();
            (bodies[i], load().with_acceleration(5.0 * to))
        });
        world.add_loads(&loads).unwrap();
        world.step().unwrap();
    }
    // 600 substeps of the semi-implicit rule: half a substep more than the parabola.
    let fallen = 0.5 * 5.0 * (1.0 + 1.0 / 600.0);
    for i in 0..2 {
        let wanted = starts[i] + fallen * (centres[i] - starts[i]).normalize();
        let off = place(&world, bodies[i]).distance(wanted);
        assert!(off < tol(1e-6, 1e-3), "{i}: {off}");
    }
}

/// Drags from a breath to far more than the mass of the leaf can answer, from rest and from
/// faster than the wind.
#[test]
fn a_large_drag_never_overshoots() {
    let (wind, spin) = (20.0, 3.0);
    let round = 8.0 * Real::EPSILON;
    for drag in [0.01, 1.0, 1.0e3, 1.0e6, 1.0e12] {
        for start in [0.0, 2.0] {
            let mut world = weightless();
            let leaf = dynamic(&mut world, ball(0.02), Vec3::ZERO);
            let from = (start * wind * Vec3::X, start * spin * Vec3::Y);
            world.set_velocity(leaf, from.0, from.1).unwrap();
            let blow = load()
                .with_drag(drag, wind * Vec3::X)
                .with_angular_drag(drag, spin * Vec3::Y);
            let mut before = [1.0, 1.0];
            for step in 0..60 {
                world.add_loads(&[(leaf, blow)]).unwrap();
                world.step().unwrap();
                let (linear, angular) = speeds(&world, leaf);
                // The part of the way to the wind that is left: 1 at first, never below 0.
                let left = [
                    (linear.x / wind - 1.0) / (start - 1.0),
                    (angular.y / spin - 1.0) / (start - 1.0),
                ];
                for (left, before) in left.into_iter().zip(before) {
                    assert!(left >= -round, "{drag}, step {step}: passed, {left}");
                    assert!(left <= before + round, "{drag}, step {step}: back, {left}");
                }
                before = left;
            }
            if drag >= 1.0 {
                assert!(before.iter().all(|left| *left < 1e-5), "{drag}: {before:?}");
            }
        }
    }
}

/// The rule of a drag, substep by substep: divided by one plus drag over mass times the substep,
/// beside the damping of the body.
#[test]
fn a_drag_is_divided_by_the_mass_and_adds_to_the_damping() {
    let mut world = weightless();
    let mut desc = BodyDesc::new(BodyKind::Dynamic, ball(0.5), Vec3::ZERO);
    desc.linear_damping = 0.5;
    desc.angular_damping = 0.25;
    let body = world.add_body(&desc).unwrap();
    let from = (8.0 * Vec3::X, 4.0 * Vec3::Y);
    world.set_velocity(body, from.0, from.1).unwrap();
    let mass = world.body(body).unwrap().mass;
    let inertia = 0.4 * mass * 0.25;
    let drag = load()
        .with_drag(3.0 * mass, Vec3::ZERO)
        .with_angular_drag(2.0 * inertia, Vec3::ZERO);
    world.add_loads(&[(body, drag)]).unwrap();
    world.step().unwrap();
    let h = substep(&world);
    let (linear, angular) = speeds(&world, body);
    let wanted = |speed: Real, rate: Real| (0..10).fold(speed, |v, _| v / (1.0 + h * rate));
    assert!((linear.x - wanted(8.0, 3.5)).abs() < tol(1e-12, 1e-5));
    assert!((angular.y - wanted(4.0, 2.25)).abs() < tol(1e-12, 1e-5));
}

/// A long box in a medium that turns about no axis of the box takes its spin, however large the
/// drag.
#[test]
fn a_turning_medium_takes_a_long_box_with_it() {
    let spin = Vec3::new(1.0, -2.0, 0.5);
    for drag in [1.0e3, 1.0e6, 1.0e12] {
        let mut world = weightless();
        let plank = dynamic(&mut world, boxed(1.0, 0.1, 0.3), Vec3::ZERO);
        let stir = load().with_angular_drag(drag, spin);
        for step in 0..60 {
            world.add_loads(&[(plank, stir)]).unwrap();
            world.step().unwrap();
            let (linear, angular) = speeds(&world, plank);
            assert_eq!(linear, Vec3::ZERO);
            let most = 1.5 * spin.length();
            assert!(angular.length() < most, "{drag}, step {step}: {angular}");
        }
        let (_, angular) = speeds(&world, plank);
        assert!(angular.distance(spin) < 1e-3, "{drag}: {angular}");
    }
}

#[test]
fn a_body_falls_at_the_speed_its_drag_allows() {
    let mut world = world();
    let body = dynamic(&mut world, ball(0.5), Vec3::ZERO);
    let mass = world.body(body).unwrap().mass;
    let air = load().with_drag(2.0 * mass, Vec3::ZERO);
    for _ in 0..1200 {
        world.add_loads(&[(body, air)]).unwrap();
        world.step().unwrap();
    }
    let (linear, _) = speeds(&world, body);
    assert!((linear.y + 9.81 / 2.0).abs() < tol(1e-9, 1e-3), "{linear}");
}

#[test]
fn a_torque_turns_the_body() {
    let mut world = weightless();
    let round = dynamic(&mut world, ball(0.5), Vec3::ZERO);
    // A box turned by a quarter about z: its long side points up.
    let mut desc = BodyDesc::new(BodyKind::Dynamic, boxed(1.0, 0.1, 0.1), 9.0 * Vec3::X);
    desc.rotation = Quat::from_xyzw(0.0, 0.0, 1.0, 1.0).normalize();
    let long = world.add_body(&desc).unwrap();
    let mass = |body| world.body(body).unwrap().mass;
    let ball_inertia = 0.4 * mass(round) * 0.25;
    let thin_inertia = mass(long) / 3.0 * (0.01 + 0.01);
    let turn = |inertia: Real| load().with_torque(120.0 * inertia * Vec3::Y);
    let loads = [(round, turn(ball_inertia)), (long, turn(thin_inertia))];
    world.add_loads(&loads).unwrap();
    world.step().unwrap();
    for body in [round, long] {
        let (linear, angular) = speeds(&world, body);
        assert_eq!(linear, Vec3::ZERO);
        assert!(
            angular.distance(2.0 * Vec3::Y) < tol(1e-9, 1e-4),
            "{angular}"
        );
        let turned = world.body(body).unwrap().rotation;
        assert!(turned.y > 0.0, "{turned}");
    }
}

/// Held over the substeps of one step, and gone after it.
#[test]
fn a_load_lasts_one_step() {
    let mut world = weightless();
    let body = dynamic(&mut world, ball(0.5), Vec3::ZERO);
    let mass = world.body(body).unwrap().mass;
    let all = load()
        .with_acceleration(60.0 * Vec3::X)
        .with_force(120.0 * mass * Vec3::Y)
        .with_torque(mass * Vec3::Z)
        .with_drag(mass, Vec3::Z)
        .with_angular_drag(mass, Vec3::X);
    world.add_loads(&[(body, all)]).unwrap();
    world.step().unwrap();
    let after = speeds(&world, body);
    assert!(after.0.cmpgt(Vec3::ZERO).all(), "{after:?}");
    assert!(after.1.x > 0.0 && after.1.z > 0.0, "{after:?}");
    run(&mut world, 5);
    assert_eq!(speeds(&world, body), after);
}

#[test]
fn an_acceleration_a_force_and_apply_force_add() {
    let mut world = weightless();
    let body = dynamic(&mut world, ball(0.5), Vec3::ZERO);
    let mass = world.body(body).unwrap().mass;
    world.apply_force(body, 60.0 * mass * Vec3::X).unwrap();
    let push = load().with_force(60.0 * mass * Vec3::X);
    let pull = load().with_acceleration(60.0 * Vec3::X);
    world.add_loads(&[(body, push), (body, pull)]).unwrap();
    world.step().unwrap();
    let (linear, _) = speeds(&world, body);
    assert!(linear.distance(3.0 * Vec3::X) < tol(1e-9, 1e-4), "{linear}");
}

/// Wind and water at once: the body ends at the mean of their speeds, weighed by their drags.
#[test]
fn two_media_on_one_body_add() {
    let mut world = weightless();
    let body = dynamic(&mut world, boxed(0.5, 0.2, 0.3), Vec3::ZERO);
    let mass = world.body(body).unwrap().mass;
    let wind = load()
        .with_drag(mass, 12.0 * Vec3::X)
        .with_angular_drag(mass, 3.0 * Vec3::Y);
    let water = load()
        .with_drag(5.0 * mass, -3.0 * Vec3::Z)
        .with_angular_drag(2.0 * mass, -6.0 * Vec3::Y);
    for _ in 0..600 {
        world.add_loads(&[(body, wind), (body, water)]).unwrap();
        world.step().unwrap();
    }
    let (linear, angular) = speeds(&world, body);
    let wanted = Vec3::new(12.0, 0.0, -15.0) / 6.0;
    assert!(linear.distance(wanted) < tol(1e-9, 1e-4), "{linear}");
    assert!(
        angular.distance(-3.0 * Vec3::Y) < tol(1e-9, 1e-4),
        "{angular}"
    );
}

/// Loads of every kind for the bodies of a pile, some with more than one.
fn mixed(bodies: &[BodyId]) -> Vec<(BodyId, BodyLoad)> {
    let of = |(i, &body): (usize, &BodyId)| {
        let x = Real::from(i as u8);
        let field = load().with_acceleration(Vec3::new(0.1 * x, -0.2, 0.3));
        let wind = load()
            .with_drag(20.0 * x, Vec3::new(4.0, 0.0, -1.0))
            .with_angular_drag(0.7 * x, Vec3::Y);
        let engine = load()
            .with_force(Vec3::new(0.0, 30.0 * x, 7.0))
            .with_torque(Vec3::new(3.0, 0.0, -x));
        [(body, field), (body, wind), (body, engine)]
    };
    let mut loads: Vec<_> = bodies.iter().enumerate().flat_map(of).collect();
    // A body is loaded again after the others.
    loads.extend_from_within(..7);
    loads
}

#[test]
fn many_loads_in_one_call_equal_one_by_one() {
    let run = |many: bool| {
        let mut world = world();
        let bodies = pile(&mut world);
        let loads = mixed(&bodies);
        hashes(&mut world, 90, |world| {
            if many {
                world.add_loads(&loads).unwrap();
            } else {
                for one in &loads {
                    world.add_loads(std::slice::from_ref(one)).unwrap();
                }
            }
        })
    };
    assert_eq!(run(true), run(false));
}

#[test]
fn a_loaded_pile_has_one_hash_at_any_number_of_threads() {
    let run = |threads: usize| {
        let mut world = OwnBackend::with_threads(PhysicsSettings::default(), threads).unwrap();
        let bodies = pile(&mut world);
        let loads = mixed(&bodies);
        hashes(&mut world, 120, |world| world.add_loads(&loads).unwrap())
    };
    let one = run(1);
    for threads in [2, 4, 8] {
        assert_eq!(one, run(threads), "{threads} threads");
    }
}

/// A body that comes or goes between a load and its step takes nobody's load.
#[test]
fn a_load_stays_with_its_body() {
    let mut world = weightless();
    let bodies = [0.0, 3.0, 6.0].map(|x| dynamic(&mut world, ball(0.5), x * Vec3::X));
    let loads = [1.0, 2.0, 3.0].map(|a| load().with_acceleration(60.0 * a * Vec3::Y));
    let loads: Vec<_> = bodies.into_iter().zip(loads).collect();
    world.add_loads(&loads).unwrap();
    world.remove_body(bodies[0]).unwrap();
    let late = dynamic(&mut world, ball(0.5), 9.0 * Vec3::X);
    world.step().unwrap();
    for (body, speed) in [(bodies[1], 2.0), (bodies[2], 3.0), (late, 0.0)] {
        let (linear, _) = speeds(&world, body);
        let off = (linear.y - speed).abs();
        assert!(off < tol(1e-9, 1e-4), "{linear}, not {speed}");
    }
}

#[test]
fn a_load_moves_only_dynamic_bodies() {
    let mut world = weightless();
    let all = load()
        .with_acceleration(Vec3::X)
        .with_force(Vec3::X)
        .with_torque(Vec3::X)
        .with_drag(1.0, Vec3::X)
        .with_angular_drag(1.0, Vec3::X);
    for kind in [BodyKind::Static, BodyKind::Kinematic] {
        let body = BodyDesc::new(kind, ball(0.5), Vec3::ZERO);
        let body = world.add_body(&body).unwrap();
        world.add_loads(&[(body, all)]).unwrap();
        world.step().unwrap();
        assert_eq!(place(&world, body), Vec3::ZERO);
        assert_eq!(speeds(&world, body), (Vec3::ZERO, Vec3::ZERO));
    }
}

/// One bad load, or one unknown body, and none of the call counts.
#[test]
fn a_bad_load_is_a_coded_error_and_adds_nothing() {
    let mut world = weightless();
    let body = dynamic(&mut world, ball(0.5), Vec3::ZERO);
    let gone = dynamic(&mut world, ball(0.5), 9.0 * Vec3::X);
    world.remove_body(gone).unwrap();
    let nan = Vec3::new(0.0, Real::NAN, 0.0);
    let good = (body, load().with_force(Vec3::X));
    let bad = [
        load().with_acceleration(nan),
        load().with_force(nan),
        load().with_torque(nan),
        load().with_drag(1.0, nan),
        load().with_drag(-1.0, Vec3::X),
        load().with_drag(Real::INFINITY, Vec3::X),
        load().with_drag(Real::NAN, Vec3::X),
        load().with_angular_drag(1.0, nan),
        load().with_angular_drag(-1.0, Vec3::X),
    ];
    for (i, bad) in bad.into_iter().enumerate() {
        let error = world.add_loads(&[good, (body, bad)]).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-PHYS-0002", "load {i}");
    }
    let error = world.add_loads(&[good, (gone, load())]).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PHYS-0001");
    world.step().unwrap();
    assert_eq!(speeds(&world, body), (Vec3::ZERO, Vec3::ZERO));
}

/// A load too great to calculate with harms its own body only.
#[test]
fn a_load_that_overflows_harms_not_even_what_it_touches() {
    let most = Real::MAX * Vec3::X;
    let loads = [
        load().with_acceleration(most),
        load().with_force(most),
        load().with_torque(most),
        load().with_drag(Real::MAX, most),
        load().with_angular_drag(Real::MAX, most),
    ];
    for (i, load) in loads.into_iter().enumerate() {
        let mut world = world();
        ground(&mut world);
        let wild = dynamic(&mut world, ball(0.05), Vec3::new(0.0, 0.05, 0.0));
        let calm = dynamic(&mut world, boxed(0.5, 0.5, 0.5), Vec3::new(0.0, 0.6, 0.0));
        world.add_loads(&[(wild, load)]).unwrap();
        run(&mut world, 120);
        let state = world.body(calm).unwrap();
        assert!((state.position.y - 0.5).abs() < 5e-3, "load {i}: {state:?}");
    }
}

//! Loads for the next step ([`BodyLoad`]) on Rapier: the calls and the results of our own backend
//! (`tests/own/loads.rs`), and what a load means for a body asleep.

use atlas_math::{Quat, Real, Vec3};
use atlas_physics::rapier::RapierBackend;
use atlas_physics::{
    Axes, BodyDesc, BodyId, BodyKind, BodyLoad, PhysicsBackend, Shape, TeleportVelocity,
};

use crate::common::{cube, ground, per_precision, run, tol, weightless, world};

fn load() -> BodyLoad {
    BodyLoad::default()
}

fn speeds(world: &RapierBackend, body: BodyId) -> (Vec3, Vec3) {
    let state = world.body(body).unwrap();
    (state.linear_velocity, state.angular_velocity)
}

fn asleep(world: &RapierBackend, body: BodyId) -> bool {
    world.body(body).unwrap().sleeping
}

fn step_with(world: &mut RapierBackend, body: BodyId, load: BodyLoad, steps: u32) {
    for _ in 0..steps {
        world.add_loads(&[(body, load)]).unwrap();
        world.step().unwrap();
    }
}

/// A cube of 1 000 kg takes each part of a load as the formulas say, for one step.
#[test]
fn rapier_answers_the_same_calls() {
    let inertia = 1000.0 / 6.0;
    let near = |a: Vec3, b: Vec3| assert!(a.distance(b) < tol(1e-9), "{a}, not {b}");
    let one = |loads: &[BodyLoad]| {
        let mut world = weightless();
        let body = cube(&mut world, Vec3::ZERO);
        world
            .set_velocity(body, 2.0 * Vec3::Z, 0.5 * Vec3::Z)
            .unwrap();
        let loads: Vec<_> = loads.iter().map(|&load| (body, load)).collect();
        world.add_loads(&loads).unwrap();
        world.step().unwrap();
        let after = speeds(&world, body);
        world.step().unwrap();
        let later = speeds(&world, body);
        near(later.0, after.0);
        near(later.1, after.1);
        after
    };
    let pull = load().with_acceleration(60.0 * Vec3::X);
    near(one(&[pull]).0, Vec3::new(1.0, 0.0, 2.0));
    let push = load().with_force(60_000.0 * Vec3::Y);
    near(one(&[pull, push]).0, Vec3::new(1.0, 1.0, 2.0));
    let turn = load().with_torque(6.0 * inertia * Vec3::Z);
    near(one(&[turn, turn]).1, 0.7 * Vec3::Z);
    // A drag of as much as the mass a step halves the way to the medium.
    let wind = load().with_drag(60_000.0, 4.0 * Vec3::X);
    near(one(&[wind]).0, Vec3::new(2.0, 0.0, 1.0));
    let stir = load().with_angular_drag(60.0 * inertia, 1.5 * Vec3::Z);
    near(one(&[stir]).1, Vec3::Z);
    // Two media, and a force that adds to both.
    let water = load().with_drag(120_000.0, -2.0 * Vec3::X);
    near(one(&[wind, water, push]).0, Vec3::new(0.0, 0.25, 0.5));
}

#[test]
fn a_large_drag_never_overshoots() {
    for drag in [1.0e3, 1.0e6, 1.0e12] {
        let mut world = weightless();
        let shape = Shape::Box {
            half_extents: Vec3::new(0.2, 0.02, 0.1),
        };
        let leaf = BodyDesc::new(BodyKind::Dynamic, shape, Vec3::ZERO);
        let leaf = world.add_body(&leaf).unwrap();
        let (wind, spin) = (20.0 * Vec3::X, Vec3::new(1.0, -2.0, 0.5));
        let blow = load().with_drag(drag, wind).with_angular_drag(drag, spin);
        let mut gone = 0.0;
        for step in 0..60 {
            step_with(&mut world, leaf, blow, 1);
            let state = world.body(leaf).unwrap();
            let speed = state.linear_velocity.x;
            assert!(
                speed <= 20.0 * (1.0 + 8.0 * Real::EPSILON),
                "{drag}: {speed}"
            );
            assert!(state.angular_velocity.length() < 1.5 * spin.length());
            // The place moves no faster than the wind either.
            let way = state.position.x - gone;
            let most = 20.0 / 60.0 + per_precision(1e-9, 1e-4);
            assert!((0.0..=most).contains(&way), "{drag}, step {step}: {way}");
            gone = state.position.x;
        }
        let (linear, angular) = speeds(&world, leaf);
        assert!(linear.distance(wind) < 1e-3, "{drag}: {linear}");
        // Rapier's gyroscopic turn of one step comes after the drag of that step.
        assert!(angular.distance(spin) < 0.05, "{drag}: {angular}");
    }
}

/// Gravity and `apply_force` count in the drag: the body falls at the speed where they balance.
#[test]
fn a_body_falls_at_the_speed_its_drag_allows() {
    let mut world = world();
    let body = cube(&mut world, Vec3::ZERO);
    for _ in 0..1200 {
        world.apply_force(body, 1000.0 * Vec3::X).unwrap();
        step_with(&mut world, body, load().with_drag(2000.0, Vec3::ZERO), 1);
    }
    let (linear, _) = speeds(&world, body);
    let wanted = Vec3::new(0.5, -9.81 / 2.0, 0.0);
    assert!(
        linear.distance(wanted) < per_precision(1e-9, 1e-3),
        "{linear}"
    );
}

#[test]
fn a_locked_axis_stays_locked_under_a_load() {
    let mut world = weightless();
    let half_extents = Vec3::new(0.5, 0.2, 0.3);
    let mut desc = BodyDesc::new(BodyKind::Dynamic, Shape::Box { half_extents }, Vec3::ZERO);
    desc.rotation = Quat::from_xyzw(0.3, 0.1, 0.2, 1.0).normalize();
    desc.lock_position.x = true;
    desc.lock_rotation = Axes {
        x: true,
        y: true,
        z: false,
    };
    let body = world.add_body(&desc).unwrap();
    let blow = load()
        .with_drag(1.0e9, Vec3::ONE)
        .with_angular_drag(1.0e9, Vec3::ONE);
    step_with(&mut world, body, blow, 30);
    let (linear, angular) = speeds(&world, body);
    assert!(linear.distance(Vec3::new(0.0, 1.0, 1.0)) < 1e-3, "{linear}");
    assert!(angular.distance(Vec3::Z) < 1e-3, "{angular}");
}

/// The gyroscopic turn of a tilted body that spins about its free axis must not reach the others.
#[test]
fn a_locked_rotation_stays_locked_while_the_body_spins() {
    let mut world = weightless();
    let half_extents = Vec3::new(0.5, 0.2, 0.3);
    let mut desc = BodyDesc::new(BodyKind::Dynamic, Shape::Box { half_extents }, Vec3::ZERO);
    desc.rotation = Quat::from_xyzw(0.3, 0.1, 0.2, 1.0).normalize();
    desc.angular_velocity = 3.0 * Vec3::Z;
    desc.lock_rotation = Axes {
        x: true,
        y: true,
        z: false,
    };
    let body = world.add_body(&desc).unwrap();
    run(&mut world, 60);
    let (_, angular) = speeds(&world, body);
    assert!(angular.distance(3.0 * Vec3::Z) < tol(1e-9), "{angular}");
}

/// A cube asleep on the ground under `load`, given before every step.
fn sleeper(load: BodyLoad) -> (RapierBackend, BodyId) {
    let mut world = weightless();
    ground(&mut world);
    let body = cube(&mut world, Vec3::new(0.0, 0.5, 0.0));
    step_with(&mut world, body, load, 400);
    assert!(asleep(&world, body), "a steady load lets a body sleep");
    (world, body)
}

/// What a planet and still water give a body at rest, the same in every step.
fn steady() -> BodyLoad {
    load()
        .with_acceleration(-9.81 * Vec3::Y)
        .with_drag(500.0, Vec3::ZERO)
        .with_angular_drag(50.0, Vec3::ZERO)
}

#[test]
fn a_body_sleeps_under_a_steady_load_and_wakes_when_it_changes() {
    let (mut world, body) = sleeper(steady());
    let mut told = Vec::new();
    world.take_moved(&mut told);
    told.clear();
    step_with(&mut world, body, steady(), 100);
    assert!(asleep(&world, body));
    world.take_moved(&mut told);
    assert!(told.is_empty(), "it rests where it was");
    // Another load wakes it, and acts in the same step.
    step_with(
        &mut world,
        body,
        load().with_acceleration(60.0 * Vec3::Y),
        1,
    );
    let (linear, _) = speeds(&world, body);
    assert!((linear.y - 1.0).abs() < tol(1e-9), "{linear}");
    world.take_moved(&mut told);
    assert_eq!(told, [body]);
}

/// Held against a wall by a wind that stops: nothing pushes it, so it must be looked at again.
#[test]
fn a_body_wakes_when_its_load_ends() {
    let (mut world, body) = sleeper(steady());
    world.step().unwrap();
    assert!(!asleep(&world, body));
    // And the load it slept under is gone with it.
    let place = world.body(body).unwrap().position;
    let up = Vec3::new(0.0, 5.0, 0.0);
    let clear = TeleportVelocity::Clear;
    world
        .set_pose(body, place + up, Quat::IDENTITY, clear)
        .unwrap();
    run(&mut world, 30);
    assert_eq!(speeds(&world, body), (Vec3::ZERO, Vec3::ZERO));
}

/// The load it slept under is known after a restore too: its end wakes the body.
#[test]
fn a_restored_body_wakes_when_its_load_ends() {
    let (mut world, body) = sleeper(steady());
    let saved = world.save_state().unwrap();
    world.restore_state(&saved).unwrap();
    assert!(asleep(&world, body));
    world.step().unwrap();
    assert!(!asleep(&world, body));
}

#[test]
fn a_force_of_nothing_wakes_nobody() {
    let (mut world, body) = sleeper(steady());
    world.apply_force(body, Vec3::ZERO).unwrap();
    step_with(&mut world, body, steady(), 1);
    assert!(asleep(&world, body));
}

/// A call that wakes the body leaves its load as it is: once.
#[test]
fn a_body_woken_by_a_call_has_its_load_once() {
    let (mut world, body) = sleeper(steady());
    let up = Vec3::new(0.0, 9.0, 0.0);
    let clear = TeleportVelocity::Clear;
    world.set_pose(body, up, Quat::IDENTITY, clear).unwrap();
    let pull = load().with_acceleration(-60.0 * Vec3::Y);
    step_with(&mut world, body, pull, 1);
    let (linear, _) = speeds(&world, body);
    assert!(linear.distance(-Vec3::Y) < tol(1e-9), "{linear}");
}

/// Asleep and awake bodies under loads go on after a restore as the world that saved.
#[test]
fn a_restored_world_goes_on_under_the_same_loads() {
    let (mut world, still) = sleeper(steady());
    let flying = cube(&mut world, Vec3::new(5.0, 9.0, 0.0));
    let wind = steady().with_drag(3.0e3, 6.0 * Vec3::X);
    let go = |world: &mut RapierBackend| -> Vec<u64> {
        (0..200)
            .map(|step| {
                if step < 120 {
                    let loads = [(still, steady()), (flying, wind)];
                    world.add_loads(&loads).unwrap();
                }
                world.step().unwrap();
                world.state_hash()
            })
            .collect()
    };
    step_with(&mut world, still, steady(), 1);
    let saved = world.save_state().unwrap();
    let bytes = world.encode_state(&saved).unwrap();
    let first = go(&mut world);
    world.restore_state(&saved).unwrap();
    assert_eq!(first, go(&mut world), "restored in memory");
    let mut other = weightless();
    let read = other.decode_state(&bytes).unwrap();
    other.restore_state(&read).unwrap();
    assert_eq!(first, go(&mut other), "restored from bytes");
}

/// A force given and not stepped is of no state: once restored, it is not there, not for ever.
#[test]
fn a_state_holds_no_load_that_was_not_stepped() {
    let mut world = weightless();
    let body = cube(&mut world, Vec3::ZERO);
    let push = 60_000.0 * Vec3::X;
    world.apply_force(body, push).unwrap();
    world.add_loads(&[(body, load().with_force(push))]).unwrap();
    let saved = world.save_state().unwrap();
    world.restore_state(&saved).unwrap();
    run(&mut world, 3);
    assert_eq!(speeds(&world, body), (Vec3::ZERO, Vec3::ZERO));
}

#[test]
fn a_bad_load_is_a_coded_error_and_adds_nothing() {
    let mut world = weightless();
    let body = cube(&mut world, Vec3::ZERO);
    let gone = cube(&mut world, 5.0 * Vec3::X);
    world.remove_body(gone).unwrap();
    let good = (body, load().with_acceleration(Vec3::X));
    let bad = (body, load().with_drag(-1.0, Vec3::X));
    let error = world.add_loads(&[good, bad]).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PHYS-0002");
    let error = world.add_loads(&[good, (gone, good.1)]).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PHYS-0001");
    // A body that goes, or that nothing moves, takes its load with it.
    let late = cube(&mut world, 5.0 * Vec3::X);
    let floor = ground(&mut world);
    world.add_loads(&[(late, good.1), (floor, good.1)]).unwrap();
    world.remove_body(late).unwrap();
    let after = cube(&mut world, 5.0 * Vec3::X);
    world.step().unwrap();
    for body in [body, after, floor] {
        assert_eq!(speeds(&world, body), (Vec3::ZERO, Vec3::ZERO));
    }
}

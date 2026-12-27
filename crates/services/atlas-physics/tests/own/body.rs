//! Bodies: adding, moving, pushing and removing them.

use atlas_core::Result;
use atlas_math::{Quat, Real, Vec3};
use atlas_physics::own::OwnBackend;
use atlas_physics::{
    BodyDesc, BodyId, BodyKind, Limits, PhysicsBackend, PhysicsSettings, TeleportVelocity,
};

use crate::common::{ball, boxed, dynamic, ground, place, run, tol, weightless, world, GRID};

fn code<T>(result: Result<T>) -> String {
    result.err().unwrap().code().to_string()
}

#[test]
fn a_removed_body_is_unknown_and_its_place_does_not_answer_for_it() {
    let mut world = weightless();
    let bodies: Vec<BodyId> = (0..3_u8)
        .map(|i| dynamic(&mut world, ball(0.4), Real::from(i) * Vec3::X))
        .collect();
    let gone = bodies[0];
    world.remove_body(gone).unwrap();
    let late = dynamic(&mut world, ball(0.4), 9.0 * Vec3::X);
    assert_ne!(late, gone);
    assert_eq!(place(&world, late), 9.0 * Vec3::X);
    assert_eq!(place(&world, bodies[1]), Vec3::X);
    assert_eq!(place(&world, bodies[2]), 2.0 * Vec3::X);
    assert_eq!(code(world.body(gone)), "ATL-PHYS-0001");
    assert_eq!(code(world.remove_body(gone)), "ATL-PHYS-0001");
    assert_eq!(code(world.apply_force(gone, Vec3::X)), "ATL-PHYS-0001");
    assert_eq!(code(world.apply_impulse(gone, Vec3::X)), "ATL-PHYS-0001");
    let pushed = world.set_velocity(gone, Vec3::X, Vec3::X);
    assert_eq!(code(pushed), "ATL-PHYS-0001");
    assert_eq!(code(world.body(BodyId::from_raw(77))), "ATL-PHYS-0001");
    assert_eq!(world.step().unwrap().bodies, 3);
}

#[test]
fn a_force_lasts_one_step_and_an_impulse_is_at_once() {
    let mut world = weightless();
    let body = dynamic(&mut world, ball(0.5), Vec3::ZERO);
    let mass = world.body(body).unwrap().mass;
    let speed = |world: &OwnBackend| world.body(body).unwrap().linear_velocity.x;
    world.apply_impulse(body, mass * Vec3::X).unwrap();
    assert!((speed(&world) - 1.0).abs() < tol(1e-12, 1e-6));
    world.apply_force(body, 60.0 * mass * Vec3::X).unwrap();
    world.apply_force(body, 60.0 * mass * Vec3::X).unwrap();
    run(&mut world, 1);
    assert!((speed(&world) - 3.0).abs() < tol(1e-9, 1e-4));
    run(&mut world, 1);
    assert!((speed(&world) - 3.0).abs() < tol(1e-9, 1e-4));
}

#[test]
fn a_free_body_falls_and_turns_as_the_formulas_say() {
    let mut world = world();
    let mut desc = BodyDesc::new(BodyKind::Dynamic, ball(0.5), 100.0 * Vec3::Y);
    desc.linear_velocity = 2.0 * Vec3::X;
    desc.angular_velocity = 1.5 * Vec3::Y;
    let body = world.add_body(&desc).unwrap();
    desc.gravity_scale = 0.0;
    desc.linear_damping = 1.0;
    desc.angular_damping = 2.0;
    desc.position = 200.0 * Vec3::Y;
    let damped = world.add_body(&desc).unwrap();
    run(&mut world, 60);
    let state = world.body(body).unwrap();
    // 600 substeps of the semi-implicit rule: half a substep more than the parabola.
    let fallen = 0.5 * 9.81 * (1.0 + 1.0 / 600.0);
    let low = state.position.y - (100.0 - fallen);
    // A place is told to the nearest point of its grid.
    assert!(low.abs() < tol(0.51 * GRID, 1e-3), "{state:?}");
    assert!((state.position.x - 2.0).abs() < tol(1e-9, 1e-4));
    let turned = Quat::from_rotation_y(1.5);
    assert!(state.rotation.angle_between(turned) < tol(1e-5, 1e-3));
    let state = world.body(damped).unwrap();
    let left = |rate: f64| (-rate).exp() as Real;
    assert!((state.linear_velocity.x / (2.0 * left(1.0)) - 1.0).abs() < 2e-3);
    assert!((state.angular_velocity.y / (1.5 * left(2.0)) - 1.0).abs() < 5e-3);
    assert!((state.position.y - 200.0).abs() < tol(1e-12, 1e-6));
}

#[test]
fn bad_values_are_coded_errors_and_change_nothing() {
    let mut world = weightless();
    let body = dynamic(&mut world, ball(0.5), Vec3::ZERO);
    let platform = BodyDesc::new(BodyKind::Kinematic, ball(0.5), 9.0 * Vec3::X);
    let platform = world.add_body(&platform).unwrap();
    let hash = world.state_hash();
    let nan = Vec3::new(0.0, Real::NAN, 0.0);
    let long = Quat::from_xyzw(0.0, 0.0, 0.0, 2.0);
    let turn = Quat::IDENTITY;
    let keep = TeleportVelocity::Keep;
    let results = [
        world.set_velocity(body, nan, Vec3::ZERO),
        world.set_velocity(body, Vec3::ZERO, nan),
        world.set_pose(body, nan, turn, keep),
        world.set_pose(body, Vec3::ZERO, long, keep),
        world.apply_force(body, nan),
        world.apply_impulse(body, nan),
        world.apply_impulse_at_point(body, nan, Vec3::ZERO),
        world.apply_impulse_at_point(body, Vec3::ZERO, nan),
        world.set_kinematic_target(body, Vec3::ZERO, turn),
        world.set_kinematic_target(platform, nan, turn),
        world.set_kinematic_target(platform, Vec3::ZERO, long),
    ];
    for (i, result) in results.into_iter().enumerate() {
        assert_eq!(code(result), "ATL-PHYS-0002", "call {i}");
    }
    assert_eq!(world.state_hash(), hash);
    let mut empty = BodyDesc::new(BodyKind::Dynamic, ball(0.5), Vec3::ZERO);
    empty.colliders[0].material.density = 0.0;
    assert_eq!(code(world.add_body(&empty)), "ATL-PHYS-0002");
    let none = OwnBackend::with_threads(PhysicsSettings::default(), 0);
    assert_eq!(code(none), "ATL-PHYS-0002");
}

#[test]
fn a_teleport_arrives_and_a_box_left_without_its_floor_falls() {
    let mut world = world();
    ground(&mut world);
    let cube = boxed(0.5, 0.5, 0.5);
    let low = dynamic(&mut world, cube.clone(), Vec3::new(0.0, 0.5, 0.0));
    let high = dynamic(&mut world, cube, Vec3::new(0.0, 1.5, 0.0));
    run(&mut world, 30);
    world.set_velocity(low, Vec3::X, Vec3::Y).unwrap();
    let there = Vec3::new(5.0, 3.0, 0.0);
    let turn = Quat::from_rotation_y(0.3);
    let clear = TeleportVelocity::Clear;
    world.set_pose(low, there, turn, clear).unwrap();
    let state = world.body(low).unwrap();
    assert_eq!((state.position, state.rotation), (there, turn));
    assert_eq!(state.linear_velocity, Vec3::ZERO);
    assert_eq!(state.angular_velocity, Vec3::ZERO);
    run(&mut world, 90);
    assert!((place(&world, high).y - 0.5).abs() < 2e-3);
}

#[test]
fn the_bodies_that_moved_are_told_once() {
    let mut world = world();
    let floor = ground(&mut world);
    let body = dynamic(&mut world, ball(0.5), Vec3::new(0.0, 5.0, 0.0));
    let told = |world: &mut OwnBackend| {
        let mut out = Vec::new();
        world.take_moved(&mut out);
        out
    };
    assert_eq!(told(&mut world), [floor, body]);
    assert_eq!(told(&mut world), []);
    run(&mut world, 3);
    assert_eq!(told(&mut world), [body], "the ground rests where it was");
    let clear = TeleportVelocity::Clear;
    let down = -3.0 * Vec3::Y;
    world.set_pose(floor, down, Quat::IDENTITY, clear).unwrap();
    assert_eq!(told(&mut world), [floor]);
    world.set_velocity(body, Vec3::X, Vec3::ZERO).unwrap();
    world.remove_body(body).unwrap();
    let late = dynamic(&mut world, ball(0.5), Vec3::ZERO);
    assert_eq!(told(&mut world), [late], "a removed body is not told");
}

#[test]
fn a_world_past_its_limits_says_so() {
    let step = |max_bodies, max_contact_pairs| {
        let limits = Limits {
            max_bodies,
            max_contact_pairs,
        };
        let settings = PhysicsSettings {
            limits,
            ..PhysicsSettings::default()
        };
        let mut world = OwnBackend::new(settings).unwrap();
        ground(&mut world);
        dynamic(&mut world, ball(0.5), Vec3::new(0.0, 0.499, 0.0));
        dynamic(&mut world, ball(0.5), Vec3::new(4.0, 0.499, 0.0));
        world.step().unwrap()
    };
    let fits = step(3, 2);
    assert_eq!((fits.bodies, fits.contact_pairs, fits.tick), (3, 2, 1));
    assert!(!fits.overflow);
    assert!(step(2, 2).overflow);
    assert!(step(3, 1).overflow);
}

#[test]
fn a_body_that_overflows_harms_no_other() {
    let mut world = world();
    ground(&mut world);
    let cube = boxed(0.5, 0.5, 0.5);
    let calm = dynamic(&mut world, cube, Vec3::new(0.0, 0.5, 0.0));
    let wild = dynamic(&mut world, ball(0.5), Vec3::new(9.0, 5.0, 0.0));
    let most = Vec3::splat(Real::MAX);
    world.set_velocity(wild, most, most).unwrap();
    run(&mut world, 60);
    let lost = world.body(wild).unwrap();
    assert!(!(lost.position.is_finite() && lost.rotation.is_finite()));
    let state = world.body(calm).unwrap();
    assert!((state.position.y - 0.5).abs() < 2e-3, "{state:?}");
}

#[test]
fn a_body_too_fast_to_calculate_with_harms_not_even_what_it_touches() {
    let most = Real::MAX * Vec3::X;
    for (linear, angular) in [(most, Vec3::ZERO), (Vec3::ZERO, most)] {
        let mut world = world();
        ground(&mut world);
        let cube = boxed(0.5, 0.5, 0.5);
        let wild = dynamic(&mut world, ball(0.5), Vec3::new(0.0, 0.5, 0.0));
        let calm = dynamic(&mut world, cube, Vec3::new(0.0, 1.5, 0.0));
        world.set_velocity(wild, linear, angular).unwrap();
        run(&mut world, 120);
        let state = world.body(calm).unwrap();
        assert!((state.position.y - 0.5).abs() < 2e-3, "{state:?}");
    }
}

#[test]
fn two_platforms_that_overlap_make_no_contact() {
    let mut world = world();
    for x in [0.0, 0.5] {
        let slab = BodyDesc::new(BodyKind::Kinematic, boxed(1.0, 0.1, 1.0), x * Vec3::X);
        world.add_body(&slab).unwrap();
    }
    let report = world.step().unwrap();
    assert_eq!((report.bodies, report.contact_pairs), (2, 0));
    assert_eq!(world.step().unwrap().tick, 2);
    assert_eq!(world.tick(), 2);
    let mut ids = Vec::new();
    world.take_moved(&mut ids);
    world.remove_body(ids[0]).unwrap();
    assert_eq!(world.step().unwrap().bodies, 1);
}

#[test]
fn a_half_turn_goes_the_way_its_target_is_written() {
    let mut world = world();
    let desc = BodyDesc::new(BodyKind::Kinematic, ball(0.5), Vec3::ZERO);
    let body = world.add_body(&desc).unwrap();
    let target = Quat::from_xyzw(0.0, 1.0, 0.0, 0.0);
    world
        .set_kinematic_target(body, Vec3::ZERO, target)
        .unwrap();
    world.step().unwrap();
    let spin = world.body(body).unwrap().angular_velocity.y * world.settings().dt;
    assert!((spin - std::f64::consts::PI as Real).abs() < tol(1e-9, 1e-5));
}

#[test]
fn a_platform_turns_the_short_way_from_either_sign_of_its_rotation() {
    for (from, to) in [(3.0, -3.0), (0.2, 0.5)] {
        let mut world = world();
        let start = Quat::from_rotation_y(from);
        let mut desc = BodyDesc::new(BodyKind::Kinematic, boxed(1.0, 0.1, 1.0), Vec3::ZERO);
        desc.rotation = start;
        let slab = world.add_body(&desc).unwrap();
        let target = Quat::from_rotation_y(to);
        world
            .set_kinematic_target(slab, Vec3::ZERO, target)
            .unwrap();
        world.step().unwrap();
        let spin = world.body(slab).unwrap().angular_velocity * world.settings().dt;
        let mut short: Real = to - from;
        if short < -3.2 {
            short += std::f64::consts::TAU as Real;
        }
        assert!(spin.distance(short * Vec3::Y) < tol(1e-9, 1e-5), "{spin}");
    }
}

#[test]
fn a_ball_rests_on_the_platform_it_was_put_on_beside_others() {
    let mut world = world();
    // The second platform rises: only a ball that finds it among the movers rises with it.
    for x in [0.0, 5.0] {
        let slab = BodyDesc::new(BodyKind::Kinematic, boxed(1.0, 0.1, 1.0), x * Vec3::X);
        world.add_body(&slab).unwrap();
        dynamic(&mut world, ball(0.5), Vec3::new(x, 0.6, 0.0));
    }
    let mut ids = Vec::new();
    world.take_moved(&mut ids);
    let (lift, riding) = (ids[2], ids[3]);
    for step in 1..=60_u8 {
        let height = 0.01 * Real::from(step);
        let target = Vec3::new(5.0, height, 0.0);
        world
            .set_kinematic_target(lift, target, Quat::IDENTITY)
            .unwrap();
        run(&mut world, 1);
    }
    let state = world.body(riding).unwrap();
    assert!((state.position.y - 1.2).abs() < 5e-3, "{state:?}");
    assert!((state.linear_velocity.y - 0.6).abs() < 1e-2, "{state:?}");
}

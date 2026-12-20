//! Teleport (EP-2 of `engine-pitfalls.md`): `set_pose` moves a body at once between steps,
//! its contacts at the old place end, its neighbours wake, and its velocities are cleared
//! unless the caller keeps them.

use crate::common::tol;
use atlas_math::{Quat, Real, Vec3};
use atlas_physics::{BodyDesc, BodyKind, PhysicsBackend, Shape, TeleportVelocity};

use crate::common::{cube, ground, run, weightless, world};

/// Steps until every body of `bodies` sleeps, at most `limit` steps; whether they all did.
fn settle(world: &mut dyn PhysicsBackend, bodies: &[atlas_physics::BodyId], limit: u32) -> bool {
    for _ in 0..limit {
        world.step().unwrap();
        if bodies.iter().all(|b| world.body(*b).unwrap().sleeping) {
            return true;
        }
    }
    false
}

#[test]
fn teleport_clears_contacts_and_wakes_neighbours() {
    let mut world = world();
    ground(&mut world);
    let below = cube(&mut world, Vec3::new(0.0, 0.5, 0.0));
    let above = cube(&mut world, Vec3::new(0.0, 1.5, 0.0));
    let apart = cube(&mut world, Vec3::new(-6.0, 0.5, 0.0));
    assert!(
        settle(&mut world, &[below, above, apart], 600),
        "all asleep"
    );
    assert_eq!(
        world.step().unwrap().contact_pairs,
        3,
        "ground-below, below-above, ground-apart"
    );

    let to = Vec3::new(10.0, 3.0, 0.0);
    world
        .set_pose(below, to, Quat::IDENTITY, TeleportVelocity::Clear)
        .unwrap();
    let moved = world.body(below).unwrap();
    assert_eq!(moved.position, to, "at the new place at once");
    assert!(!moved.sleeping, "the teleported body wakes");
    assert!(
        !world.body(above).unwrap().sleeping,
        "the body that rested on it wakes"
    );
    assert!(
        world.body(apart).unwrap().sleeping,
        "a body that did not touch it sleeps on"
    );

    let report = world.step().unwrap();
    assert_eq!(
        report.contact_pairs, 1,
        "only ground-apart is left: nothing touches the old place"
    );
    run(&mut world, 120);
    let fallen = world.body(above).unwrap();
    assert!(
        (fallen.position.y - 0.5).abs() < 0.02,
        "the woken box fell to the floor: {fallen:?}"
    );
}

#[test]
fn teleport_keeps_velocity_only_when_asked() {
    let mut world = weightless();
    let linear = Vec3::new(3.0, 0.0, -1.0);
    let angular = Vec3::new(0.0, 1.5, 0.0);
    let cleared = cube(&mut world, Vec3::ZERO);
    let kept = cube(&mut world, Vec3::new(5.0, 0.0, 0.0));
    for body in [cleared, kept] {
        world.set_velocity(body, linear, angular).unwrap();
    }
    run(&mut world, 3);
    let turn = Quat::from_rotation_y(0.5);
    world
        .set_pose(
            cleared,
            Vec3::new(0.0, 4.0, 0.0),
            turn,
            TeleportVelocity::Clear,
        )
        .unwrap();
    world
        .set_pose(kept, Vec3::new(5.0, 4.0, 0.0), turn, TeleportVelocity::Keep)
        .unwrap();
    let a = world.body(cleared).unwrap();
    assert_eq!(a.position, Vec3::new(0.0, 4.0, 0.0));
    assert!(
        (a.rotation.dot(turn).abs() - 1.0).abs() < tol(1e-12),
        "{a:?}"
    );
    assert_eq!(a.linear_velocity, Vec3::ZERO, "cleared by default");
    assert_eq!(a.angular_velocity, Vec3::ZERO, "cleared by default");
    let b = world.body(kept).unwrap();
    assert_eq!(b.position, Vec3::new(5.0, 4.0, 0.0));
    assert!(
        (b.linear_velocity - linear).length() < tol(1e-9),
        "kept: {b:?}"
    );
    assert!(
        (b.angular_velocity - angular).length() < tol(1e-9),
        "kept: {b:?}"
    );
    world.step().unwrap();
    let dt = world.settings().dt;
    let a = world.body(cleared).unwrap();
    assert_eq!(a.position, Vec3::new(0.0, 4.0, 0.0), "a cleared body stays");
    let b = world.body(kept).unwrap();
    let expected = Vec3::new(5.0, 4.0, 0.0) + linear * dt;
    assert!(
        (b.position - expected).length() < tol(1e-9),
        "a kept body flies on from the new place: {b:?}"
    );
}

#[test]
fn teleport_moves_a_kinematic_body_without_sliding_back() {
    let mut world = weightless();
    let half = Vec3::splat(0.5);
    let door = world
        .add_body(&BodyDesc::new(
            BodyKind::Kinematic,
            Shape::Box { half_extents: half },
            Vec3::ZERO,
        ))
        .unwrap();
    world
        .set_kinematic_target(door, Vec3::new(1.0, 0.0, 0.0), Quat::IDENTITY)
        .unwrap();
    world.step().unwrap();
    world
        .set_kinematic_target(door, Vec3::new(2.0, 0.0, 0.0), Quat::IDENTITY)
        .unwrap();
    let to = Vec3::new(-8.0, 2.0, 0.0);
    world
        .set_pose(door, to, Quat::IDENTITY, TeleportVelocity::Clear)
        .unwrap();
    run(&mut world, 5);
    let state = world.body(door).unwrap();
    assert_eq!(state.position, to, "the old target is forgotten: {state:?}");
}

#[test]
fn teleport_refuses_a_bad_pose_or_an_unknown_body() {
    let mut world = weightless();
    let body = cube(&mut world, Vec3::ZERO);
    let bad: [(Vec3, Quat); 3] = [
        (Vec3::new(Real::NAN, 0.0, 0.0), Quat::IDENTITY),
        (Vec3::ZERO, Quat::from_xyzw(0.0, 0.0, 0.0, 2.0)),
        (Vec3::ZERO, Quat::from_xyzw(Real::INFINITY, 0.0, 0.0, 1.0)),
    ];
    for (position, rotation) in bad {
        let error = world
            .set_pose(body, position, rotation, TeleportVelocity::Clear)
            .unwrap_err();
        assert_eq!(
            error.code().to_string(),
            "ATL-PHYS-0002",
            "{position:?} {rotation:?}"
        );
    }
    assert_eq!(world.body(body).unwrap().position, Vec3::ZERO, "not moved");
    world.remove_body(body).unwrap();
    let error = world
        .set_pose(body, Vec3::ZERO, Quat::IDENTITY, TeleportVelocity::Keep)
        .unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PHYS-0001");
}

#[test]
fn a_respawned_box_lands_on_the_floor() {
    let mut world = world();
    ground(&mut world);
    let body = cube(&mut world, Vec3::new(0.0, 0.5, 0.0));
    world
        .set_velocity(body, Vec3::new(4.0, 0.0, 0.0), Vec3::ZERO)
        .unwrap();
    run(&mut world, 30);
    let spawn = Vec3::new(3.0, 4.0, 2.0);
    world
        .set_pose(body, spawn, Quat::IDENTITY, TeleportVelocity::Clear)
        .unwrap();
    let mut highest = Real::MIN;
    let mut rested = false;
    for _ in 0..300 {
        world.step().unwrap();
        let state = world.body(body).unwrap();
        highest = highest.max(state.position.y);
        if state.sleeping {
            rested = true;
            break;
        }
    }
    assert!(rested, "it comes to rest");
    assert!(
        highest <= spawn.y,
        "it never rises above the spawn: {highest}"
    );
    let state = world.body(body).unwrap();
    assert!(
        (state.position.y - 0.5).abs() < 0.01,
        "on the floor: {state:?}"
    );
    let mut fresh = world_with_ground();
    let dropped = cube(&mut fresh, spawn);
    run(&mut fresh, 300);
    let fresh = fresh.body(dropped).unwrap();
    let apart = (state.position - fresh.position).length();
    assert!(
        apart < 1e-3,
        "it rests where a box dropped from the spawn rests ({apart} m): {state:?} {fresh:?}"
    );
}

fn world_with_ground() -> atlas_physics::rapier::RapierBackend {
    let mut world = world();
    ground(&mut world);
    world
}

#[test]
fn a_teleport_is_in_the_state_hash_and_replays() {
    let make = || {
        let mut world = world();
        ground(&mut world);
        let body = cube(&mut world, Vec3::new(0.0, 0.5, 0.0));
        run(&mut world, 20);
        (world, body)
    };
    let (mut a, body) = make();
    let (mut b, _) = make();
    assert_eq!(a.state_hash(), b.state_hash());
    let saved = a.save_state().unwrap();
    a.set_pose(
        body,
        Vec3::new(2.0, 3.0, 0.0),
        Quat::IDENTITY,
        TeleportVelocity::Clear,
    )
    .unwrap();
    assert_ne!(
        a.state_hash(),
        b.state_hash(),
        "the teleport is in the hash"
    );
    run(&mut a, 60);
    let after = a.state_hash();
    b.set_pose(
        body,
        Vec3::new(2.0, 3.0, 0.0),
        Quat::IDENTITY,
        TeleportVelocity::Clear,
    )
    .unwrap();
    run(&mut b, 60);
    assert_eq!(
        b.state_hash(),
        after,
        "the same teleport gives the same run"
    );
    a.restore_state(&saved).unwrap();
    a.set_pose(
        body,
        Vec3::new(2.0, 3.0, 0.0),
        Quat::IDENTITY,
        TeleportVelocity::Clear,
    )
    .unwrap();
    run(&mut a, 60);
    assert_eq!(
        a.state_hash(),
        after,
        "a restored world replays the teleport"
    );
}

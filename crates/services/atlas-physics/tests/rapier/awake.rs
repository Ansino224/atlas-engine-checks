//! The bodies a caller has to look at again (`PhysicsBackend::take_moved`, MV-5): those that may
//! have moved since it last asked, each once and in the order of their ids, and never one that
//! rests.

use atlas_math::{Quat, Vec3};
use atlas_physics::rapier::RapierBackend;
use atlas_physics::{
    BodyDesc, BodyId, BodyKind, JointDesc, JointKind, PhysicsBackend, Shape, TeleportVelocity,
};

use crate::common::{real, world};

fn cube(kind: BodyKind, position: Vec3) -> BodyDesc {
    let half_extents = Vec3::splat(real(0.5));
    BodyDesc::new(kind, Shape::Box { half_extents }, position)
}

fn moved(world: &mut RapierBackend) -> Vec<BodyId> {
    let mut out = Vec::new();
    world.take_moved(&mut out);
    out
}

fn asleep(world: &RapierBackend, body: BodyId) -> bool {
    world.body(body).unwrap().sleeping
}

/// A floor and `n` boxes at rest on it, three metres apart, all asleep and all told.
fn resting(n: u8) -> (RapierBackend, BodyId, Vec<BodyId>) {
    let mut world = world();
    let floor = BodyDesc::new(
        BodyKind::Static,
        Shape::Box {
            half_extents: Vec3::new(500.0, 0.5, 500.0),
        },
        Vec3::new(0.0, real(-0.5), 0.0),
    );
    let floor = world.add_body(&floor).unwrap();
    let place = |i: u8| Vec3::new(real(i) * 3.0, real(0.5), 0.0);
    let boxes: Vec<BodyId> = (0..n)
        .map(|i| {
            let desc = cube(BodyKind::Dynamic, place(i));
            world.add_body(&desc).unwrap()
        })
        .collect();
    for _ in 0..400 {
        world.step().unwrap();
    }
    assert!(boxes.iter().all(|b| asleep(&world, *b)));
    moved(&mut world);
    (world, floor, boxes)
}

#[test]
fn a_new_body_is_told_once() {
    let mut world = world();
    let mut a = cube(BodyKind::Dynamic, Vec3::ZERO);
    a.sleeping = true;
    let b = cube(BodyKind::Static, Vec3::new(5.0, 0.0, 0.0));
    let (a, b) = (world.add_body(&a).unwrap(), world.add_body(&b).unwrap());
    assert_eq!(moved(&mut world), [a, b]);
    assert!(moved(&mut world).is_empty());
}

#[test]
fn resting_bodies_are_not_told() {
    let (mut world, _, _) = resting(70);
    for _ in 0..10 {
        world.step().unwrap();
        assert!(moved(&mut world).is_empty());
    }
}

#[test]
fn a_body_is_told_from_every_step_until_it_sleeps() {
    let mut world = world();
    let floor = BodyDesc::new(
        BodyKind::Static,
        Shape::Box {
            half_extents: Vec3::new(5.0, 0.5, 5.0),
        },
        Vec3::ZERO,
    );
    world.add_body(&floor).unwrap();
    let body = cube(BodyKind::Dynamic, Vec3::new(0.0, 4.0, 0.0));
    let body = world.add_body(&body).unwrap();
    moved(&mut world);
    let mut seen = world.body(body).unwrap();
    let mut quiet = 0;
    for _ in 0..600 {
        world.step().unwrap();
        let told = moved(&mut world);
        let now = world.body(body).unwrap();
        if told.is_empty() {
            quiet += 1;
            assert_eq!(
                (now.position, now.rotation),
                (seen.position, seen.rotation),
                "a body that moved was not told"
            );
        } else {
            assert_eq!(told, [body]);
            seen = now;
        }
    }
    assert!(quiet > 100, "{quiet}");
}

#[test]
fn the_steps_between_two_questions_add_up() {
    let (mut world, _, boxes) = resting(3);
    world
        .set_velocity(boxes[1], Vec3::new(0.0, 1.0, 0.0), Vec3::ZERO)
        .unwrap();
    for _ in 0..600 {
        world.step().unwrap();
    }
    assert!(asleep(&world, boxes[1]), "it came to rest again");
    assert_eq!(moved(&mut world), [boxes[1]]);
}

#[test]
fn every_call_that_touches_a_body_tells_it() {
    type Touch = fn(&mut RapierBackend, BodyId);
    let touches: [(&str, Touch); 5] = [
        ("velocity", |w, b| {
            w.set_velocity(b, Vec3::X, Vec3::ZERO).unwrap();
        }),
        ("place", |w, b| {
            let to = Vec3::new(1.0, 9.0, 0.0);
            w.set_pose(b, to, Quat::IDENTITY, TeleportVelocity::Clear)
                .unwrap();
        }),
        ("force", |w, b| w.apply_force(b, Vec3::Y).unwrap()),
        ("impulse", |w, b| w.apply_impulse(b, Vec3::Y).unwrap()),
        ("impulse at a point", |w, b| {
            w.apply_impulse_at_point(b, Vec3::Y, Vec3::ZERO).unwrap();
        }),
    ];
    for (name, touch) in touches {
        let (mut world, _, boxes) = resting(3);
        touch(&mut world, boxes[2]);
        assert_eq!(moved(&mut world), [boxes[2]], "{name}, before the step");
        world.step().unwrap();
        assert_eq!(moved(&mut world), [boxes[2]], "{name}, after it");
    }
}

#[test]
fn what_wakes_a_neighbour_tells_it() {
    let (mut world, _, boxes) = resting(2);
    // A body that falls on it.
    let place = Vec3::new(0.0, 1.6, 0.0);
    let falling = world.add_body(&cube(BodyKind::Dynamic, place)).unwrap();
    for _ in 0..30 {
        world.step().unwrap();
    }
    assert_eq!(moved(&mut world), [boxes[0], falling]);

    // Its joint to a body that moves, and the joint that leaves.
    let (mut world, _, boxes) = resting(2);
    let joint = JointDesc::new(boxes[0], boxes[1], JointKind::Distance { length: 3.0 });
    let joint = world.add_joint(&joint).unwrap();
    world.apply_impulse(boxes[1], Vec3::X * 5_000.0).unwrap();
    world.step().unwrap();
    assert_eq!(moved(&mut world), boxes);
    for _ in 0..600 {
        world.step().unwrap();
    }
    moved(&mut world);
    world.step().unwrap();
    assert!(moved(&mut world).is_empty());
    world.remove_joint(joint).unwrap();
    world.step().unwrap();
    assert_eq!(moved(&mut world), boxes);

    // The floor under them, moved away and taken away.
    for remove in [false, true] {
        let (mut world, floor, boxes) = resting(2);
        if remove {
            world.remove_body(floor).unwrap();
        } else {
            let to = Vec3::new(0.0, -50.0, 0.0);
            world
                .set_pose(floor, to, Quat::IDENTITY, TeleportVelocity::Clear)
                .unwrap();
        }
        world.step().unwrap();
        let told = moved(&mut world);
        assert!(boxes.iter().all(|b| told.contains(b)), "{told:?}");
        assert!(world.body(boxes[0]).unwrap().linear_velocity.y < 0.0);
    }
}

#[test]
fn a_kinematic_body_is_told_when_its_target_is_another() {
    let mut world = world();
    let body = cube(BodyKind::Kinematic, Vec3::ZERO);
    let body = world.add_body(&body).unwrap();
    for _ in 0..400 {
        world.step().unwrap();
    }
    moved(&mut world);
    world.step().unwrap();
    assert!(moved(&mut world).is_empty(), "it sleeps");
    // The place it is at already is no news; one asked for and taken back is where it was.
    let ask = |world: &mut RapierBackend, to| {
        world
            .set_kinematic_target(body, to, Quat::IDENTITY)
            .unwrap();
    };
    ask(&mut world, Vec3::ZERO);
    assert!(moved(&mut world).is_empty());
    ask(&mut world, Vec3::X);
    ask(&mut world, Vec3::ZERO);
    world.step().unwrap();
    assert_eq!(world.body(body).unwrap().position, Vec3::ZERO);
    assert_eq!(moved(&mut world), [body]);
    world
        .set_kinematic_target(body, Vec3::X, Quat::IDENTITY)
        .unwrap();
    world.step().unwrap();
    assert_eq!(moved(&mut world), [body]);
    assert_eq!(world.body(body).unwrap().position, Vec3::X);
}

#[test]
fn a_restored_world_tells_every_body() {
    let (mut world, floor, boxes) = resting(70);
    let saved = world.save_state().unwrap();
    let all: Vec<BodyId> = std::iter::once(floor).chain(boxes).collect();
    world.restore_state(&saved).unwrap();
    assert_eq!(moved(&mut world), all);
    assert!(moved(&mut world).is_empty());
}

/// A resting world reads its pairs no more, and its report and samples stay right: a twin that
/// is restored before every step, which reads them again each time, says the same.
#[test]
fn the_report_of_a_resting_world_is_the_one_read_again() {
    let mut world = world();
    let mut desc = BodyDesc::new(
        BodyKind::Static,
        Shape::Box {
            half_extents: Vec3::new(50.0, 0.5, 50.0),
        },
        Vec3::new(0.0, real(-0.5), 0.0),
    );
    desc.contact_events = true;
    let floor = world.add_body(&desc).unwrap();
    let boxes: Vec<BodyId> = (0..4_u8)
        .map(|i| {
            let mut desc = cube(BodyKind::Dynamic, Vec3::new(real(i) * 3.0, 1.0, 0.0));
            desc.contact_events = true;
            world.add_body(&desc).unwrap()
        })
        .collect();
    let mut twin = crate::common::world();
    for tick in 0..900_u32 {
        match tick {
            300 => world.remove_body(boxes[0]).unwrap(),
            500 => world.apply_impulse(boxes[1], Vec3::Y * 4_000.0).unwrap(),
            700 => world.remove_body(floor).unwrap(),
            _ => {}
        }
        twin.restore_state(&world.save_state().unwrap()).unwrap();
        let (report, again) = (world.step().unwrap(), twin.step().unwrap());
        assert_eq!(report, again, "tick {tick}");
        assert_eq!(world.contact_samples(), twin.contact_samples(), "{tick}");
        let pairs = match tick {
            200..300 => 4,
            450..500 | 690..700 => 3,
            705.. => 0,
            _ => continue,
        };
        assert_eq!(report.contact_pairs, pairs, "tick {tick}");
        assert_eq!(world.contact_samples().len(), pairs, "tick {tick}");
    }
}

#[test]
fn a_removed_body_is_not_told_and_one_in_its_slot_is() {
    let (mut world, _, boxes) = resting(3);
    world.apply_impulse(boxes[1], Vec3::Y).unwrap();
    world.remove_body(boxes[1]).unwrap();
    assert!(moved(&mut world).is_empty());
    let new = cube(BodyKind::Dynamic, Vec3::new(3.0, 20.0, 0.0));
    let new = world.add_body(&new).unwrap();
    assert_ne!(new, boxes[1]);
    assert_eq!(moved(&mut world), [new]);
}

#[test]
fn a_chain_of_multibody_joints_is_told() {
    let mut world = world();
    let bodies: Vec<BodyId> = (0..3_u8)
        .map(|i| {
            let kind = if i == 0 {
                BodyKind::Static
            } else {
                BodyKind::Dynamic
            };
            let place = Vec3::new(real(i) * 2.0, 0.0, 0.0);
            world.add_body(&cube(kind, place)).unwrap()
        })
        .collect();
    for pair in bodies.windows(2) {
        let desc = JointDesc {
            anchor_a: Vec3::X,
            anchor_b: -Vec3::X,
            multibody: true,
            ..JointDesc::new(pair[0], pair[1], JointKind::Spherical)
        };
        world.add_joint(&desc).unwrap();
    }
    for _ in 0..200 {
        let before: Vec<_> = bodies.iter().map(|b| world.body(*b).unwrap()).collect();
        moved(&mut world);
        world.step().unwrap();
        let told = moved(&mut world);
        for (body, before) in bodies.iter().zip(before) {
            let now = world.body(*body).unwrap();
            let same = (now.position, now.rotation) == (before.position, before.rotation);
            assert!(same || told.contains(body));
        }
    }
}

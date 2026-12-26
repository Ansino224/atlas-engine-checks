//! The state hash.

use atlas_jobs::{JobSystem, Perturbation};
use atlas_math::{Quat, Real, Vec3};
use atlas_physics::own::OwnBackend;
use atlas_physics::{BodyKind, PhysicsBackend, PhysicsSettings, TeleportVelocity};

use crate::common::{add, ball, boxed, dynamic, ground, pile, run, weightless, world};
use crate::pile_scene;

fn hashes(threads: usize) -> Vec<u64> {
    let mut world = OwnBackend::with_threads(PhysicsSettings::default(), threads).unwrap();
    let bodies = pile(&mut world);
    (0..180)
        .map(|tick| {
            if tick == 60 {
                world.remove_body(bodies[4]).unwrap();
                let up = Vec3::new(1.0, 6.0, 1.0);
                let clear = TeleportVelocity::Clear;
                world
                    .set_pose(bodies[7], up, Quat::IDENTITY, clear)
                    .unwrap();
            }
            world.step().unwrap();
            world.state_hash()
        })
        .collect()
}

#[test]
fn the_state_hash_is_the_same_on_every_run_and_at_one_and_n_threads() {
    let first = hashes(1);
    assert_eq!(first, hashes(1), "a second run");
    for threads in [2, 4, 8] {
        assert_eq!(first, hashes(threads), "{threads} threads");
    }
}

/// After every step of `world`, the hash of the state and of what its contacts carry. They are
/// lent `jobs`, or step on the calling thread.
fn stepped(mut world: OwnBackend, steps: u32, jobs: Option<&JobSystem>) -> Vec<u64> {
    let hashes = (0..steps)
        .map(|_| {
            let mut stages = match jobs {
                Some(jobs) => world.stages_on(jobs),
                None => world.stages(),
            };
            while stages.run().unwrap().is_some() {}
            let hash = stages.hash();
            drop(stages);
            hash
        })
        .collect();
    // Else the test says nothing about threads.
    assert!(world.colours().widest > 2, "{:?}", world.colours());
    hashes
}

/// The pile of the bench with 6 x 6 columns.
fn cubes() -> OwnBackend {
    let mut world = world();
    for desc in pile_scene::descs(6, 6, false) {
        world.add_body(&desc).unwrap();
    }
    world
}

/// Boxes, balls and capsules that bounce between cubes on a plate that turns.
fn mixed() -> OwnBackend {
    let mut world = cubes();
    let plate = (Vec3::new(3.0, 11.0, 3.0), Quat::IDENTITY);
    let kind = BodyKind::Kinematic;
    let plate = add(&mut world, kind, boxed(4.0, 0.25, 4.0), plate, (0.8, 0.5));
    let turned = Quat::from_xyzw(0.0, 0.25, 0.0, 1.0).normalize();
    let to = Vec3::new(3.5, 11.0, 3.0);
    world.set_kinematic_target(plate, to, turned).unwrap();
    for i in 0..200_u8 {
        let (x, z) = (Real::from(i % 7), Real::from(i / 7 % 7));
        let at = Vec3::new(x, 12.0 + Real::from(i / 49), z + 0.1 * x);
        let shape = if i % 3 == 0 {
            ball(0.45)
        } else {
            boxed(0.4, 0.45, 0.5)
        };
        let at = (at, Quat::IDENTITY);
        add(&mut world, BodyKind::Dynamic, shape, at, (0.6, 0.5));
    }
    world
}

#[test]
fn a_colour_on_many_threads_gives_the_bits_of_one() {
    let one = stepped(cubes(), 40, None);
    for threads in [1, 2, 4, 8, 12] {
        for order in [Perturbation::None, Perturbation::Reverse] {
            let jobs = JobSystem::with_perturbation(threads, order).unwrap();
            let many = stepped(cubes(), 40, Some(&jobs));
            assert_eq!(one, many, "{threads} threads, {order:?}");
        }
    }
}

#[test]
fn the_pile_hash_is_the_same_at_1_2_4_and_8_threads() {
    let one = stepped(mixed(), 60, None);
    for threads in [1, 2, 4, 8] {
        let jobs = JobSystem::new(threads).unwrap();
        assert_eq!(one, stepped(mixed(), 60, Some(&jobs)), "{threads} threads");
    }
}

/// The bodies are moved by blocks too: each of many that fall apart falls as the first does.
#[test]
fn no_body_of_a_large_world_is_left_out() {
    let mut world = world();
    let bodies: Vec<_> = (0..1_100_u16)
        .map(|i| dynamic(&mut world, ball(0.4), Real::from(i) * Vec3::X))
        .collect();
    run(&mut world, 5);
    let fall = |body| {
        let state = world.body(body).unwrap();
        (state.position.y, state.linear_velocity)
    };
    let first = fall(bodies[0]);
    assert!(first.0 < -0.02, "{first:?}");
    for (number, body) in bodies.into_iter().enumerate() {
        assert_eq!(first, fall(body), "body {number}");
    }
}

/// A ball that meets the floor within the step counts as a pair; one as near that does not, no.
#[test]
fn a_blow_within_a_step_counts_as_a_contact() {
    for (speed, pairs) in [(0.0, 0), (-6.0, 1)] {
        let mut world = world();
        ground(&mut world);
        let ball = dynamic(&mut world, ball(0.5), 0.515 * Vec3::Y);
        world
            .set_velocity(ball, speed * Vec3::Y, Vec3::ZERO)
            .unwrap();
        assert_eq!(world.step().unwrap().contact_pairs, pairs, "{speed} m/s");
    }
}

/// A body on more tiles than one thread's share of anything: the tiles do not move, so all its
/// contacts are solved in one go, after those with bodies that do.
#[test]
fn a_box_on_many_tiles_has_no_contact_out_of_order() {
    let mut world = world();
    for i in 0..25_u8 {
        let at = Vec3::new(Real::from(i % 5), -0.5, Real::from(i / 5));
        let at = (at, Quat::IDENTITY);
        add(
            &mut world,
            BodyKind::Static,
            boxed(0.5, 0.5, 0.5),
            at,
            (0.5, 0.0),
        );
    }
    let slab = dynamic(&mut world, boxed(2.4, 0.25, 2.4), Vec3::new(2.0, 0.25, 2.0));
    let cube = Vec3::new(2.0, 1.0, 2.0);
    dynamic(&mut world, boxed(0.5, 0.5, 0.5), cube);
    run(&mut world, 120);
    let colours = world.colours();
    assert_eq!((colours.colours, colours.serial), (2, 0), "{colours:?}");
    let state = world.body(slab).unwrap();
    assert!((state.position.y - 0.25).abs() < 5e-3, "{state:?}");
    assert!(state.linear_velocity.length() < 1e-3, "{state:?}");
}

#[test]
fn the_state_hash_sees_every_part_of_the_state() {
    let turned = Quat::from_rotation_x(0.1);
    let keep = TeleportVelocity::Keep;
    let seen: Vec<u64> = (0..7)
        .map(|change| {
            let mut world = weightless();
            let body = dynamic(&mut world, ball(0.5), Vec3::ZERO);
            match change {
                1 => world.set_pose(body, Vec3::X, Quat::IDENTITY, keep).unwrap(),
                2 => world.set_pose(body, Vec3::ZERO, turned, keep).unwrap(),
                3 => world.set_velocity(body, Vec3::X, Vec3::ZERO).unwrap(),
                4 => world.set_velocity(body, Vec3::ZERO, Vec3::X).unwrap(),
                5 => assert_eq!(world.step().unwrap().tick, world.tick()),
                6 => {
                    world.remove_body(body).unwrap();
                    dynamic(&mut world, ball(0.5), Vec3::ZERO);
                }
                _ => {}
            }
            world.state_hash()
        })
        .collect();
    for (i, a) in seen.iter().enumerate() {
        for b in &seen[i + 1..] {
            assert_ne!(a, b, "{seen:?}");
        }
    }
}

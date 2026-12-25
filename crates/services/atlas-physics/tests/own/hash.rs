//! The state hash.

use atlas_math::{Quat, Vec3};
use atlas_physics::own::OwnBackend;
use atlas_physics::{PhysicsBackend, PhysicsSettings, TeleportVelocity};

use crate::common::{ball, dynamic, pile, weightless};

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

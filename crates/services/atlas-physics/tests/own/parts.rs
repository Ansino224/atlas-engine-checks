//! Contacts named by collider and part: a world whose bodies have one part each steps as it did
//! before contacts had such names. Bodies of several parts are in `src/own/parts_tests.rs` until
//! `add_body` takes them (OWN-8).

use atlas_math::{Quat, Real, StateHasher, Vec3};
use atlas_physics::own::OwnBackend;
use atlas_physics::{BodyId, BodyKind, PhysicsBackend, Shape, TeleportVelocity};

use crate::common::{add, ball, boxed, dynamic, ground, pile, world};

/// Steps a world, with `work` before each step, and hashes the state after every one.
fn digest(world: &mut OwnBackend, mut work: impl FnMut(&mut OwnBackend, u16)) -> u64 {
    let mut hasher = StateHasher::new();
    for tick in 0..240 {
        work(world, tick);
        world.step().unwrap();
        hasher.write_u64(world.state_hash());
    }
    hasher.finish()
}

/// A turn made without a sine, which is not the same on every system.
fn turn(x: Real, y: Real, z: Real) -> Quat {
    Quat::from_xyzw(x, y, z, 1.0).normalize()
}

/// A mixed pile that loses a body and has another put on top.
fn mixed_pile() -> u64 {
    let mut world = world();
    let bodies = pile(&mut world);
    digest(&mut world, |world, tick| {
        if tick == 60 {
            world.remove_body(bodies[4]).unwrap();
            dynamic(world, ball(0.3), Vec3::new(1.0, 8.0, 1.0));
            let up = Vec3::new(1.0, 6.0, 1.0);
            let clear = TeleportVelocity::Clear;
            world
                .set_pose(bodies[7], up, Quat::IDENTITY, clear)
                .unwrap();
        }
    })
}

/// Turned boxes on each other, the top one heavy, and one spawned deep in the ground.
fn stack() -> u64 {
    let mut world = world();
    ground(&mut world);
    let cube = || boxed(0.5, 0.5, 0.5);
    for i in 0..6_u8 {
        let at = Vec3::new(3.0, 0.5 + Real::from(i), -2.0);
        let own = turn(0.0, 0.2 * Real::from(i % 2), 0.0);
        let kind = BodyKind::Dynamic;
        add(&mut world, kind, cube(), (at, own), (0.5, 0.0));
    }
    dynamic(&mut world, boxed(1.0, 2.0, 1.0), Vec3::new(3.0, 8.0, -2.0));
    dynamic(&mut world, cube(), Vec3::new(-3.0, 0.2, 0.0));
    digest(&mut world, |_, _| {})
}

/// A box that slides down a slope and a tilted one that bounces.
fn slope() -> u64 {
    let mut world = world();
    let lean = turn(0.0, 0.0, -0.2);
    let slab = boxed(40.0, 0.5, 5.0);
    let at = (lean * Vec3::new(0.0, -0.5, 0.0), lean);
    add(&mut world, BodyKind::Static, slab, at, (0.2, 0.5));
    let at = (lean * Vec3::new(0.0, 0.25, 0.0), lean);
    let flat = boxed(0.5, 0.25, 0.4);
    add(&mut world, BodyKind::Dynamic, flat, at, (0.1, 0.0));
    let at = (Vec3::new(2.0, 3.0, 1.0), turn(0.3, 0.1, 0.2));
    let cube = boxed(0.5, 0.5, 0.5);
    add(&mut world, BodyKind::Dynamic, cube, at, (0.4, 0.8));
    digest(&mut world, |_, _| {})
}

/// A platform that moves and turns under a box, a ball and a lying capsule.
fn platform() -> u64 {
    let mut world = world();
    let slab = boxed(4.0, 0.25, 4.0);
    let at = (Vec3::ZERO, Quat::IDENTITY);
    let platform: BodyId = add(&mut world, BodyKind::Kinematic, slab, at, (0.8, 0.0));
    let capsule = Shape::Capsule {
        half_height: 0.5,
        radius: 0.25,
    };
    let lying = turn(1.0, 0.0, 0.0);
    for (shape, x, y, own) in [
        (boxed(0.5, 0.5, 0.5), -1.5, 0.75, Quat::IDENTITY),
        (ball(0.5), 0.0, 0.75, Quat::IDENTITY),
        (capsule, 1.5, 0.5, lying),
    ] {
        let at = (Vec3::new(x, y, 0.3), own);
        add(&mut world, BodyKind::Dynamic, shape, at, (0.8, 0.0));
    }
    digest(&mut world, |world, tick| {
        let gone = Real::from(tick) / 240.0;
        let to = Vec3::new(gone, 0.2 * gone, 0.0);
        let own = turn(0.0, 0.3 * gone, 0.0);
        world.set_kinematic_target(platform, to, own).unwrap();
    })
}

/// The hashes of the four scenes in `f64`. They were those of main before contacts had names
/// (a2768dd54) until the grid of places (OWN-21), which rounds every place and adds what it holds
/// back to the hash. Without the grid the stack and the slope kept theirs; the pile and the
/// platform, with their balls and capsules, did not, since a contact takes one place from the
/// other before it rounds. OWN-PREC changed all eight: contacts got stiffer, carry their first
/// load without giving way, and their friction comes with the relax pass of each. OWN-SMOOTH
/// changed all eight too: a contact pushes by one formula across a gap of zero. COLL-FIX changed
/// all but the platform: the points of a contact start at a corner that no rounding chooses.
const WIDE: [u64; 4] = [
    0x61f6_823c_541f_1b9e,
    0xf11a_8913_e3d0_b889,
    0x4090_c8ff_6103_b12f,
    0xf47d_715e_1cc8_a479,
];
/// The same in `f32`.
const NARROW: [u64; 4] = [
    0x7f96_42eb_3bee_6e56,
    0x19e0_9fc8_3eca_cec9,
    0x8772_ff72_6c59_9c2b,
    0x165a_6ed6_2f5a_9841,
];

#[test]
fn one_part_gives_the_hash_it_had() {
    let wide = Real::MANTISSA_DIGITS > f32::MANTISSA_DIGITS;
    let had = if wide { WIDE } else { NARROW };
    let now = [mixed_pile(), stack(), slope(), platform()];
    assert_eq!(now, had, "{now:#x?}");
}

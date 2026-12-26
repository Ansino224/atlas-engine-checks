//! Only differences: a scene moved by whole steps of the grid of places runs with the same bits
//! (T-404), and the grid itself. `f32` has too few digits for the grid beyond a few metres, so
//! equality is promised, and tested, in `f64` only.

use atlas_math::{Quat, Real, Vec3};
use atlas_physics::own::OwnBackend;
use atlas_physics::{
    BodyDesc, BodyId, BodyKind, BodyLoad, PhysicsBackend, Shape, TeleportVelocity,
};

use crate::common::{self, add, ball, boxed, dynamic, place, weightless, world};

const WIDE: bool = Real::MANTISSA_DIGITS > f32::MANTISSA_DIGITS;

/// The step of the grid of places (m).
const GRID: Real = common::GRID as Real;

/// 1 000 km, 1 000 000 km on every axis, and a place with an odd number of grid steps.
const FAR: [Vec3; 3] = [
    Vec3::new(1.0e6, 0.0, 0.0),
    Vec3::new(1.0e9, -1.0e9, 1.0e9),
    Vec3::new(-7.0e8 - 3.0 * GRID, 1.5e9 + GRID, 11.0 * GRID),
];

/// Everything a step gives of a body, as bits, with its place told from `origin`.
fn bits(world: &OwnBackend, body: BodyId, origin: Vec3) -> Vec<impl PartialEq + std::fmt::Debug> {
    let state = world.body(body).unwrap();
    let mut all = (state.position - origin).to_array().to_vec();
    all.extend(state.rotation.to_array());
    all.extend(state.linear_velocity.to_array());
    all.extend(state.angular_velocity.to_array());
    // `+ 0.0`: a zero has one sign.
    all.into_iter().map(|x| (x + 0.0).to_bits()).collect()
}

/// Runs a scene around the origin and far away, side by side. The scene gives its bodies; `work`
/// runs before each step.
fn same_everywhere(
    steps: u16,
    scene: impl Fn(&mut OwnBackend, Vec3) -> Vec<BodyId>,
    work: impl Fn(&mut OwnBackend, Vec3, &[BodyId], u16),
) {
    if !WIDE {
        return;
    }
    let mut near = world();
    let bodies = scene(&mut near, Vec3::ZERO);
    let mut others = FAR.map(|origin| (world(), origin));
    for (other, origin) in &mut others {
        assert_eq!(scene(other, *origin), bodies);
    }
    for step in 0..steps {
        work(&mut near, Vec3::ZERO, &bodies, step);
        let report = near.step().unwrap();
        for (other, origin) in &mut others {
            work(other, *origin, &bodies, step);
            assert_eq!(other.step().unwrap(), report, "step {step} at {origin}");
            for &body in &bodies {
                assert_eq!(
                    bits(other, body, *origin),
                    bits(&near, body, Vec3::ZERO),
                    "step {step} at {origin}, {body:?}: {:?} and {:?}",
                    other.body(body),
                    near.body(body)
                );
            }
        }
    }
}

fn floor(world: &mut OwnBackend, origin: Vec3) {
    let at = (origin - Vec3::new(8.0, 0.5, -5.0), Quat::IDENTITY);
    let slab = boxed(40.0, 0.5, 40.0);
    add(world, BodyKind::Static, slab, at, (0.6, 0.0));
}

#[test]
fn a_stack_a_million_kilometres_away_has_the_same_bits() {
    let stack = |world: &mut OwnBackend, origin: Vec3| {
        floor(world, origin);
        (0..8_u8)
            .map(|i| {
                let lean = 0.0625 * Real::from(i % 3);
                let at = origin + Vec3::new(lean, 0.5 + Real::from(i), -lean);
                let turn = Quat::from_rotation_y(0.3 * Real::from(i % 2));
                let cube = boxed(0.5, 0.5, 0.5);
                add(world, BodyKind::Dynamic, cube, (at, turn), (0.5, 0.0))
            })
            .collect()
    };
    same_everywhere(400, stack, |_, _, _, _| {});
}

/// Boxes, balls and capsules thrown spinning at a heap, on the floor and on a platform that
/// moves and turns.
#[test]
fn thrown_boxes_far_away_have_the_same_bits() {
    let thrown = |world: &mut OwnBackend, origin: Vec3| {
        floor(world, origin);
        let slab = boxed(1.5, 0.25, 1.5);
        let at = (origin + Vec3::new(1.0, 0.75, 1.0), Quat::IDENTITY);
        let mut bodies = vec![add(world, BodyKind::Kinematic, slab, at, (0.8, 0.0))];
        for i in 0..24_u8 {
            let shape = match i % 4 {
                0 | 1 => boxed(0.4, 0.3, 0.5),
                2 => ball(0.35),
                _ => Shape::Capsule {
                    half_height: 0.3,
                    radius: 0.2,
                },
            };
            let (x, z) = (Real::from(i % 3), Real::from(i % 5));
            let at = origin + Vec3::new(x, 1.75 + 0.5 * Real::from(i), 0.5 * z);
            let mut desc = BodyDesc::new(BodyKind::Dynamic, shape, at);
            desc.rotation = Quat::from_rotation_x(0.7 * x) * Quat::from_rotation_z(0.4 * z);
            desc.linear_velocity = Vec3::new(1.5 - x, -3.0, 1.0 - 0.5 * z);
            desc.angular_velocity = Vec3::new(z, x - 1.0, 2.0);
            desc.colliders[0].material.restitution = 0.25 * x;
            bodies.push(world.add_body(&desc).unwrap());
        }
        bodies
    };
    same_everywhere(300, thrown, |world, origin, bodies, step| {
        let gone = Real::from(step) / 256.0;
        let to = origin + Vec3::new(1.0 + gone, 0.75, 1.0 - 0.5 * gone);
        let turn = Quat::from_rotation_y(0.4 * gone);
        world.set_kinematic_target(bodies[0], to, turn).unwrap();
        if step == 150 {
            let up = origin + Vec3::new(0.5, 9.0, 0.5);
            let keep = TeleportVelocity::Keep;
            world.set_pose(bodies[3], up, Quat::IDENTITY, keep).unwrap();
            let point = origin + Vec3::new(0.25, 9.5, 0.75);
            let push = Vec3::new(20.0, 0.0, -35.0);
            world
                .apply_impulse_at_point(bodies[3], push, point)
                .unwrap();
        }
    });
}

/// A planet that pulls each body to its middle, and a wind that turns with the height: what a load
/// is made of is asked from the difference of two places, so it too has the same bits.
#[test]
fn loads_far_away_have_the_same_bits() {
    let heap = |world: &mut OwnBackend, origin: Vec3| {
        floor(world, origin);
        (0..12_u8)
            .map(|i| {
                let at = Vec3::new(Real::from(i % 3), 1.0 + Real::from(i), Real::from(i % 2));
                let shape = if i % 2 == 0 {
                    boxed(0.4, 0.3, 0.5)
                } else {
                    ball(0.35)
                };
                dynamic(world, shape, origin + at)
            })
            .collect()
    };
    same_everywhere(200, heap, |world, origin, bodies, _| {
        let middle = origin - 32.0 * Vec3::Y;
        let loads: Vec<_> = bodies
            .iter()
            .map(|&body| {
                let up = place(world, body) - middle;
                let wind = 0.125 * up.y * Vec3::X;
                let load = BodyLoad::default()
                    .with_acceleration(-0.25 * up)
                    .with_torque(0.5 * up.cross(Vec3::X))
                    .with_drag(40.0, wind)
                    .with_angular_drag(0.5, Vec3::Y);
                (body, load)
            })
            .collect();
        world.add_loads(&loads).unwrap();
    });
}

/// A body so slow that a step moves it by much less than the place can say arrives all the same.
#[test]
fn a_slow_body_loses_nothing_to_the_grid() {
    let steps = 6000_u16;
    // The last of each is a place whose digits are coarser than the grid.
    let places: [(Real, Real, Real); 2] = if WIDE {
        [(1.0e9, 1.0e-7, GRID), (1.0e12, 1.0e-5, 1.0 / 8192.0)]
    } else {
        [(1.0, 1.0e-7, GRID), (1.0e3, 1.0e-4, 1.0 / 16_384.0)]
    };
    for i in 0..4 {
        let (far, speed, finest) = places[i / 2];
        let origin = if i % 2 == 0 { far } else { -far } * Vec3::ONE;
        for way in [Vec3::X, Vec3::new(-0.5, 1.0, -0.25)] {
            let mut world = weightless();
            let body = dynamic(&mut world, ball(0.5), origin);
            world.set_velocity(body, speed * way, Vec3::ZERO).unwrap();
            for _ in 0..steps {
                world.step().unwrap();
            }
            let time = world.settings().dt * Real::from(steps);
            let gone = place(&world, body) - origin;
            let off = (gone - time * speed * way).abs().max_element();
            assert!(off < 0.51 * finest, "{gone} at {origin}, off by {off}");
        }
    }
}

#[test]
fn a_place_that_is_set_goes_to_the_nearest_grid_point() {
    let keep = TeleportVelocity::Keep;
    let turn = Quat::IDENTITY;
    let nearest = |at: Vec3, asked: Vec3| {
        let steps = at / GRID;
        assert_eq!(steps, steps.round(), "{at} is on the grid");
        let off = (at - asked).abs().max_element();
        assert!(off <= 0.5 * GRID, "{at} is {off} from {asked}");
    };
    let asked = Vec3::new(0.1, -0.7, 1.0 + 0.75 * GRID);
    let other = Vec3::new(-0.3, 0.9, -1.0 - 0.75 * GRID);
    let mut world = weightless();
    for kind in [BodyKind::Static, BodyKind::Kinematic, BodyKind::Dynamic] {
        let body = world
            .add_body(&BodyDesc::new(kind, ball(0.01), asked))
            .unwrap();
        nearest(place(&world, body), asked);
        world.set_pose(body, other, turn, keep).unwrap();
        nearest(place(&world, body), other);
        if kind == BodyKind::Kinematic {
            world.set_kinematic_target(body, asked, turn).unwrap();
            world.step().unwrap();
            nearest(place(&world, body), asked);
        }
    }
}

/// What a body carries from step to step is part of the state: the hash sees it, and a place
/// that is set forgets it.
#[test]
fn what_is_carried_is_state_until_a_place_is_set() {
    let after = |speed: Real, set: bool| {
        let mut world = weightless();
        let body = dynamic(&mut world, ball(0.5), Vec3::ZERO);
        world
            .set_velocity(body, speed * Vec3::X, Vec3::ZERO)
            .unwrap();
        world.step().unwrap();
        world.set_velocity(body, Vec3::ZERO, Vec3::ZERO).unwrap();
        assert_eq!(place(&world, body), Vec3::ZERO);
        if set {
            let keep = TeleportVelocity::Keep;
            world
                .set_pose(body, Vec3::ZERO, Quat::IDENTITY, keep)
                .unwrap();
        }
        world.state_hash()
    };
    assert_ne!(after(1.0e-6, false), after(2.0e-6, false));
    assert_eq!(after(1.0e-6, true), after(2.0e-6, true));
}

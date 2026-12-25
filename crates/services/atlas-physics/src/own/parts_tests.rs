//! Bodies of several parts, each with its own contacts. They are made with `add_placed`, since
//! `add_body` refuses them until OWN-8.

use atlas_math::{Quat, Real, Vec3};

use super::contacts::{Contact, Name};
use super::{OwnBackend, ORIGIN};
use crate::{BodyDesc, BodyId, BodyKind, PhysicsBackend, PhysicsSettings, Shape};

/// A body of unit cubes at these places of its frame.
fn cubes(world: &mut OwnBackend, kind: BodyKind, at: Vec3, places: &[Vec3]) -> BodyId {
    let half_extents = Vec3::splat(0.5);
    let desc = BodyDesc::new(kind, Shape::Box { half_extents }, at);
    let places: Vec<_> = places.iter().map(|&at| (at, Quat::IDENTITY)).collect();
    world.add_placed(&desc, &places).unwrap()
}

/// Two cubes with a gap of a metre between them.
const APART: [Vec3; 2] = [Vec3::NEG_X, Vec3::X];

fn floor(world: &mut OwnBackend) -> BodyId {
    let half_extents = Vec3::new(5.0, 0.5, 5.0);
    let desc = BodyDesc::new(
        BodyKind::Static,
        Shape::Box { half_extents },
        -0.5 * Vec3::Y,
    );
    world.add_body(&desc).unwrap()
}

/// One body of two cubes, each on a floor of its own, after a second.
fn on_two_floors() -> (OwnBackend, [BodyId; 3]) {
    let mut world = OwnBackend::new(PhysicsSettings::default()).unwrap();
    let low = -0.5 * Vec3::Y;
    let floors = APART.map(|at| cubes(&mut world, BodyKind::Static, at + low, &[Vec3::ZERO]));
    let body = cubes(&mut world, BodyKind::Dynamic, 0.5 * Vec3::Y, &APART);
    run(&mut world, 60);
    (world, [floors[0], floors[1], body])
}

fn run(world: &mut OwnBackend, steps: u32) {
    for _ in 0..steps {
        world.step().unwrap();
    }
}

fn pushes(contact: &Contact) -> Vec<Real> {
    contact.points().iter().map(|p| p.push).collect()
}

fn parts(world: &OwnBackend) -> Vec<[Name; 2]> {
    world.contacts.list.iter().map(|c| c.names).collect()
}

fn near(a: Real, b: Real, part: Real) -> bool {
    (a - b).abs() < part * b.abs()
}

#[test]
fn a_pair_with_two_parts_keeps_two_areas() {
    let mut world = OwnBackend::new(PhysicsSettings::default()).unwrap();
    floor(&mut world);
    let body = cubes(&mut world, BodyKind::Dynamic, 0.5 * Vec3::Y, &APART);
    run(&mut world, 60);
    assert_eq!(
        world.step().unwrap().contact_pairs,
        1,
        "two areas, one pair"
    );
    let name = |collider, part| Name { collider, part };
    let ground = name(0, 0);
    let wanted = [[ground, name(1, 0)], [ground, name(1, 1)]];
    assert_eq!(parts(&world), wanted);
    let settings = PhysicsSettings::default();
    let state = world.body(body).unwrap();
    let h = settings.dt / f64::from(settings.solver.substeps) as Real;
    let weight = state.mass * settings.gravity.length() * h;
    for contact in &world.contacts.list {
        assert_eq!(contact.points().len(), 4);
        let carried: Real = pushes(contact).iter().sum();
        assert!(near(carried, 0.5 * weight, 0.01), "{carried} of {weight}");
    }
    assert!(near(state.position.y, 0.5, 1e-3), "{state:?}");
}

#[test]
fn a_part_that_leaves_takes_only_its_area() {
    let (mut world, [first, ..]) = on_two_floors();
    let before = world.contacts.list.clone();
    assert_eq!(before.len(), 2);
    assert!(pushes(&before[1]).iter().all(|&push| push > 0.0));
    // The second cube goes up within the body.
    let id = world.parts.of(2).map(|(id, _)| id).max().unwrap();
    world
        .parts
        .move_to(id, (Vec3::new(1.0, 5.0, 0.0), Quat::IDENTITY));
    world.find_contacts().unwrap();
    let [left] = world.contacts.list.as_slice() else {
        panic!("{:?}", parts(&world))
    };
    assert_eq!(left.names, before[0].names);
    assert_eq!(pushes(left), pushes(&before[0]));
    // And a floor that goes takes only what stood on it.
    let (mut world, _) = on_two_floors();
    world.remove_body(first).unwrap();
    world.find_contacts().unwrap();
    let [left] = world.contacts.list.as_slice() else {
        panic!("{:?}", parts(&world))
    };
    assert_eq!(left.names, before[1].names);
    assert_eq!(pushes(left), pushes(&before[1]));
}

#[test]
fn stored_pushes_follow_the_part() {
    let mut world = OwnBackend::new(PhysicsSettings::default()).unwrap();
    floor(&mut world);
    let places = [-2.0, 0.0, 2.0].map(|x| x * Vec3::X);
    cubes(&mut world, BodyKind::Dynamic, 0.5 * Vec3::Y, &places);
    world.find_contacts().unwrap();
    for (contact, push) in world.contacts.list.iter_mut().zip([1.0, 2.0, 3.0]) {
        for point in contact.points_mut() {
            point.push = push;
        }
    }
    let ids: Vec<u32> = (1..4).collect();
    let mut seen = |place| {
        world.parts.move_to(ids[0], (place, Quat::IDENTITY));
        world.find_contacts().unwrap();
        let list = &world.contacts.list;
        let seen = list.iter().map(|c| (c.names[1].part, pushes(c)[0]));
        seen.collect::<Vec<_>>()
    };
    assert_eq!(seen(places[0] + 5.0 * Vec3::Y), [(1, 2.0), (2, 3.0)]);
    assert_eq!(seen(places[0]), [(0, 0.0), (1, 2.0), (2, 3.0)], "a new one");
}

#[test]
fn a_contact_uses_its_own_softness() {
    let mut world = OwnBackend::new(PhysicsSettings::default()).unwrap();
    floor(&mut world);
    let bodies = [-2.0, 0.0, 2.0]
        .map(|x| Vec3::new(x, 0.5, 0.0))
        .map(|at| cubes(&mut world, BodyKind::Dynamic, at, &[Vec3::ZERO]));
    let softness: [Real; 3] = [5.0, 10.0, 20.0];
    for _ in 0..240 {
        world.find_contacts().unwrap();
        for (contact, hertz) in world.contacts.list.iter_mut().zip(softness) {
            contact.hertz = hertz;
        }
        world.solve();
    }
    for (body, hertz) in bodies.into_iter().zip(softness) {
        // A body on the ground is held twice as firmly.
        let rate = 2.0 * std::f64::consts::TAU as Real * hertz;
        let expected = 9.81 / (rate * rate);
        let sunk = 0.5 - world.body(body).unwrap().position.y;
        assert!(
            near(sunk, expected, 0.05),
            "{hertz}: {sunk}, not {expected}"
        );
    }
}

#[test]
fn a_contact_drags_with_its_own_surface_speed() {
    let mut world = OwnBackend::new(PhysicsSettings::default()).unwrap();
    floor(&mut world);
    let bodies = [-2.0, 2.0]
        .map(|x| Vec3::new(x, 0.5, 0.0))
        .map(|at| cubes(&mut world, BodyKind::Dynamic, at, &[Vec3::ZERO]));
    for _ in 0..60 {
        world.find_contacts().unwrap();
        // The floor under the first runs along z: what is on it goes with it.
        world.contacts.list[0].surface = -Vec3::Z;
        world.solve();
    }
    let [carried, still] = bodies.map(|body| world.body(body).unwrap().linear_velocity);
    assert!((carried - Vec3::Z).length() < 1e-3, "{carried}");
    assert!(still.length() < 1e-3, "{still}");
}

#[test]
fn the_parts_of_a_body_do_not_touch_each_other() {
    let mut world = OwnBackend::new(PhysicsSettings::default()).unwrap();
    let places = [0.4 * Vec3::NEG_X, 0.4 * Vec3::X];
    cubes(&mut world, BodyKind::Dynamic, Vec3::ZERO, &places);
    world.find_contacts().unwrap();
    assert_eq!(world.collision.contacts().len(), 1);
    assert!(world.contacts.list.is_empty(), "{:?}", parts(&world));
}

/// A part has its place and turn in the frame of the body, and its points are told from the
/// centre of the body.
#[test]
fn a_part_moves_and_turns_with_its_body() {
    let mut world = OwnBackend::new(PhysicsSettings::default()).unwrap();
    floor(&mut world);
    let quarter = std::f64::consts::FRAC_PI_2 as Real;
    let half_extents = Vec3::new(0.25, 1.0, 0.5);
    let at = Vec3::new(1.0, 3.0, 0.0);
    let mut desc = BodyDesc::new(BodyKind::Dynamic, Shape::Box { half_extents }, at);
    desc.rotation = Quat::from_rotation_z(quarter);
    // Along the x of the body, which is up; turned back, so its long side stands again.
    let place = (-2.0 * Vec3::X, Quat::from_rotation_z(-quarter));
    world.add_placed(&desc, &[place]).unwrap();
    world.find_contacts().unwrap();
    let [contact] = world.contacts.list.as_slice() else {
        panic!("{:?}", parts(&world))
    };
    assert_eq!(contact.points().len(), 4);
    for point in contact.points() {
        let foot = (at + point.arm_b - Vec3::X).abs();
        let corner = Vec3::new(0.25, 0.0, 0.5);
        assert!((foot - corner).length() < 1e-5, "{point:?}");
        let from_floor = point.arm_a - 0.5 * Vec3::Y;
        assert!((from_floor - at - point.arm_b).length() < 1e-5, "{point:?}");
        assert!(point.separation.abs() < 1e-5, "{point:?}");
    }
}

/// A static body is placed once, when it is added.
#[test]
fn a_static_body_of_two_parts_holds_what_stands_on_each() {
    let mut world = OwnBackend::new(PhysicsSettings::default()).unwrap();
    let places = [Vec3::ZERO, Vec3::new(3.0, 1.0, 0.0)];
    let low = Vec3::new(1.0, -0.5, 0.0);
    cubes(&mut world, BodyKind::Static, low, &places);
    for place in places {
        let at = low + place + Vec3::Y;
        let body = cubes(&mut world, BodyKind::Dynamic, at, &[Vec3::ZERO]);
        run(&mut world, 30);
        let state = world.body(body).unwrap();
        assert!((state.position - at).length() < 1e-3, "{state:?}");
    }
}

/// The numbers of the parts of a body need not follow each other, and the floor may come
/// between: the areas of a pair stay together, with the lower collider first.
#[test]
fn the_areas_of_a_pair_stay_together_whatever_the_numbers_of_its_parts() {
    let mut world = OwnBackend::new(PhysicsSettings::default()).unwrap();
    let gone = cubes(&mut world, BodyKind::Static, 9.0 * Vec3::Y, &[Vec3::ZERO]);
    floor(&mut world);
    cubes(
        &mut world,
        BodyKind::Dynamic,
        Vec3::new(0.0, 0.5, 3.0),
        &APART,
    );
    world.remove_body(gone).unwrap();
    let body = cubes(&mut world, BodyKind::Dynamic, 0.5 * Vec3::Y, &APART);
    run(&mut world, 60);
    assert_eq!(world.step().unwrap().contact_pairs, 2);
    let name = |collider, part| Name { collider, part };
    let wanted = [
        [name(0, 0), name(1, 0)],
        [name(0, 1), name(1, 0)],
        [name(1, 0), name(2, 0)],
        [name(1, 0), name(2, 1)],
    ];
    assert_eq!(parts(&world), wanted);
    let state = world.body(body).unwrap();
    assert!(near(state.position.y, 0.5, 1e-3), "{state:?}");
    assert!(state.linear_velocity.length() < 1e-3, "{state:?}");
}

#[test]
fn a_removed_body_gives_all_its_parts_back() {
    let mut world = OwnBackend::new(PhysicsSettings::default()).unwrap();
    let ids = |world: &OwnBackend| world.parts.of(0).map(|(id, _)| id).collect::<Vec<_>>();
    let body = cubes(&mut world, BodyKind::Dynamic, Vec3::ZERO, &APART);
    let first = ids(&world);
    assert_eq!(first.len(), 2);
    world.remove_body(body).unwrap();
    assert!(world.collision.is_empty());
    assert_eq!(ids(&world), []);
    let desc = BodyDesc::new(BodyKind::Dynamic, Shape::Sphere { radius: 0.5 }, Vec3::ZERO);
    world.add_placed(&desc, &[ORIGIN; 3]).unwrap();
    assert_eq!(ids(&world).into_iter().max(), Some(2), "numbers used again");
}

/// Dumb-bells thrown on a heap: the same hash at any number of threads.
#[test]
fn bodies_of_parts_have_one_hash_at_every_thread_count() {
    let run = |threads| {
        let mut world = OwnBackend::with_threads(PhysicsSettings::default(), threads).unwrap();
        floor(&mut world);
        for i in 0..12_u8 {
            let lean = 0.3 * Real::from(i % 3);
            let at = Vec3::new(lean, 0.6 + 1.1 * Real::from(i), -lean);
            cubes(&mut world, BodyKind::Dynamic, at, &APART);
        }
        let step = |_| {
            world.step().unwrap();
            world.state_hash()
        };
        (0..120).map(step).collect::<Vec<u64>>()
    };
    let one = run(1);
    for threads in [2, 4, 8] {
        assert_eq!(one, run(threads), "{threads} threads");
    }
}

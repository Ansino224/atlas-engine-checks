//! Bodies of several parts, each with its own contacts. They are made with `add_placed`, since
//! `add_body` refuses them until OWN-8.

use atlas_jobs::JobSystem;
use atlas_math::{Quat, Real, Vec3};

use super::contacts::{Contact, Name};
use super::{OwnBackend, ORIGIN, SMALL};
use crate::{BodyDesc, BodyId, BodyKind, PhysicsBackend, PhysicsSettings, Shape};

/// A body of unit cubes at these places of its frame.
fn cubes(world: &mut OwnBackend, kind: BodyKind, at: Vec3, places: &[Vec3]) -> BodyId {
    let half_extents = Vec3::splat(0.5);
    let mut desc = BodyDesc::new(kind, Shape::Box { half_extents }, at);
    desc.can_sleep = false;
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
        world.solve(None);
    }
    for (body, hertz) in bodies.into_iter().zip(softness) {
        let give = |hertz: Real| 9.81 / (std::f64::consts::TAU as Real * hertz).powi(2);
        // Less what the stiffest contact, 0.18 of 600 Hz, gives under its first three weights.
        let expected = give(hertz) - 3.0 * give(108.0);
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
        world.solve(None);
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
    assert_eq!(world.near.len(), 1);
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

/// Turned bodies of turned parts: the place of a part is not on the grid, so far away the
/// collision world rounds it. The contacts do not: they take one part from the other.
#[test]
fn bodies_of_parts_far_away_have_the_same_bits() {
    if Real::MANTISSA_DIGITS == f32::MANTISSA_DIGITS {
        return; // too few digits for the grid of places
    }
    let run = |origin: Vec3| {
        let mut world = OwnBackend::new(PhysicsSettings::default()).unwrap();
        let half_extents = Vec3::new(6.0, 0.5, 6.0);
        let slab = Shape::Box { half_extents };
        let ground = BodyDesc::new(BodyKind::Static, slab, origin - 0.5 * Vec3::Y);
        world.add_body(&ground).unwrap();
        let half_extents = Vec3::new(0.3, 0.4, 0.5);
        let mut bodies = Vec::new();
        for i in 0..8_u8 {
            let lean = 0.25 * Real::from(i % 3);
            let at = origin + Vec3::new(lean, 1.0 + Real::from(i), -lean);
            let mut desc = BodyDesc::new(BodyKind::Dynamic, Shape::Box { half_extents }, at);
            desc.rotation = Quat::from_rotation_z(0.3 * Real::from(i));
            let places = [-0.7, 0.7].map(|x| (x * Vec3::X, Quat::from_rotation_y(x)));
            bodies.push(world.add_placed(&desc, &places).unwrap());
        }
        let mut seen = Vec::new();
        for _ in 0..240 {
            world.step().unwrap();
            for &body in &bodies {
                let state = world.body(body).unwrap();
                seen.push((state.position - origin, state.rotation));
                seen.push((state.linear_velocity, Quat::IDENTITY));
            }
        }
        seen
    };
    let same = run(Vec3::ZERO) == run(Vec3::new(1.0e9, -1.0e9, 1.0e9));
    assert!(same, "the bits are not the same far away");
}

/// The collision world may see a part a rounding away from where it is; the pair is found all
/// the same as soon as it is within the margin, and no sooner.
#[test]
fn a_part_far_away_has_a_contact_from_the_same_gap_on() {
    if Real::MANTISSA_DIGITS == f32::MANTISSA_DIGITS {
        return; // too few digits for the grid of places
    }
    let grid: Real = 1.0 / 4_194_304.0;
    let contacts = |origin: Vec3, lever: Real, steps: Real| {
        let mut world = OwnBackend::new(PhysicsSettings::default()).unwrap();
        let low = 0.3717 * lever;
        cubes(&mut world, BodyKind::Static, origin, &[low * Vec3::Y]);
        // One part is a margin over the other, give or take a few steps of the grid.
        let height = ((1.02 + low - lever) / grid).round() * grid + steps * grid;
        let at = origin + height * Vec3::Y;
        cubes(&mut world, BodyKind::Dynamic, at, &[lever * Vec3::Y]);
        world.find_contacts().unwrap();
        world.contacts.list.len()
    };
    let mut found = 0;
    for i in 0..200_u8 {
        let lever = 0.3 + 0.003_141_592_6 * Real::from(i);
        for steps in [-1.0, 0.0, 1.0] {
            let near = contacts(Vec3::ZERO, lever, steps);
            found += near;
            for far in [1.0e9, -1.0e9] {
                let away = contacts(far * Vec3::Y, lever, steps);
                assert_eq!(away, near, "{far}, {lever}, {steps}");
            }
        }
    }
    assert!((201..400).contains(&found), "{found}");
}

/// What a body carries stays with it when another one leaves and it takes that place.
#[test]
fn what_is_carried_follows_its_body() {
    let mut world = OwnBackend::new(PhysicsSettings {
        gravity: Vec3::ZERO,
        ..PhysicsSettings::default()
    })
    .unwrap();
    let speeds: [Real; 3] = [1.0e-6, 2.0e-6, 3.0e-6];
    let bodies = speeds.map(|speed| {
        let at = 1.0e6 * speed * Vec3::Y;
        let shape = Shape::Sphere { radius: 0.1 };
        let mut desc = BodyDesc::new(BodyKind::Dynamic, shape, at);
        desc.linear_velocity = speed * Vec3::X;
        world.add_body(&desc).unwrap()
    });
    world.step().unwrap();
    world.remove_body(bodies[0]).unwrap();
    for (body, speed) in bodies.into_iter().zip(speeds).skip(1) {
        let rest = world.bodies.rest(world.bodies.place(body).unwrap());
        assert!(near(rest.x, speed * world.settings.dt, 1e-5), "{rest}");
    }
}

/// Two cubes that overlap by nearly the same along two axes: the smaller one decides, far away
/// too, where the collision world cannot tell them apart.
#[test]
fn a_part_far_away_leans_on_the_same_face() {
    if Real::MANTISSA_DIGITS == f32::MANTISSA_DIGITS {
        return; // too few digits for the grid of places
    }
    let normal = |origin: Vec3, levers: [Vec3; 2]| {
        let mut world = OwnBackend::new(PhysicsSettings::default()).unwrap();
        cubes(&mut world, BodyKind::Static, origin, &levers[..1]);
        cubes(&mut world, BodyKind::Dynamic, origin, &levers[1..]);
        world.find_contacts().unwrap();
        world.contacts.list[0].normal
    };
    for i in 0..20_u8 {
        let side = 0.8 + 0.0071 * Real::from(i);
        let lever = Vec3::new(side, side + 1.0e-8, 0.0);
        let far = Vec3::new(1.0e9, 1.0e9, 0.0);
        for levers in [[Vec3::ZERO, lever], [-lever, Vec3::ZERO]] {
            assert_eq!(normal(Vec3::ZERO, levers), Vec3::Y);
            assert_eq!(normal(far, levers), Vec3::Y, "{side}");
        }
    }
}

/// The collision world tells a pair by the numbers of its parts and a contact by its names, which
/// can be the other way round: the known normal turns with them.
#[test]
fn a_part_at_the_origin_with_a_late_number_is_held_from_below() {
    let mut world = OwnBackend::new(PhysicsSettings::default()).unwrap();
    let gone = cubes(&mut world, BodyKind::Static, 9.0 * Vec3::Y, &[Vec3::ZERO]);
    floor(&mut world);
    world.remove_body(gone).unwrap();
    let places = [3.0 * Vec3::Y, Vec3::ZERO];
    cubes(&mut world, BodyKind::Dynamic, 0.5 * Vec3::Y, &places);
    world.find_contacts().unwrap();
    let [contact] = world.contacts.list.as_slice() else {
        panic!("{:?}", parts(&world))
    };
    assert!(contact.names[0].part == 1, "the late part comes first");
    assert_eq!(contact.normal, -Vec3::Y);
    for point in contact.points() {
        assert!(point.separation.abs() < 1e-6, "{point:?}");
    }
}

#[test]
fn a_blow_at_the_true_centre_turns_nothing() {
    let mut world = OwnBackend::new(PhysicsSettings::default()).unwrap();
    let shape = Shape::Sphere { radius: 0.5 };
    let mut desc = BodyDesc::new(BodyKind::Dynamic, shape, Vec3::ZERO);
    desc.linear_velocity = Vec3::new(4.0e-6, 0.0, 5.0e-6);
    desc.gravity_scale = 0.0;
    let body = world.add_body(&desc).unwrap();
    world.step().unwrap();
    let centre = world.bodies.rest(world.bodies.place(body).unwrap());
    assert!(
        centre.length() > 1e-8,
        "{centre} is what the grid holds back"
    );
    world
        .apply_impulse_at_point(body, 1.0e6 * Vec3::Y, centre)
        .unwrap();
    assert_eq!(world.body(body).unwrap().angular_velocity, Vec3::ZERO);
}

/// Up to the limit the pairs are found one by one, beyond it by the collision world on a pool:
/// the one lent, or else one the world makes.
#[test]
fn only_a_world_past_the_limit_uses_a_pool() {
    let pool = JobSystem::new(2).unwrap();
    for lent in [None, Some(&pool)] {
        let mut world = OwnBackend::new(PhysicsSettings::default()).unwrap();
        floor(&mut world);
        cubes(&mut world, BodyKind::Dynamic, 0.5 * Vec3::Y, &[Vec3::ZERO]);
        for i in 2..SMALL {
            let at = Vec3::new(3.0 * i as Real, 50.0, 0.0);
            cubes(&mut world, BodyKind::Dynamic, at, &[Vec3::ZERO]);
        }
        let step = |world: &mut OwnBackend| match lent {
            Some(jobs) => world.step_on(jobs).unwrap(),
            None => world.step().unwrap(),
        };
        step(&mut world);
        assert_eq!(world.near.len(), 1);
        assert!(world.collision.contacts().is_empty());
        assert_eq!(world.own_threads(), 0);
        let near = world.contacts.list[0].names;

        world.near.clear();
        cubes(&mut world, BodyKind::Dynamic, 90.0 * Vec3::Y, &[Vec3::ZERO]);
        step(&mut world);
        assert!(world.near.is_empty());
        assert_eq!(world.collision.contacts().len(), 1);
        assert_eq!(world.contacts.list[0].names, near);
        assert_eq!(world.own_threads(), usize::from(lent.is_none()));
    }
}

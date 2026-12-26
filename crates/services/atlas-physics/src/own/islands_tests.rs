//! The groups of what touches, and a world in which bodies come, go, sleep and wake at random.

use atlas_jobs::JobSystem;
use atlas_math::{Quat, Real, StateHasher, Vec3};

use super::bodies::{steady, Bodies};
use super::contacts::{between, touching, Contact};
use super::islands::{reach, Groups};
use super::{OwnBackend, ORIGIN};
use crate::types::LoadSum;
use crate::{
    BodyDesc, BodyId, BodyKind, BodyLoad, PhysicsBackend, PhysicsSettings, Shape, TeleportVelocity,
};

#[test]
fn a_group_is_known_by_its_lowest_place() {
    let mut groups = Groups::new(7);
    for (a, b) in [(5, 4), (4, 2), (6, 1), (2, 5)] {
        groups.join(a, b);
    }
    let of: Vec<usize> = (0..7).map(|place| groups.of(place)).collect();
    assert_eq!(of, [0, 1, 2, 3, 2, 2, 1]);
}

/// A chain as long as a wall is wide has no end that a walk by calls would reach.
#[test]
fn a_long_chain_is_one_group() {
    let count = 100_000;
    let mut groups = Groups::new(count);
    for place in (1..count).rev() {
        groups.join(place, place - 1);
    }
    assert!((0..count).all(|place| groups.of(place) == 0));
}

#[test]
fn a_body_reaches_as_far_as_its_farthest_part() {
    let box_ = atlas_collision::Shape::cuboid([2.0, 3.0, 6.0]);
    assert!((reach(&box_, &[ORIGIN]) - 7.0).abs() < 1e-6);
    let capsule = atlas_collision::Shape::capsule(1.5, 0.5);
    let places = [ORIGIN, (4.0 * Vec3::Z, Quat::IDENTITY)];
    assert!((reach(&capsule, &places) - 6.0).abs() < 1e-6);
}

#[test]
fn a_load_is_steady_within_a_thousandth_in_each_of_its_parts() {
    let full = BodyLoad::default()
        .with_acceleration(3.0 * Vec3::Y)
        .with_force(200.0 * Vec3::X)
        .with_torque(7.0 * Vec3::Z)
        .with_drag(5.0, Vec3::X)
        .with_angular_drag(4.0, Vec3::Y);
    let sum = |load: &BodyLoad| {
        let mut sum = LoadSum::default();
        sum.add(load);
        sum
    };
    let was = sum(&full);
    assert!(steady(&was, &was));
    let nothing = LoadSum::default();
    assert!(steady(&nothing, &nothing));
    assert!(!steady(&was, &nothing) && !steady(&nothing, &was));
    let parts: [fn(&mut LoadSum, Real); 7] = [
        |load, by| load.acceleration.y *= by,
        |load, by| load.force.x *= by,
        |load, by| load.torque.z *= by,
        |load, by| load.drag *= by,
        |load, by| load.drag_push.x *= by,
        |load, by| load.angular_drag *= by,
        |load, by| load.angular_push.y *= by,
    ];
    for (number, change) in parts.into_iter().enumerate() {
        for (by, same) in [(1.0005, true), (0.9995, true), (1.002, false), (0.0, false)] {
            let mut now = was;
            change(&mut now, by);
            assert_eq!(steady(&was, &now), same, "part {number} times {by}");
            // The least of a load that was not there is a change.
            let mut least = nothing;
            least.torque.x = Real::MIN_POSITIVE.sqrt();
            assert!(!steady(&nothing, &least));
        }
    }
}

/// Everything that has to be true of who sleeps, whatever happened.
fn check(world: &OwnBackend) {
    let bodies = &world.bodies;
    for (table, asleep) in [(&bodies.dynamic, false), (&bodies.asleep, true)] {
        for (index, slot) in table.common.slot.iter().enumerate() {
            let place = bodies.at(*slot).unwrap();
            assert_eq!((place.index, place.asleep), (index, asleep));
            for (part, _) in world.parts.of(*slot) {
                let seen = [&world.collision, &world.islands.collision];
                let seen = seen.map(|world| world.get(part).is_some());
                assert_eq!(seen, [!asleep, asleep]);
            }
        }
    }
    let sleeps = |slot: u32| bodies.at(slot).is_some_and(|place| place.asleep);
    let none = |contact: &Contact| !sleeps(contact.pair.0) && !sleeps(contact.pair.1);
    assert!(world.contacts.list.iter().all(none));
    let (mut count, mut pairs) = (0, 0);
    for (id, island) in &world.islands.list {
        assert!(!island.bodies.is_empty());
        let mine = |slot: u32| world.islands.of[slot as usize] == *id;
        assert!(island
            .bodies
            .iter()
            .all(|slot| sleeps(*slot) && mine(*slot)));
        for contact in &island.contacts {
            for slot in [contact.link.a, contact.link.b].into_iter().flatten() {
                assert!(sleeps(slot) && mine(slot));
            }
        }
        assert_eq!(island.pairs, touching(&island.contacts));
        (count, pairs) = (count + island.bodies.len(), pairs + island.pairs);
    }
    assert_eq!((count, pairs), (bodies.asleep.len(), world.islands.pairs));
}

/// No body that is awake is beside one that sleeps once the contacts are made, each tested
/// against each.
fn check_beside(world: &OwnBackend) {
    let worlds = [&world.collision, &world.islands.collision];
    let parts = |slots: &[u32]| -> Vec<u32> {
        let of = |slot: &u32| world.parts.of(*slot).map(|(part, _)| part);
        slots.iter().flat_map(of).collect()
    };
    let bodies = &world.bodies;
    for a in parts(&bodies.dynamic.common.slot) {
        for b in parts(&bodies.asleep.common.slot) {
            let met = between(&worlds, bodies, &world.parts, (a, b), &world.settings);
            assert!(met.is_none(), "{met:?}");
        }
    }
}

/// Numbers in a fixed order that looks like none.
struct Dice(u64);

impl Dice {
    fn below(&mut self, count: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % count
    }

    fn metres(&mut self, most: u64) -> Real {
        Real::from(self.below(most * 8) as u16) / 8.0
    }

    fn place(&mut self) -> Vec3 {
        Vec3::new(self.metres(6), 0.5 + self.metres(4), self.metres(6))
    }
}

/// Does one thing at random to a world.
fn meddle(world: &mut OwnBackend, bodies: &mut Vec<BodyId>, dice: &mut Dice) {
    let which = dice.below(bodies.len() as u64 + 1) as usize;
    let at = dice.place();
    let Some(&body) = bodies.get(which) else {
        let half_extents = Vec3::splat(0.5);
        let shape = match dice.below(3) {
            0 => Shape::Sphere { radius: 0.4 },
            _ => Shape::Box { half_extents },
        };
        let kinds = [BodyKind::Dynamic, BodyKind::Static, BodyKind::Kinematic];
        let kind = kinds[dice.below(5).saturating_sub(2) as usize];
        let mut desc = BodyDesc::new(kind, shape, at);
        desc.sleeping = dice.below(2) == 0;
        bodies.push(world.add_body(&desc).unwrap());
        return;
    };
    let (turn, clear) = (Quat::IDENTITY, TeleportVelocity::Clear);
    let kinematic = world.body(body).unwrap().kind == BodyKind::Kinematic;
    match dice.below(7) {
        0 => {
            world.remove_body(body).unwrap();
            bodies.remove(which);
        }
        1 => world.set_pose(body, at, turn, clear).unwrap(),
        2 => world.apply_impulse(body, 300.0 * Vec3::Y).unwrap(),
        3 => {
            let push = BodyLoad::default().with_force(100.0 * Vec3::X);
            world.add_loads(&[(body, push)]).unwrap();
        }
        _ if kinematic => world.set_kinematic_target(body, at, turn).unwrap(),
        // A body that joins those there are.
        _ => {
            let more = bodies.len();
            if more < 24 {
                let half_extents = Vec3::new(0.5, 0.25, 0.5);
                let shape = Shape::Box { half_extents };
                let desc = BodyDesc::new(BodyKind::Dynamic, shape, at);
                bodies.push(world.add_body(&desc).unwrap());
            }
        }
    }
}

/// A floor and what `seed` makes happen on it for a thousand steps; the hash of it all, and in
/// how many steps something slept beside something awake.
fn at_random(seed: u64, jobs: Option<&JobSystem>) -> (u64, u32) {
    let mut world = OwnBackend::new(PhysicsSettings::default()).unwrap();
    let half_extents = Vec3::new(20.0, 0.5, 20.0);
    let slab = Shape::Box { half_extents };
    let floor = BodyDesc::new(BodyKind::Static, slab, -0.5 * Vec3::Y);
    world.add_body(&floor).unwrap();
    let mut dice = Dice(seed);
    let (mut bodies, mut hasher, mut both) = (Vec::new(), StateHasher::new(), 0);
    for step in 0..1_000 {
        if step % 100 < 20 || dice.below(40) == 0 {
            meddle(&mut world, &mut bodies, &mut dice);
            check(&world);
        }
        let mut stages = match jobs {
            Some(jobs) => world.stages_on(jobs),
            None => world.stages(),
        };
        stages.run().unwrap();
        stages.run().unwrap();
        check_beside(stages.world());
        stages.finish().unwrap();
        check(&world);
        hasher.write_u64(world.state_hash());
        let report = world.sleep();
        both += u32::from(report.awake > 0 && report.asleep > 0);
    }
    (hasher.finish(), both)
}

#[test]
fn whatever_happens_the_sleepers_and_the_awake_stay_apart() {
    let mut both = 0;
    for seed in 1..=12 {
        let one = at_random(seed, None);
        both += one.1;
        if seed <= 3 {
            let jobs = JobSystem::new(4).unwrap();
            assert_eq!(one, at_random(seed, Some(&jobs)), "seed {seed}");
        }
    }
    assert!(both > 500, "{both} steps with sleepers and others");
}

/// A plank put asleep on two cubes that sleep by themselves makes one island of the three, with
/// the pairs of all.
#[test]
fn a_sleeper_that_joins_two_islands_joins_their_pairs() {
    let mut world = OwnBackend::new(PhysicsSettings::default()).unwrap();
    let add = |world: &mut OwnBackend, kind, half_extents: Vec3, at: Vec3, sleeping| {
        let mut desc = BodyDesc::new(kind, Shape::Box { half_extents }, at);
        desc.sleeping = sleeping;
        world.add_body(&desc).unwrap()
    };
    let floor = Vec3::new(9.0, 0.5, 9.0);
    add(&mut world, BodyKind::Static, floor, -0.5 * Vec3::Y, false);
    for x in [0.0, 3.0] {
        let at = Vec3::new(x, 0.5, 0.0);
        let half = Vec3::splat(0.5);
        add(&mut world, BodyKind::Dynamic, half, at, false);
    }
    for _ in 0..120 {
        world.step().unwrap();
    }
    assert_eq!((world.sleep().islands, world.islands.pairs), (2, 2));
    let at = Vec3::new(1.5, 1.249, 0.0);
    let half = Vec3::new(2.0, 0.25, 0.5);
    add(&mut world, BodyKind::Dynamic, half, at, true);
    world.step().unwrap();
    check(&world);
    assert_eq!((world.sleep().islands, world.islands.pairs), (1, 4));
}

/// Islands that wake in another order than that of their contacts lose none of what they carry.
#[test]
fn every_contact_that_wakes_keeps_its_push() {
    let mut world = OwnBackend::new(PhysicsSettings::default()).unwrap();
    let slab = |half_extents| Shape::Box { half_extents };
    let floor = slab(Vec3::new(20.0, 0.5, 9.0));
    let floor = BodyDesc::new(BodyKind::Static, floor, -0.5 * Vec3::Y);
    world.add_body(&floor).unwrap();
    let cubes: Vec<BodyId> = (0..10_u8)
        .map(|i| {
            let at = Vec3::new(3.0 * Real::from(i % 5), 0.5 + Real::from(i / 5), 0.0);
            let desc = BodyDesc::new(BodyKind::Dynamic, slab(Vec3::splat(0.5)), at);
            world.add_body(&desc).unwrap()
        })
        .collect();
    for _ in 0..300 {
        world.step().unwrap();
    }
    assert_eq!(world.sleep().islands, 5);
    // They fell asleep in one step, and each has its own contacts.
    check(&world);
    for i in [3, 0, 4, 1, 2] {
        world.wake(Bodies::slot(cubes[i])).unwrap();
    }
    world.find_contacts().unwrap();
    assert_eq!(world.contacts.list.len(), 10);
    for contact in &world.contacts.list {
        assert!(contact.points().iter().all(|point| point.push > 0.0));
    }
}

/// The slot of a body that woke is found again among the awake, and one that never slept has
/// kept its place.
#[test]
fn bodies_change_arrays_and_keep_what_is_theirs() {
    let mut world = OwnBackend::new(PhysicsSettings::default()).unwrap();
    let bodies: Vec<BodyId> = [1.0, 2.0, 3.0, 4.0]
        .into_iter()
        .map(|x: Real| {
            let shape = Shape::Sphere { radius: 0.1 * x };
            let desc = BodyDesc::new(BodyKind::Dynamic, shape, 5.0 * x * Vec3::X);
            world.add_body(&desc).unwrap()
        })
        .collect();
    let states = |world: &OwnBackend| -> Vec<(Vec3, Real)> {
        let of = |body: &BodyId| world.body(*body).unwrap();
        let of = |body| (of(body).position, of(body).mass);
        bodies.iter().map(of).collect()
    };
    let before = states(&world);
    let slots: Vec<u32> = bodies.iter().map(|body| Bodies::slot(*body)).collect();
    world
        .lay_down(vec![slots[0], slots[2]], Vec::new())
        .unwrap();
    check(&world);
    assert_eq!(states(&world), before);
    world.lay_down(vec![slots[3]], Vec::new()).unwrap();
    world.wake(slots[2]).unwrap();
    check(&world);
    assert_eq!(states(&world), before);
    let report = world.sleep();
    assert_eq!((report.awake, report.asleep, report.islands), (3, 1, 1));
}

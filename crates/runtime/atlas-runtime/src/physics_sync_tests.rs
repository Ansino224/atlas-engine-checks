//! The physics sync builds a body description only for entities that are new to it (found
//! through the change ticks of their chunks), and removes the bodies of entities that lost
//! their components or were despawned.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use atlas_ecs::World;
use atlas_math::{Transform, Vec3};
use atlas_physics::rapier::RapierBackend;
use atlas_physics::PhysicsSettings;
use atlas_scene::{CollisionLayers, LocalTransform};

use crate::physics::{wanted, CharacterController, Collider, RigidBody};
use crate::physics_world::Physics;

fn at(x: f64) -> LocalTransform {
    LocalTransform(Transform {
        translation: Vec3::new(x * 3.0, 0.0, 0.0),
        ..Transform::default()
    })
}

fn boxes(world: &mut World, from: u32, count: u32) {
    world
        .spawn_batch(
            (from..from + count)
                .map(|i| (RigidBody::default(), Collider::default(), at(f64::from(i)))),
        )
        .unwrap();
}

/// One tick of the sync: the descriptions built, and the bodies after the sync.
fn tick(world: &mut World, physics: &mut Physics) -> (usize, usize) {
    let new = wanted(world, physics).unwrap();
    let built = new.len();
    assert!(physics.sync(world, new).unwrap().is_none());
    world.advance_tick();
    (built, physics.bodies())
}

#[test]
fn physics_sync_builds_only_changed_bodies() {
    let backend = RapierBackend::new(PhysicsSettings::default()).unwrap();
    let mut physics = Physics::new(Box::new(backend));
    let mut world = World::new();
    boxes(&mut world, 0, 100);
    assert_eq!(
        tick(&mut world, &mut physics),
        (100, 100),
        "the first sync sees all"
    );
    assert_eq!(tick(&mut world, &mut physics), (0, 100), "nothing changed");

    boxes(&mut world, 100, 3);
    let walker = world
        .spawn((CharacterController::default(), at(500.0)))
        .unwrap();
    assert_eq!(
        tick(&mut world, &mut physics),
        (4, 104),
        "three boxes and a character"
    );
    assert!(physics.character(walker).is_some());
    assert_eq!(tick(&mut world, &mut physics), (0, 104));

    // Writing the pose of a body (what the step does every tick) builds nothing.
    let some = world.iter_entities().next().unwrap();
    world
        .get_mut::<LocalTransform>(some)
        .unwrap()
        .0
        .translation
        .y = 1.0;
    assert_eq!(tick(&mut world, &mut physics), (0, 104));

    // A lost component and a despawn remove the bodies without building any.
    world.remove::<Collider>(some);
    world.despawn(walker);
    assert_eq!(tick(&mut world, &mut physics), (0, 102));
    assert!(physics.character(walker).is_none());

    // A disabled component removes the body; enabling it again brings it back.
    let other = world
        .iter_entities()
        .find(|e| physics.body_of(*e).is_some())
        .unwrap();
    world.set_enabled::<RigidBody>(other, false);
    assert_eq!(tick(&mut world, &mut physics).1, 101);
    world.set_enabled::<RigidBody>(other, true);
    assert_eq!(tick(&mut world, &mut physics).1, 102);
}

#[test]
fn layers_turned_off_while_others_are_turned_on_are_seen() {
    let backend = RapierBackend::new(PhysicsSettings::default()).unwrap();
    let mut physics = Physics::new(Box::new(backend));
    let mut world = World::new();
    let layers = CollisionLayers {
        layers: "3".to_owned(),
        ..CollisionLayers::default()
    };
    let rows = (0..2_u32).map(|i| {
        let place = at(f64::from(i));
        (
            RigidBody::default(),
            Collider::default(),
            place,
            layers.clone(),
        )
    });
    let boxes = world.spawn_batch(rows).unwrap();
    assert!(world.set_enabled::<CollisionLayers>(boxes[1], false));
    assert_eq!(tick(&mut world, &mut physics), (2, 2));
    assert_eq!(tick(&mut world, &mut physics), (0, 2), "nothing changed");
    // As many components are off as before, so only the marks tell.
    assert!(world.set_enabled::<CollisionLayers>(boxes[0], false));
    assert!(world.set_enabled::<CollisionLayers>(boxes[1], true));
    assert_eq!(
        tick(&mut world, &mut physics),
        (2, 2),
        "both are made again"
    );
}

#[test]
fn physics_sync_reads_every_chunk_after_a_rewound_tick() {
    let backend = RapierBackend::new(PhysicsSettings::default()).unwrap();
    let mut physics = Physics::new(Box::new(backend));
    let mut world = World::new();
    world.set_tick(5);
    boxes(&mut world, 0, 2);
    assert_eq!(tick(&mut world, &mut physics), (2, 2));
    // A world put back to an earlier tick: its chunks carry ticks older than the last sync.
    world.set_tick(1);
    boxes(&mut world, 2, 1);
    assert_eq!(tick(&mut world, &mut physics), (1, 3));
}

#[test]
fn physics_sync_reads_every_chunk_after_a_world_swap() {
    let backend = RapierBackend::new(PhysicsSettings::default()).unwrap();
    let mut physics = Physics::new(Box::new(backend));
    let mut world = World::new();
    world.set_tick(5);
    boxes(&mut world, 0, 2);
    assert_eq!(tick(&mut world, &mut physics), (2, 2));
    // A restored snapshot: its chunks carry ticks older than the last sync, its clock does not,
    // and its entities reuse the indices of the old ones with newer generations.
    let mut restored = World::new();
    restored.set_tick(1);
    let stale: Vec<_> = (0..2)
        .map(|_| restored.spawn((at(9.0),)).unwrap())
        .collect();
    for entity in stale {
        restored.despawn(entity);
    }
    boxes(&mut restored, 0, 2);
    restored.set_tick(world.tick());
    let _ = world.replace(restored);
    assert_eq!(
        tick(&mut world, &mut physics),
        (2, 2),
        "the old bodies go, the new ones come"
    );
    // The sync took the new generation: the next one reads only the changed chunks again.
    assert_eq!(physics.scan_since(&world), Some(world.tick() - 1));
}

#[test]
fn physics_sync_reads_every_chunk_of_a_rewound_world_or_one_assigned_over_it() {
    let backend = RapierBackend::new(PhysicsSettings::default()).unwrap();
    let mut physics = Physics::new(Box::new(backend));
    let mut world = World::new();
    world.set_tick(5);
    boxes(&mut world, 0, 2);
    assert_eq!(tick(&mut world, &mut physics), (2, 2));
    // A spawn at an old tick, with the clock back where it was.
    let clock = world.tick();
    world.set_tick(1);
    boxes(&mut world, 2, 1);
    world.set_tick(clock);
    assert!(physics.scan_since(&world).is_none() && physics.changed_since(&world).is_none());
    assert_eq!(tick(&mut world, &mut physics), (1, 3));
    // Another world in its place, with the same generation, more entities and old stamps.
    let mut other = World::new();
    boxes(&mut other, 0, 5);
    other.set_tick(world.tick());
    assert_eq!(other.generation(), world.generation());
    world = other;
    assert!(physics.scan_since(&world).is_none() && physics.changed_since(&world).is_none());
    assert_eq!(tick(&mut world, &mut physics).1, 5);
}

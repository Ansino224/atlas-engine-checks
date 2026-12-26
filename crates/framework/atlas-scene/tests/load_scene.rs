//! Tests of the scene that the load benchmark generates. The generator is the file the benchmark
//! uses too (`benches/load/scene.rs`), so the benchmark measures what these tests check.

#[path = "../benches/load/scene.rs"]
mod scene;

use std::time::Instant;

use atlas_ecs::{Entity, World};
use atlas_format::{check_references, parse, Limits};
use atlas_math::Transform;
use atlas_scene::{
    build_flat_registered, propagate, spawn_flat_registered, LocalTransform, Parent, WorldMatrix,
};

/// Houses and entities of the three sizes of the benchmark.
const SIZES: [(usize, usize); 3] = [(125, 1_000), (1_250, 10_000), (12_500, 100_000)];

/// The entity of each row, its transform and its parent, in table order.
type Snapshot = Vec<Option<(Transform, Option<Entity>)>>;

fn snapshot(world: &World, entities: &[Entity]) -> Snapshot {
    entities
        .iter()
        .map(|&e| {
            world
                .get::<LocalTransform>(e)
                .map(|l| (l.0, world.get::<Parent>(e).map(|p| p.0)))
        })
        .collect()
}

#[test]
fn the_generated_scene_has_the_requested_number_of_entities_for_each_size() {
    for (houses, entities) in SIZES {
        let flat = scene::prepare(houses).unwrap();
        assert_eq!(flat.entities.len(), entities, "houses: {houses}");
        assert_eq!(houses * scene::ENTITIES_PER_HOUSE, entities);
    }
}

#[test]
fn the_generated_scene_loads_through_the_registry_and_passes_check_references() {
    let houses = 125;
    let text = scene::scene_text(houses);
    let document = parse(scene::SCENE_FILE, &text, &Limits::default()).unwrap();
    check_references(scene::SCENE_FILE, &document.value).unwrap();
    let flat = scene::prepare(houses).unwrap();
    let registry = scene::registry().unwrap();
    let mut world = World::new();
    let spawned = spawn_flat_registered(&mut world, &flat, &registry).unwrap();
    assert_eq!(spawned.len(), 1_000);
    propagate(&mut world).unwrap();
    assert!(spawned
        .iter()
        .all(|&e| world.get::<WorldMatrix>(e).is_some()));
}

#[test]
fn the_generator_is_deterministic_for_the_same_size() {
    let houses = 125;
    assert_eq!(scene::scene_text(houses), scene::scene_text(houses));
    let registry = scene::registry().unwrap();
    let first = scene::prepare(houses).unwrap();
    let second = scene::prepare(houses).unwrap();
    let mut a = World::new();
    let mut b = World::new();
    let ids_a = spawn_flat_registered(&mut a, &first, &registry).unwrap();
    let ids_b = spawn_flat_registered(&mut b, &second, &registry).unwrap();
    assert_eq!(ids_a, ids_b);
    assert_eq!(a.len(), 1_000, "two empty worlds would be equal");
    assert_eq!(
        scene::world_hash(&a).unwrap(),
        scene::world_hash(&b).unwrap()
    );
}

#[test]
fn registry_load_and_bulk_load_give_the_same_world_hash_for_the_generated_scene() {
    let registry = scene::registry().unwrap();
    for houses in [125, 1_250] {
        let flat = scene::prepare(houses).unwrap();
        let mut by_registry = World::new();
        let registered = spawn_flat_registered(&mut by_registry, &flat, &registry).unwrap();
        let mut by_bulk = World::new();
        let bulk = scene::spawn_bulk_rows(&mut by_bulk, &flat).unwrap();
        assert_eq!(registered, bulk, "same identifiers, houses: {houses}");
        assert_eq!(by_registry.len(), houses * scene::ENTITIES_PER_HOUSE);
        assert_eq!(
            scene::world_hash(&by_registry).unwrap(),
            scene::world_hash(&by_bulk).unwrap(),
            "same world hash, houses: {houses}"
        );
        assert_eq!(
            snapshot(&by_registry, &registered),
            snapshot(&by_bulk, &bulk),
            "same transforms and parents, houses: {houses}"
        );
        propagate(&mut by_registry).unwrap();
        propagate(&mut by_bulk).unwrap();
        let matrices = |world: &World| -> Vec<Option<WorldMatrix>> {
            registered
                .iter()
                .map(|&e| world.get::<WorldMatrix>(e).copied())
                .collect()
        };
        assert_eq!(matrices(&by_registry), matrices(&by_bulk));
    }
}

#[test]
fn the_pieces_spawned_with_bundles_and_through_the_registry_give_the_same_world_hash() {
    let registry = scene::registry().unwrap();
    let pieces = scene::pieces_only(&scene::prepare(125).unwrap());
    let mut by_bundle = World::new();
    scene::spawn_pieces_with_bundles(&mut by_bundle, &pieces).unwrap();
    let mut by_registry = World::new();
    spawn_flat_registered(&mut by_registry, &pieces, &registry).unwrap();
    assert_eq!(by_bundle.len(), 875);
    assert_eq!(
        scene::world_hash(&by_bundle).unwrap(),
        scene::world_hash(&by_registry).unwrap()
    );
}

#[test]
fn building_the_rows_without_a_world_gives_three_components_per_entity() {
    let registry = scene::registry().unwrap();
    let flat = scene::prepare(125).unwrap();
    assert_eq!(build_flat_registered(&flat, &registry).unwrap(), 3_000);
}

#[test]
fn loading_100000_entities_takes_under_sixty_seconds() {
    let start = Instant::now();
    let flat = scene::prepare(12_500).unwrap();
    let registry = scene::registry().unwrap();
    let mut world = World::new();
    spawn_flat_registered(&mut world, &flat, &registry).unwrap();
    propagate(&mut world).unwrap();
    assert_eq!(world.len(), 100_000);
    assert!(start.elapsed().as_secs_f64() < 60.0);
}

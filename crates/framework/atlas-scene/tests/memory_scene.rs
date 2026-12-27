//! Tests of the memory accounting of the generated scene. The generator and the accounting are
//! the files the memory benchmark uses (`benches/load/scene.rs`, `benches/load/accounting.rs`),
//! so the benchmark measures what these tests check.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

#[path = "../benches/load/accounting.rs"]
#[expect(
    dead_code,
    reason = "the test uses one function of the shared module; the benchmark uses the rest"
)]
mod accounting;
#[path = "../benches/load/scene.rs"]
#[expect(
    dead_code,
    reason = "the test uses part of the shared generator; the benchmark and the load tests use the rest"
)]
mod scene;

use atlas_ecs::World;
use atlas_scene::{propagate, spawn_flat_registered};

/// Loads the generated scene of `houses` houses into a fresh world, with the hierarchy pass.
fn loaded_world(houses: usize) -> (World, usize) {
    let flat = scene::prepare(houses).unwrap();
    let registry = scene::registry().unwrap();
    let mut world = World::new();
    spawn_flat_registered(&mut world, &flat, &registry).unwrap();
    propagate(&mut world).unwrap();
    (world, flat.entities.len())
}

#[test]
fn accounting_sums_to_the_report_for_the_generated_scene() {
    let (world, entities) = loaded_world(125);
    let report = world.memory_report();
    let layers = accounting::world_layers(&world);

    assert_eq!(report.entities, entities);
    assert_eq!(layers.total(), report.total_bytes() + layers.label_heap);
    assert_eq!(layers.components_in_use, report.column_bytes_in_use);
    assert_eq!(layers.entity_list_in_use, report.entity_list_bytes_in_use);
    assert_eq!(
        layers.unused_capacity,
        report.column_bytes_allocated - report.column_bytes_in_use
            + report.entity_list_bytes_allocated
            - report.entity_list_bytes_in_use
    );
}

#[test]
fn a_thousand_entities_account_for_less_than_ten_megabytes() {
    let (world, entities) = loaded_world(125);
    assert_eq!(entities, 1_000);
    let layers = accounting::world_layers(&world);
    assert!(
        layers.total() < 10 * 1024 * 1024,
        "{} bytes",
        layers.total()
    );
}

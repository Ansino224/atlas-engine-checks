//! Tests of `World::memory_report`: the structural accounting of a world.

use std::mem::size_of;

use crate::{ColumnReport, Entity, MemoryReport, World, CHUNK_CAPACITY};

#[derive(Debug, PartialEq, Clone, Copy)]
struct Pos(f64, f64);
#[derive(Debug, PartialEq, Clone, Copy)]
struct Tag(u8);

/// The column of a component type, by the end of its type name.
fn column<'a>(report: &'a MemoryReport, name: &str) -> &'a ColumnReport {
    report
        .columns
        .iter()
        .find(|c| c.type_name.ends_with(name))
        .unwrap_or_else(|| panic!("no column for {name}"))
}

#[test]
fn memory_report_counts_rows_chunks_and_archetypes_of_a_small_world() {
    let mut world = World::new();
    for i in 0..3 {
        world.spawn((Pos(f64::from(i), 0.0),)).unwrap();
    }
    world.spawn((Pos(9.0, 9.0), Tag(1))).unwrap();
    world.spawn((Pos(8.0, 8.0), Tag(2))).unwrap();

    let report = world.memory_report();
    assert_eq!(report.entities, 5);
    assert_eq!(report.archetypes, 2);
    assert_eq!(report.chunks, 2);
    assert_eq!(report.empty_chunks, 0);
    assert_eq!(report.row_slots, 2 * CHUNK_CAPACITY);
    assert_eq!(report.index_slots, 5);
    assert_eq!(column(&report, "Pos").rows, 5);
    assert_eq!(column(&report, "Tag").rows, 2);

    // One entity more than a chunk holds: a second chunk of the same archetype.
    let mut big = World::new();
    let bundles: Vec<(Pos, Tag)> = (0..=CHUNK_CAPACITY)
        .map(|i| (Pos(i as f64, 0.0), Tag(0)))
        .collect();
    big.spawn_bulk(bundles).unwrap();
    let report = big.memory_report();
    assert_eq!(report.entities, CHUNK_CAPACITY + 1);
    assert_eq!(report.archetypes, 1);
    assert_eq!(report.chunks, 2);
    assert_eq!(report.row_slots, 2 * CHUNK_CAPACITY);
}

#[test]
fn memory_report_bytes_per_row_equals_the_sum_of_component_sizes_plus_bookkeeping() {
    let mut world = World::new();
    let bundles: Vec<(Pos, Tag)> = (0..10).map(|i| (Pos(f64::from(i), 0.0), Tag(0))).collect();
    world.spawn_bulk(bundles).unwrap();

    let report = world.memory_report();
    let pos = column(&report, "Pos");
    assert_eq!(pos.element_size, size_of::<Pos>());
    assert_eq!(pos.element_size, 16);
    assert_eq!(column(&report, "Tag").element_size, size_of::<Tag>());
    assert_eq!(pos.rows, 10);
    assert!(pos.capacity >= pos.rows);

    // Rows in use: the components (16 + 1 bytes) and the entity identifier of each row.
    assert_eq!(
        report.column_bytes_in_use + report.entity_list_bytes_in_use,
        10 * (size_of::<Pos>() + size_of::<Tag>() + size_of::<Entity>())
    );
    // Allocated bytes never go below the bytes in use, and the index keeps at least the
    // generation and the alive flag of each slot.
    assert!(report.column_bytes_allocated >= report.column_bytes_in_use);
    assert!(report.entity_list_bytes_allocated >= report.entity_list_bytes_in_use);
    assert!(report.index_bytes >= report.index_slots * (size_of::<u32>() + size_of::<bool>()));
    assert_eq!(
        report.total_bytes(),
        report.column_bytes_allocated
            + report.entity_list_bytes_allocated
            + report.change_mark_bytes
            + report.chunk_structure_bytes
            + report.archetype_structure_bytes
            + report.index_bytes
            + report.archetype_index_bytes
    );
}

#[test]
fn memory_report_changes_after_despawn_and_spawn() {
    let mut world = World::new();
    let bundles: Vec<(Pos, Tag)> = (0..10).map(|i| (Pos(f64::from(i), 0.0), Tag(0))).collect();
    let entities = world.spawn_bulk(bundles).unwrap();
    for entity in &entities[..4] {
        assert!(world.despawn(*entity));
    }

    // The rows leave the chunk, the slots stay reserved for reuse, the capacity stays.
    let report = world.memory_report();
    assert_eq!(report.entities, 6);
    assert_eq!(column(&report, "Pos").rows, 6);
    assert_eq!(report.index_slots, 10);
    assert_eq!(report.chunks, 1);
    assert_eq!(report.empty_chunks, 0);
    assert_eq!(report.row_slots - report.entities, CHUNK_CAPACITY - 6);
    let allocated = report.column_bytes_allocated;

    // Four new entities take the freed slots: no new slot, no growth of the columns.
    let more: Vec<(Pos, Tag)> = (0..4).map(|i| (Pos(f64::from(i), 1.0), Tag(1))).collect();
    world.spawn_bulk(more).unwrap();
    let report = world.memory_report();
    assert_eq!(report.entities, 10);
    assert_eq!(report.index_slots, 10);
    assert_eq!(report.column_bytes_allocated, allocated);
}

#[test]
fn memory_report_keeps_the_capacity_of_the_open_chunk_emptied_by_despawning() {
    let mut world = World::new();
    let bundles: Vec<(Pos, Tag)> = (0..10).map(|i| (Pos(f64::from(i), 0.0), Tag(0))).collect();
    let entities = world.spawn_bulk(bundles).unwrap();
    for entity in entities {
        assert!(world.despawn(entity));
    }

    let report = world.memory_report();
    assert_eq!(report.entities, 0);
    assert_eq!(report.chunks, 1);
    assert_eq!(report.empty_chunks, 1);
    assert_eq!(report.column_bytes_in_use, 0);
    assert!(report.column_bytes_allocated > 0);
    assert_eq!(
        report.empty_chunk_bytes,
        report.column_bytes_allocated + report.entity_list_bytes_allocated
    );
}

#[test]
fn memory_report_of_an_empty_world_is_zero_rows() {
    let report = World::new().memory_report();
    assert_eq!(report.entities, 0);
    assert_eq!(report.archetypes, 0);
    assert_eq!(report.chunks, 0);
    assert_eq!(report.index_slots, 0);
    assert!(report.columns.is_empty());
    assert_eq!(report.total_bytes(), 0);
}

/// Bytes one full chunk of `Pos` rows and entity identifiers allocates.
fn one_chunk_bytes() -> usize {
    CHUNK_CAPACITY * (size_of::<Pos>() + size_of::<Entity>())
}

#[test]
fn chunks_emptied_by_moves_give_their_memory_back_except_the_open_one() {
    let mut world = World::new();
    let entities: Vec<Entity> = (0..3 * CHUNK_CAPACITY)
        .map(|i| world.spawn((Pos(i as f64, 0.0),)).unwrap())
        .collect();
    for &entity in &entities {
        assert!(world.insert(entity, Tag(1)));
    }
    let report = world.memory_report();
    assert_eq!(report.empty_chunks, 3, "all three source chunks are empty");
    assert!(
        report.empty_chunk_bytes <= 2 * one_chunk_bytes(),
        "empty chunks hold {} bytes, one open chunk may keep {}",
        report.empty_chunk_bytes,
        one_chunk_bytes()
    );
    for (i, &entity) in entities.iter().enumerate() {
        assert_eq!(world.get::<Pos>(entity), Some(&Pos(i as f64, 0.0)));
        assert_eq!(world.get::<Tag>(entity), Some(&Tag(1)));
    }
}

#[test]
fn a_despawned_world_keeps_at_most_one_open_chunk_allocated_and_can_be_refilled() {
    let mut world = World::new();
    let entities: Vec<Entity> = (0..3 * CHUNK_CAPACITY)
        .map(|i| world.spawn((Pos(i as f64, 1.0),)).unwrap())
        .collect();
    for &entity in &entities {
        assert!(world.despawn(entity));
    }
    assert!(world.memory_report().empty_chunk_bytes <= 2 * one_chunk_bytes());
    let again: Vec<Entity> = (0..CHUNK_CAPACITY + 5)
        .map(|i| world.spawn((Pos(i as f64, 2.0),)).unwrap())
        .collect();
    for (i, &entity) in again.iter().enumerate() {
        assert_eq!(world.get::<Pos>(entity), Some(&Pos(i as f64, 2.0)));
    }
    assert_eq!(world.len(), CHUNK_CAPACITY + 5);
}

#[test]
fn the_index_takes_seventeen_bytes_per_identifier() {
    let mut world = World::new();
    let bundles: Vec<(Tag,)> = (0..CHUNK_CAPACITY).map(|_| (Tag(0),)).collect();
    world.spawn_bulk(bundles).unwrap();
    // Generation 4, alive flag 1, place 12.
    assert_eq!(world.memory_report().index_bytes, 17 * CHUNK_CAPACITY);
}

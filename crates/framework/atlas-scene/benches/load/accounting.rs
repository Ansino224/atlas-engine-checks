//! Structural accounting of a loaded world, shared by `benches/memory.rs` and
//! `tests/memory_scene.rs`: the layers of the World, from `World::memory_report`, plus the label
//! strings read through the public API. Every layer is a sum of the allocated structure, so the
//! layers add up to the report (the test checks it).

use atlas_ecs::World;

use crate::scene::Label;

/// The bytes of a loaded world by layer. `total()` is the structure the report counts plus the
/// heap of the label strings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorldLayers {
    /// Component values in use (`size_of` of each stored value, one per row).
    pub components_in_use: usize,
    /// Heap bytes of the `Label` strings (their lengths).
    pub label_heap: usize,
    /// Entity identifiers in use, one per row of the chunks.
    pub entity_list_in_use: usize,
    /// Allocated but unused bytes: the free rows of the columns and lists, the chunks that hold
    /// no entity included.
    pub unused_capacity: usize,
    /// Change marks of the chunks.
    pub change_marks: usize,
    /// Chunk structs and boxed columns.
    pub chunk_structure: usize,
    /// Archetype structs, type lists and templates.
    pub archetype_structure: usize,
    /// Identifier index: generations, alive flags, free list and locations.
    pub index: usize,
    /// Archetype lookup table.
    pub archetype_index: usize,
    /// Allocated bytes of the chunks that hold no entity. Informational: this is already part of
    /// `unused_capacity` and of the allocated columns, so it is not added to `total()`.
    pub empty_chunk_capacity: usize,
}

impl WorldLayers {
    /// The sum of the layers (the empty chunks are not added again).
    #[must_use]
    pub fn total(&self) -> usize {
        self.components_in_use
            + self.label_heap
            + self.entity_list_in_use
            + self.unused_capacity
            + self.change_marks
            + self.chunk_structure
            + self.archetype_structure
            + self.index
            + self.archetype_index
    }
}

/// The layers of `world`.
#[must_use]
pub fn world_layers(world: &World) -> WorldLayers {
    let report = world.memory_report();
    let label_heap = world
        .iter_entities()
        .filter_map(|e| world.get::<Label>(e))
        .map(|label| label.id.len())
        .sum();
    WorldLayers {
        components_in_use: report.column_bytes_in_use,
        label_heap,
        entity_list_in_use: report.entity_list_bytes_in_use,
        unused_capacity: report.column_bytes_allocated - report.column_bytes_in_use
            + report.entity_list_bytes_allocated
            - report.entity_list_bytes_in_use,
        change_marks: report.change_mark_bytes,
        chunk_structure: report.chunk_structure_bytes,
        archetype_structure: report.archetype_structure_bytes,
        index: report.index_bytes,
        archetype_index: report.archetype_index_bytes,
        empty_chunk_capacity: report.empty_chunk_bytes,
    }
}

//! Structural memory report of a world: what its storage holds, read from the storage itself.
//!
//! Bytes are `size_of` of the stored types times the elements allocated (capacity, not length),
//! plus the bookkeeping structs of the storage sized by `size_of`. Allocator headers, heap
//! fragmentation and code are not counted: the report is a structural accounting, not an
//! operating-system measurement.

use std::any::TypeId;
use std::collections::BTreeMap;
use std::mem::size_of;

use crate::archetype::{Archetype, Chunk};
use crate::component::Column;
use crate::entity::Entity;
use crate::world::{PackedLocation, World, CHUNK_CAPACITY};

/// The storage of one component type, summed over all chunks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColumnReport {
    /// Name of the component type.
    pub type_name: &'static str,
    /// Size of one element, in bytes.
    pub element_size: usize,
    /// Elements in use (entities that have the component).
    pub rows: usize,
    /// Elements allocated, rows in use included.
    pub capacity: usize,
}

/// The structural memory of a world (see the module documentation for what is counted).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemoryReport {
    /// Live entities (rows in use).
    pub entities: usize,
    /// Archetypes, including those that hold no entity now.
    pub archetypes: usize,
    /// Chunks, including the empty ones that moved entities leave behind.
    pub chunks: usize,
    /// Chunks that hold no entity.
    pub empty_chunks: usize,
    /// Rows the chunks can hold: `chunks * CHUNK_CAPACITY` (rows in use plus unused rows).
    pub row_slots: usize,
    /// One entry per component type, in type-name order.
    pub columns: Vec<ColumnReport>,
    /// Bytes of the component values in use.
    pub column_bytes_in_use: usize,
    /// Bytes of the component columns allocated (capacity times element size).
    pub column_bytes_allocated: usize,
    /// Bytes of the entity identifiers of the chunks in use (one per row).
    pub entity_list_bytes_in_use: usize,
    /// Bytes of the entity identifier lists allocated.
    pub entity_list_bytes_allocated: usize,
    /// Bytes of the change marks (one per column of each chunk).
    pub change_mark_bytes: usize,
    /// Bytes of the chunk structs and of the boxed columns of each chunk.
    pub chunk_structure_bytes: usize,
    /// Bytes of the archetype structs, their type lists and their templates (estimate by size).
    pub archetype_structure_bytes: usize,
    /// Slots of the identifier index, live and free.
    pub index_slots: usize,
    /// Bytes allocated by the identifier index: generations, alive flags, free list, locations.
    pub index_bytes: usize,
    /// Bytes of the archetype lookup table (capacity times entry size; control bytes not counted).
    pub archetype_index_bytes: usize,
    /// Allocated column and entity-list bytes of the chunks that hold no entity. This is a
    /// part of the allocated bytes above, not an addition to them.
    pub empty_chunk_bytes: usize,
}

impl MemoryReport {
    /// Total of the allocated structure: the sum of the allocated columns, identifier lists,
    /// change marks, chunk and archetype structures, and the two lookup tables.
    #[must_use]
    pub fn total_bytes(&self) -> usize {
        self.column_bytes_allocated
            + self.entity_list_bytes_allocated
            + self.change_mark_bytes
            + self.chunk_structure_bytes
            + self.archetype_structure_bytes
            + self.index_bytes
            + self.archetype_index_bytes
    }
}

impl World {
    /// The structural memory of the world, from its storage (no operating-system figures).
    #[must_use]
    pub fn memory_report(&self) -> MemoryReport {
        let mut report = MemoryReport {
            archetypes: self.archetypes.len(),
            index_slots: self.entities.slot_count(),
            index_bytes: self.entities.allocated_bytes()
                + self.locations.capacity() * size_of::<Option<PackedLocation>>(),
            archetype_index_bytes: self.index.capacity()
                * (size_of::<Vec<TypeId>>() + size_of::<usize>()),
            ..MemoryReport::default()
        };
        let mut columns: BTreeMap<&'static str, ColumnReport> = BTreeMap::new();
        for arch in &self.archetypes {
            add_archetype(&mut report, arch);
            for chunk in &arch.chunks {
                add_chunk(&mut report, &mut columns, chunk);
            }
        }
        report.row_slots = report.chunks * CHUNK_CAPACITY;
        report.columns = columns.into_values().collect();
        report
    }
}

/// Adds the structs and the templates of one archetype.
fn add_archetype(report: &mut MemoryReport, arch: &Archetype) {
    let templates = arch.types.len() * size_of::<Box<dyn Column>>();
    report.archetype_structure_bytes +=
        size_of::<Archetype>() + arch.types.len() * size_of::<TypeId>() + templates;
    report.archetype_index_bytes += arch.types.len() * size_of::<TypeId>();
}

/// Adds one chunk: its rows, its allocated columns and lists, and its bookkeeping.
fn add_chunk(
    report: &mut MemoryReport,
    columns: &mut BTreeMap<&'static str, ColumnReport>,
    chunk: &Chunk,
) {
    report.chunks += 1;
    let rows = chunk.entities.len();
    report.entities += rows;
    let entity_list = chunk.entities.capacity() * size_of::<Entity>();
    report.entity_list_bytes_in_use += rows * size_of::<Entity>();
    report.entity_list_bytes_allocated += entity_list;
    report.change_mark_bytes += chunk.changed.capacity() * size_of::<u64>();
    // Each boxed column is a `Box<dyn Column>` plus the `Vec` it points to.
    report.chunk_structure_bytes += size_of::<Chunk>()
        + chunk.columns.len() * (size_of::<Box<dyn Column>>() + size_of::<Vec<u8>>());
    let mut chunk_allocated = entity_list;
    for column in &chunk.columns {
        let element = column.element_size();
        report.column_bytes_in_use += column.rows() * element;
        report.column_bytes_allocated += column.capacity() * element;
        chunk_allocated += column.capacity() * element;
        let entry = columns
            .entry(column.type_name())
            .or_insert_with(|| ColumnReport {
                type_name: column.type_name(),
                element_size: element,
                rows: 0,
                capacity: 0,
            });
        entry.rows += column.rows();
        entry.capacity += column.capacity();
    }
    if rows == 0 {
        report.empty_chunks += 1;
        report.empty_chunk_bytes += chunk_allocated;
    }
}

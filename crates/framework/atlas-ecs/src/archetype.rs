//! Archetypes and fixed-capacity chunks.

use std::any::TypeId;

use crate::component::Column;
use crate::entity::Entity;
use crate::lod::SimLod;
use crate::world::CHUNK_CAPACITY;

/// Chunk: up to `CHUNK_CAPACITY` entities with one column per component.
pub(crate) struct Chunk {
    pub entities: Vec<Entity>,
    pub columns: Vec<Box<dyn Column>>,
    /// Last tick at which each column was modified.
    pub changed: Vec<u64>,
    pub lod: SimLod,
    /// Offset that spreads the chunks of a single level across ticks.
    pub phase: u64,
}

impl Chunk {
    pub fn touch_all(&mut self, tick: u64) {
        self.changed.fill(tick);
    }
}

/// Set of entities with exactly the same component types.
pub(crate) struct Archetype {
    id: u64,
    /// Component types, sorted; column `i` of each chunk stores `types[i]`.
    pub types: Vec<TypeId>,
    templates: Vec<Box<dyn Column>>,
    pub chunks: Vec<Chunk>,
    /// Last open chunk of each level of detail.
    open: [Option<usize>; SimLod::COUNT],
    /// Released chunks of each level, to be filled before a new one is made.
    free: [Vec<usize>; SimLod::COUNT],
}

impl Archetype {
    pub fn new(id: usize, mut parts: Vec<(TypeId, Box<dyn Column>)>) -> Self {
        parts.sort_unstable_by_key(|(id, _)| *id);
        let (types, templates) = parts.into_iter().unzip();
        Self {
            id: id as u64,
            types,
            templates,
            chunks: Vec::new(),
            open: [None; SimLod::COUNT],
            free: [const { Vec::new() }; SimLod::COUNT],
        }
    }

    pub fn column_index(&self, id: TypeId) -> Option<usize> {
        self.types.binary_search(&id).ok()
    }

    pub fn template(&self, index: usize) -> Box<dyn Column> {
        self.templates[index].new_empty()
    }

    /// Gives back the memory of a chunk that has no entity left, unless it is the open chunk of
    /// its level (the next spawn or move fills it). A released chunk keeps its place, so the
    /// locations of other entities stay valid, and waits there to be filled again. An emptied
    /// chunk loses no more entities, so it waits only once.
    pub fn release_if_empty(&mut self, chunk: usize) {
        let lod = self.chunks[chunk].lod;
        if self.chunks[chunk].entities.is_empty() && self.open[lod.index()] != Some(chunk) {
            self.free[lod.index()].push(chunk);
            let chunk = &mut self.chunks[chunk];
            chunk.entities.shrink_to_fit();
            for column in &mut chunk.columns {
                column.release();
            }
        }
    }

    /// Index of a chunk of that level with a free slot: the open one, a released one, or a
    /// new one; `None` when the
    /// chunks no longer fit in the 32 bits an entity's location has for them.
    pub fn chunk_with_space(&mut self, lod: SimLod) -> Option<usize> {
        if let Some(index) = self.open[lod.index()] {
            if self.chunks[index].entities.len() < CHUNK_CAPACITY {
                return Some(index);
            }
        }
        if let Some(index) = self.free[lod.index()].pop() {
            self.open[lod.index()] = Some(index);
            return Some(index);
        }
        let index = self.chunks.len();
        u32::try_from(index).ok()?;
        self.chunks.push(Chunk {
            entities: Vec::new(),
            columns: self.templates.iter().map(|t| t.new_empty()).collect(),
            changed: vec![0; self.templates.len()],
            lod,
            phase: self.id + index as u64,
        });
        self.open[lod.index()] = Some(index);
        Some(index)
    }
}

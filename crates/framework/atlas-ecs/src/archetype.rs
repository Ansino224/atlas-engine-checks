//! Archetypes and fixed-capacity chunks.

use std::any::TypeId;
use std::collections::BTreeMap;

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
    /// The turn its entities share: they are due in a step when `step + phase` is a multiple of
    /// the period of the level (`World::phase_of`).
    pub phase: u64,
}

impl Chunk {
    pub fn touch_all(&mut self, tick: u64) {
        self.changed.fill(tick);
    }
}

/// The chunks of one level and one turn that take more entities.
#[derive(Default)]
struct Room {
    /// The chunk being filled.
    open: Option<usize>,
    /// Released chunks, to be filled before a new one is made.
    free: Vec<usize>,
}

/// Set of entities with exactly the same component types.
pub(crate) struct Archetype {
    /// Component types, sorted; column `i` of each chunk stores `types[i]`.
    pub types: Vec<TypeId>,
    templates: Vec<Box<dyn Column>>,
    pub chunks: Vec<Chunk>,
    /// By level of detail and turn: a chunk holds entities of one of each.
    room: BTreeMap<(usize, u64), Room>,
}

impl Archetype {
    pub fn new(mut parts: Vec<(TypeId, Box<dyn Column>)>) -> Self {
        parts.sort_unstable_by_key(|(id, _)| *id);
        let (types, templates) = parts.into_iter().unzip();
        Self {
            types,
            templates,
            chunks: Vec::new(),
            room: BTreeMap::new(),
        }
    }

    pub fn column_index(&self, id: TypeId) -> Option<usize> {
        self.types.binary_search(&id).ok()
    }

    pub fn template(&self, index: usize) -> Box<dyn Column> {
        self.templates[index].new_empty()
    }

    /// Gives back the memory of a chunk that has no entity left, unless it is the open chunk of
    /// its level and turn (the next spawn or move fills it). A released chunk keeps its place, so the
    /// locations of other entities stay valid, and waits there to be filled again. An emptied
    /// chunk loses no more entities, so it waits only once.
    pub fn release_if_empty(&mut self, chunk: usize) {
        let Chunk {
            entities,
            lod,
            phase,
            ..
        } = &self.chunks[chunk];
        let room = self.room.entry((lod.index(), *phase)).or_default();
        if entities.is_empty() && room.open != Some(chunk) {
            room.free.push(chunk);
            let chunk = &mut self.chunks[chunk];
            chunk.entities.shrink_to_fit();
            for column in &mut chunk.columns {
                column.release();
            }
        }
    }

    /// Index of a chunk of that level and turn with a free slot: the open one, a released one, or
    /// a new one; `None` when the chunks no longer fit in the 32 bits an entity's location has
    /// for them.
    pub fn chunk_with_space(&mut self, lod: SimLod, phase: u64) -> Option<usize> {
        let room = self.room.entry((lod.index(), phase)).or_default();
        if let Some(index) = room.open {
            if self.chunks[index].entities.len() < CHUNK_CAPACITY {
                return Some(index);
            }
        }
        if let Some(index) = room.free.pop() {
            room.open = Some(index);
            return Some(index);
        }
        let index = self.chunks.len();
        u32::try_from(index).ok()?;
        self.chunks.push(Chunk {
            entities: Vec::new(),
            columns: self.templates.iter().map(|t| t.new_empty()).collect(),
            changed: vec![0; self.templates.len()],
            lod,
            phase,
        });
        room.open = Some(index);
        Some(index)
    }
}

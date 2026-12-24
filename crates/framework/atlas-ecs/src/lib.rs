//! Chunked archetype ECS for Atlas.

mod archetype;
mod bundle;
mod commands;
mod component;
mod enable;
mod entity;
pub mod errors;
#[cfg(test)]
mod leak_tests;
mod lod;
mod memory;
#[cfg(test)]
mod memory_tests;
mod observer;
mod part;
#[cfg(test)]
mod part_tests;
mod query;
#[cfg(test)]
mod spawn_bulk_tests;
mod update;
mod view;
mod world;

/// The worker threads [`WorldPart::map_chunks`] and the parallel queries take.
pub use atlas_jobs::JobSystem;
pub use bundle::Bundle;
pub use commands::Commands;
pub use component::Component;
pub use entity::{AllocatorState, Entity, EntityAllocator};
pub use lod::{LevelWriter, SimLod};
pub use memory::{ColumnReport, MemoryReport};
pub use observer::ObserverContext;
pub use part::{Access, ChangeMark, PartChunk, PartColumn, WorldPart};
pub use query::{Query, QueryItem};
pub use view::{ChunkKey, ChunkView};
pub use world::{Timeline, World, CHUNK_CAPACITY};

/// Counts what is alive for the leak checks.
#[cfg(test)]
#[global_allocator]
static COUNTING: atlas_memtrack_alloc::Counting = atlas_memtrack_alloc::Counting;

//! Atlas save games ([design](../../../docs/design/simulation-data/save-games.md), slices 2 to
//! 4): the save container with its header, hashed sections and migration chain
//! ([`SaveFile`]), the slots of a game with three generations and a size ceiling
//! ([`SaveSlots`]), the world section ([`capture_world`], [`restore_world`]), and the section
//! of a save that holds only what the game lists ([`Chosen`]).
//!
//! Every write goes through the engine's one atomic write (`atlas_core::fs`) with a read-back
//! check. A save is untrusted input: the reader checks the ceiling, the lengths and the hashes,
//! decodes with limits, and never builds anything by name.

mod chosen;
#[cfg(test)]
mod chosen_tests;
mod container;
#[cfg(test)]
mod container_tests;
pub mod errors;
mod slots;
#[cfg(test)]
mod slots_tests;
mod world;
#[cfg(test)]
mod world_tests;

pub use chosen::{Chosen, ChosenEntity, CHOSEN_SECTION, CHOSEN_STATE_VERSION};
pub use container::{
    decode_with, SaveFile, SaveHeader, SaveMigrations, SectionEntry, Upgrade, ENGINE_VERSION,
    MAGIC, OLDEST_VERSION, SAVE_VERSION,
};
pub use slots::{
    check_slot_name, Loaded, SaveSlots, SlotInfo, DEFAULT_MAX_SIZE, GENERATIONS, SAVE_EXTENSION,
};
pub use world::{capture_world, restore_world, EntityRef, Restored};

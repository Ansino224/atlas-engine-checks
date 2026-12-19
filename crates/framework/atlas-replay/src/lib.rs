//! Recording, replay and deterministic verification of Atlas simulations.

pub mod errors;
mod hash;
mod recording;
mod replayer;
mod tick_input;
mod world_hash;

pub use hash::{hash_value, hash_world_v4, StateHasher};
pub use recording::{Checkpoint, InputEvent, Recorder, Recording};
pub use replayer::{Divergence, Replayer, Verification};
pub use tick_input::{tick_input_from_value, tick_input_value};
pub use world_hash::{
    check_distinct_type_ids, check_hash_registry, hash_coverage, hash_world, hash_world_on,
    hash_world_versioned, CoveredColumn, HashCache, HashCacheStats, HashCoverage,
    UnregisteredColumn, HASH_VERSION,
};

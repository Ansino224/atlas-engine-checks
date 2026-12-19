//! Error registry for the `REPLAY` domain.

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    DIVERGED = "REPLAY", 1, Usage, Error, "The replay diverged at tick {tick} (the last matching checkpoint was at tick {since}): expected hash {expected}, got {actual}", "A system is not deterministic, or the code or data changed since the recording; the cause lies between the two ticks.";
    INPUT_OUT_OF_ORDER = "REPLAY", 2, Usage, Error, "Input at tick {tick} is older than the last recorded tick {last}", "Record inputs in non-decreasing tick order.";
    CHECKPOINT_OUT_OF_ORDER = "REPLAY", 3, Usage, Error, "Checkpoint at tick {tick} is not after the last checkpoint at tick {last}", "Record checkpoints in strictly increasing tick order.";
    CONFIG_MISMATCH = "REPLAY", 5, Usage, Error, "The replay was recorded with a different simulation configuration (recorded {recorded}, current {actual})", "Use the same simulation parameters as the recording, or record again.";
    SCHEDULE_MISMATCH = "REPLAY", 6, Usage, Error, "The replay was recorded with a different system schedule (recorded {recorded}, current {actual})", "A system was added, removed or reordered since the recording; record again, or restore the schedule.";
    INITIAL_STATE_MISMATCH = "REPLAY", 7, Usage, Error, "The initial world differs from the recorded one (recorded {recorded}, current {actual})", "The scene, the seed handling or the setup code changed since the recording.";
    HASH_VERSION_MISMATCH = "REPLAY", 8, Usage, Error, "The world hash version differs (the recording uses {recorded}, this run computes {actual})", "Compute the state hashes with the version the recording declares (`hash_world_versioned`), or record again with the current version.";
    HASH_TYPE_ID_COLLISION = "REPLAY", 9, Content, Error, "Components `{first}` and `{second}` have the same hash type id {id}", "Rename one of the two components: the world hash tells columns apart by a 64-bit id derived from the registered name.";
    INVALID_RECORDING = "REPLAY", 4, Content, Error, "Invalid recording: {reason}", "The file may be damaged or from a newer version of Atlas.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}

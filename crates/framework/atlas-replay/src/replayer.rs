//! Replay of a recording and detection of the first divergence.

use atlas_core::{err, Result};

use crate::errors::{
    CONFIG_MISMATCH, DIVERGED, HASH_VERSION_MISMATCH, INITIAL_STATE_MISMATCH, SCHEDULE_MISMATCH,
};
use crate::{InputEvent, Recording};

/// Result of comparing the state against a checkpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verification {
    /// The hash matches the recorded one.
    Matched,
    /// There is no checkpoint at that tick.
    NoCheckpoint,
}

/// First point where the replay stopped matching the recording.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Divergence {
    /// Tick of the divergence (the first checkpoint that did not match).
    pub tick: u64,
    /// Tick of the last checkpoint that did match before it (0 if none did): the cause lies
    /// between `since` and `tick`.
    pub since: u64,
    /// Recorded hash.
    pub expected: u64,
    /// Obtained hash.
    pub actual: u64,
}

/// Serves the recorded inputs tick by tick and verifies the state against the checkpoints.
#[derive(Debug)]
pub struct Replayer {
    recording: Recording,
}

impl Replayer {
    /// Prepares the replay of a recording.
    #[must_use]
    pub fn new(recording: Recording) -> Self {
        Self { recording }
    }

    /// Returns the seed the simulation must be created with.
    #[must_use]
    pub fn seed(&self) -> u64 {
        self.recording.seed
    }

    /// Returns the rate the simulation must be created with.
    #[must_use]
    pub fn rate_hz(&self) -> u32 {
        self.recording.rate_hz
    }

    /// Returns the world hash version the recording was made with; compute the hashes of the
    /// replay with [`crate::hash_world_versioned`] and this version.
    #[must_use]
    pub fn hash_version(&self) -> u32 {
        self.recording.hash_version
    }

    /// Checks that the replay computes the world hash version the recording declares.
    ///
    /// # Errors
    /// `ATL-REPLAY-0008` if they differ.
    pub fn check_hash_version(&self, actual: u32) -> Result<()> {
        let recorded = self.recording.hash_version;
        if recorded == actual {
            Ok(())
        } else {
            Err(err!(
                HASH_VERSION_MISMATCH,
                recorded = recorded,
                actual = actual
            ))
        }
    }

    /// Checks that the current simulation configuration matches the recorded one. Succeeds when
    /// the recording has no configuration hash.
    ///
    /// # Errors
    /// `ATL-REPLAY-0005` if both hashes exist and differ.
    pub fn check_config(&self, actual: u64) -> Result<()> {
        let recorded = self.recording.config_hash;
        if recorded != 0 && recorded != actual {
            return Err(err!(
                CONFIG_MISMATCH,
                recorded = format!("{recorded:016x}"),
                actual = format!("{actual:016x}")
            ));
        }
        Ok(())
    }

    /// Returns the last tick with an input or a checkpoint.
    #[must_use]
    pub fn last_tick(&self) -> u64 {
        let input = self.recording.inputs.last().map_or(0, |e| e.tick);
        let checkpoint = self.recording.checkpoints.last().map_or(0, |c| c.tick);
        input.max(checkpoint)
    }

    /// Returns the inputs recorded at that tick, in the order they were recorded.
    #[must_use]
    pub fn inputs_at(&self, tick: u64) -> &[InputEvent] {
        let inputs = &self.recording.inputs;
        let start = inputs.partition_point(|e| e.tick < tick);
        let end = inputs.partition_point(|e| e.tick <= tick);
        &inputs[start..end]
    }

    /// Tick of the recorded checkpoint before `tick` (0 if there is none).
    fn checkpoint_before(&self, tick: u64) -> u64 {
        let checkpoints = &self.recording.checkpoints;
        let index = checkpoints.partition_point(|c| c.tick < tick);
        index.checked_sub(1).map_or(0, |i| checkpoints[i].tick)
    }

    /// Checks the header hashes of the recording against the simulation that is about to
    /// replay it: the schedule (the order of the systems) first, then the world before the
    /// first tick. A part the recording did not record (0) is not checked.
    ///
    /// # Errors
    /// `ATL-REPLAY-0006` if the schedules differ, `ATL-REPLAY-0007` if the initial worlds
    /// differ.
    pub fn check_header(&self, world_hash0: u64, schedule_hash: u64) -> Result<()> {
        let recorded = self.recording.schedule_hash;
        if recorded != 0 && recorded != schedule_hash {
            return Err(err!(
                SCHEDULE_MISMATCH,
                recorded = format!("{recorded:#018x}"),
                actual = format!("{schedule_hash:#018x}")
            ));
        }
        let recorded = self.recording.world_hash0;
        if recorded != 0 && recorded != world_hash0 {
            return Err(err!(
                INITIAL_STATE_MISMATCH,
                recorded = format!("{recorded:#018x}"),
                actual = format!("{world_hash0:#018x}")
            ));
        }
        Ok(())
    }

    fn expected_at(&self, tick: u64) -> Option<u64> {
        let checkpoints = &self.recording.checkpoints;
        checkpoints
            .binary_search_by_key(&tick, |c| c.tick)
            .ok()
            .map(|i| checkpoints[i].hash)
    }

    /// Compares the state hash at `tick` with the recorded one.
    ///
    /// # Errors
    /// `ATL-REPLAY-0001` if there is a checkpoint at that tick and it does not match.
    pub fn verify(&self, tick: u64, actual: u64) -> Result<Verification> {
        match self.expected_at(tick) {
            None => Ok(Verification::NoCheckpoint),
            Some(expected) if expected == actual => Ok(Verification::Matched),
            Some(expected) => Err(err!(
                DIVERGED,
                tick = tick,
                since = self.checkpoint_before(tick),
                expected = format!("{expected:#018x}"),
                actual = format!("{actual:#018x}")
            )),
        }
    }

    /// Returns the first divergence in a list of `(tick, hash)` obtained while replaying; ticks
    /// without a checkpoint are ignored.
    #[must_use]
    pub fn first_divergence(&self, actual: &[(u64, u64)]) -> Option<Divergence> {
        let mut since = 0;
        for &(tick, actual) in actual {
            match self.expected_at(tick) {
                Some(expected) if expected != actual => {
                    return Some(Divergence {
                        tick,
                        since,
                        expected,
                        actual,
                    });
                }
                Some(_) => since = tick,
                None => {}
            }
        }
        None
    }
}

#[cfg(test)]
#[path = "replayer_tests.rs"]
mod tests;

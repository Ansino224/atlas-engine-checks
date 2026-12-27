// fixed-constants: version of the recording format
//! Recording of a session: seed, inputs per tick and checkpoints.

use atlas_core::{err, Result};
use atlas_format::Document;
use atlas_reflect::Value;

use crate::errors::{
    CHECKPOINT_OUT_OF_ORDER, HASH_VERSION_MISMATCH, INPUT_OUT_OF_ORDER, INVALID_RECORDING,
};
use crate::{own_text, read_own_text, HASH_VERSION};

/// The most bytes of text a recording may have: about 8 hours at 60 ticks a second with three
/// actions held. A longer one is refused when it is written, and a longer file before it is read.
pub const MAX_RECORDING_BYTES: u64 = 1 << 30;

/// An external input (from a person, a device, a network or a script) at a tick.
#[derive(Clone, Debug, PartialEq)]
pub struct InputEvent {
    /// Tick at which it was applied.
    pub tick: u64,
    /// Content of the input, as a dynamic value.
    pub value: Value,
}

/// Hash of the world state at a tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Checkpoint {
    /// Tick at which it was computed.
    pub tick: u64,
    /// State hash (see [`crate::hash_world`]).
    pub hash: u64,
}

/// Everything needed to replay a simulation: the same seed and rate, the same inputs at the
/// same ticks and, for verification, state checkpoints.
#[derive(Clone, Debug, PartialEq)]
pub struct Recording {
    /// Format version.
    pub version: u32,
    /// Version of the world hash the checkpoints and `world_hash0` were computed with (see
    /// [`crate::hash_world_versioned`]). Format version 4 files have no such field and mean 4.
    pub hash_version: u32,
    /// Simulation seed.
    pub seed: u64,
    /// Ticks per second.
    pub rate_hz: u32,
    /// Hash of the simulation-scope parameters (`atlas_config::Config::config_hash`); 0 means it
    /// was not recorded.
    pub config_hash: u64,
    /// Hash of the world before the first tick ([`crate::hash_world`]); 0 means it was not
    /// recorded. A replay whose setup produces another world cannot match, and says so at once.
    pub world_hash0: u64,
    /// Hash of the order of the systems (`Schedule::hash` of `atlas-sim`); 0 means it was not
    /// recorded. A replay with another schedule cannot match.
    pub schedule_hash: u64,
    /// Inputs, in tick order.
    pub inputs: Vec<InputEvent>,
    /// Checkpoints, with strictly increasing ticks.
    pub checkpoints: Vec<Checkpoint>,
}

fn invalid(reason: &str) -> atlas_core::AtlasError {
    err!(INVALID_RECORDING, reason = reason)
}

fn as_u64(value: Option<&Value>, what: &str) -> Result<u64> {
    match value {
        Some(Value::UInt(u)) => Ok(*u),
        Some(Value::Int(i)) if *i >= 0 => Ok(i.unsigned_abs()),
        _ => Err(invalid(&format!("`{what}` must be a non-negative integer"))),
    }
}

fn list<'a>(value: Option<&'a Value>, what: &str) -> Result<&'a [Value]> {
    match value {
        Some(Value::List(items)) => Ok(items),
        _ => Err(invalid(&format!("`{what}` must be a list"))),
    }
}

impl Recording {
    /// Current format version. Version 5 adds the `hash_version` header field (the world hash
    /// became the typed-column format); version 4 files are still read and mean hash version 4. A
    /// file that declares hash version 5, which left out the simulation levels, is refused by that
    /// number. Version 3 adds the header hashes (initial world and schedule); version 2 stored state hashes made with [`atlas_math::StateHasher`] and no header;
    /// version 1 used byte-wise FNV-1a. Older versions are not read.
    pub const VERSION: u32 = 5;

    /// Oldest format version that is still read.
    pub const OLDEST_READABLE: u32 = 4;

    /// Returns the equivalent dynamic value (the basis of the RON text).
    #[must_use]
    pub fn to_value(&self) -> Value {
        let inputs = self
            .inputs
            .iter()
            .map(|e| {
                Value::Struct(vec![
                    ("tick".into(), Value::UInt(e.tick)),
                    ("value".into(), e.value.clone()),
                ])
            })
            .collect();
        let checkpoints = self
            .checkpoints
            .iter()
            .map(|c| {
                Value::Struct(vec![
                    ("tick".into(), Value::UInt(c.tick)),
                    ("hash".into(), Value::UInt(c.hash)),
                ])
            })
            .collect();
        let mut header = vec![("version".into(), Value::UInt(u64::from(self.version)))];
        if self.version >= 5 {
            header.push((
                "hash_version".into(),
                Value::UInt(u64::from(self.hash_version)),
            ));
        }
        header.extend([
            ("seed".into(), Value::UInt(self.seed)),
            ("rate_hz".into(), Value::UInt(u64::from(self.rate_hz))),
            ("config_hash".into(), Value::UInt(self.config_hash)),
            ("world_hash0".into(), Value::UInt(self.world_hash0)),
            ("schedule_hash".into(), Value::UInt(self.schedule_hash)),
            ("inputs".into(), Value::List(inputs)),
            ("checkpoints".into(), Value::List(checkpoints)),
        ]);
        Value::Struct(header)
    }

    /// Rebuilds a recording, validating it.
    ///
    /// # Errors
    /// `ATL-REPLAY-0004` if a field is missing, a type does not match, the version is not
    /// supported, or the inputs and checkpoints are not ordered.
    pub fn from_value(value: &Value) -> Result<Self> {
        let version = as_u64(value.field("version"), "version")?;
        if version < u64::from(Self::OLDEST_READABLE) || version > u64::from(Self::VERSION) {
            return Err(invalid(&format!(
                "unsupported version {version} (this build reads {} to {})",
                Self::OLDEST_READABLE,
                Self::VERSION
            )));
        }
        let version = u32::try_from(version).map_err(|_| invalid("`version` is too large"))?;
        let hash_version = if version >= 5 {
            let declared = as_u64(value.field("hash_version"), "hash_version")?;
            match u32::try_from(declared) {
                Ok(v) if v == HASH_VERSION => v,
                _ => {
                    return Err(err!(
                        HASH_VERSION_MISMATCH,
                        recorded = declared,
                        actual = HASH_VERSION
                    ))
                }
            }
        } else {
            4
        };
        let seed = as_u64(value.field("seed"), "seed")?;
        let rate_hz = u32::try_from(as_u64(value.field("rate_hz"), "rate_hz")?)
            .map_err(|_| invalid("`rate_hz` is too large"))?;
        let config_hash = as_u64(value.field("config_hash"), "config_hash")?;
        let world_hash0 = as_u64(value.field("world_hash0"), "world_hash0")?;
        let schedule_hash = as_u64(value.field("schedule_hash"), "schedule_hash")?;
        let mut inputs = Vec::new();
        for item in list(value.field("inputs"), "inputs")? {
            let tick = as_u64(item.field("tick"), "inputs[].tick")?;
            let value = item
                .field("value")
                .cloned()
                .ok_or_else(|| invalid("an input has no `value`"))?;
            if inputs
                .last()
                .is_some_and(|last: &InputEvent| tick < last.tick)
            {
                return Err(invalid("inputs are not in tick order"));
            }
            inputs.push(InputEvent { tick, value });
        }
        let mut checkpoints: Vec<Checkpoint> = Vec::new();
        for item in list(value.field("checkpoints"), "checkpoints")? {
            let tick = as_u64(item.field("tick"), "checkpoints[].tick")?;
            let hash = as_u64(item.field("hash"), "checkpoints[].hash")?;
            if checkpoints.last().is_some_and(|last| tick <= last.tick) {
                return Err(invalid(
                    "checkpoints are not in strictly increasing tick order",
                ));
            }
            checkpoints.push(Checkpoint { tick, hash });
        }
        Ok(Self {
            version,
            hash_version,
            seed,
            rate_hz,
            config_hash,
            world_hash0,
            schedule_hash,
            inputs,
            checkpoints,
        })
    }

    /// Returns the `.atl` text of the recording (document type `recording`), which
    /// [`Recording::from_atl`] reads back.
    ///
    /// # Errors
    /// `ATL-FORMAT-0008` if the content cannot be written (for example, a field name that is not
    /// an identifier, or values nested too deep to be read); `ATL-REPLAY-0004` above
    /// [`MAX_RECORDING_BYTES`].
    pub fn to_atl(&self) -> Result<String> {
        let text = own_text(&Document::new("recording", 1, self.to_value()))?;
        Self::check_size(text.len() as u64)?;
        Ok(text)
    }

    /// Checks the bytes of a recording as text, before a file is read or written.
    ///
    /// # Errors
    /// `ATL-REPLAY-0004` above [`MAX_RECORDING_BYTES`].
    pub fn check_size(bytes: u64) -> Result<()> {
        if bytes > MAX_RECORDING_BYTES {
            return Err(invalid(&format!(
                "it has {bytes} bytes, and a recording holds at most {MAX_RECORDING_BYTES}"
            )));
        }
        Ok(())
    }

    /// Reads a recording from `.atl` text.
    ///
    /// # Errors
    /// `ATL-FORMAT-000x` if the text is not a valid document (with the span of the problem);
    /// `ATL-REPLAY-0004` if it is a document of another type or not a valid recording, or has more
    /// than [`MAX_RECORDING_BYTES`].
    pub fn from_atl(text: &str) -> Result<Self> {
        Self::check_size(text.len() as u64)?;
        let document = read_own_text("recording", text)?;
        if document.header.doc_type != "recording" {
            return Err(invalid(&format!(
                "the document is a `{}`, not a recording",
                document.header.doc_type
            )));
        }
        Self::from_value(&document.value)
    }
}

/// Builds a recording while the simulation runs.
#[derive(Debug)]
pub struct Recorder {
    recording: Recording,
}

impl Recorder {
    /// Starts a recording of a simulation with that seed and rate.
    #[must_use]
    pub fn new(seed: u64, rate_hz: u32) -> Self {
        Self {
            recording: Recording {
                version: Recording::VERSION,
                hash_version: HASH_VERSION,
                seed,
                rate_hz,
                config_hash: 0,
                world_hash0: 0,
                schedule_hash: 0,
                inputs: Vec::new(),
                checkpoints: Vec::new(),
            },
        }
    }

    /// Stores the simulation configuration hash in the recording.
    #[must_use]
    pub fn with_config_hash(mut self, hash: u64) -> Self {
        self.recording.config_hash = hash;
        self
    }

    /// Stores the header hashes: the world before the first tick and the schedule of the
    /// systems. A replay compares both before running a single tick.
    #[must_use]
    pub fn with_header(mut self, world_hash0: u64, schedule_hash: u64) -> Self {
        self.recording.world_hash0 = world_hash0;
        self.recording.schedule_hash = schedule_hash;
        self
    }

    /// Records an input at the given tick (several per tick, in order).
    ///
    /// # Errors
    /// `ATL-REPLAY-0002` if the tick is earlier than that of the last input.
    pub fn input(&mut self, tick: u64, value: Value) -> Result<()> {
        if let Some(last) = self.recording.inputs.last() {
            if tick < last.tick {
                return Err(err!(INPUT_OUT_OF_ORDER, tick = tick, last = last.tick));
            }
        }
        self.recording.inputs.push(InputEvent { tick, value });
        Ok(())
    }

    /// Records the state hash at a tick.
    ///
    /// # Errors
    /// `ATL-REPLAY-0003` if the tick is not after that of the last checkpoint.
    pub fn checkpoint(&mut self, tick: u64, hash: u64) -> Result<()> {
        if let Some(last) = self.recording.checkpoints.last() {
            if tick <= last.tick {
                return Err(err!(CHECKPOINT_OUT_OF_ORDER, tick = tick, last = last.tick));
            }
        }
        self.recording.checkpoints.push(Checkpoint { tick, hash });
        Ok(())
    }

    /// Finishes and returns the recording.
    #[must_use]
    pub fn finish(self) -> Recording {
        self.recording
    }
}

#[cfg(test)]
#[path = "recording_tests.rs"]
mod tests;

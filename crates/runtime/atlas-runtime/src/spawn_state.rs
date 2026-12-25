//! The section `spawns` of a save (SPN-3, scene-prefabs-and-overrides 11.4): the counter of the
//! spawns of the run, from which the scene ids of the next spawns are derived. It is written
//! only above zero, so a run that never spawns saves and hashes as before; a save without it
//! is a counter at zero, which is how every run starts, so nothing starts afresh.
//!
//! ```text
//! //! atlas spawn_state 1
//! { counter: 15000 }
//! ```

use atlas_core::{err, Result};
use atlas_format::{Document, Header};
use atlas_reflect::Value;
use atlas_replay::{own_text, read_own_text};
use atlas_save::errors::BAD_WORLD;

use crate::run_state::{Read, StateSection};
use crate::spawns::Spawns;

/// The document type in the header.
const SPAWN_STATE_TYPE: &str = "spawn_state"; // fixed: the format name of formats.toml
/// The version this build writes and reads.
pub(crate) const SPAWN_STATE_VERSION: u32 = 1; // fixed: the schema version of the section

/// The counter of the spawns.
#[rustfmt::skip]
pub(crate) const SPAWNS: StateSection = StateSection { // fixed: the section of the spawns
    name: "spawns",
    capture: |sim| {
        let counter = sim.resources.get::<Spawns>().map_or(0, Spawns::counter);
        if counter == 0 {
            return Ok(None);
        }
        spawn_state_text(counter).map(|text| Some(text.into_bytes()))
    },
    read: |saved, _| {
        let counter = match saved.bytes {
            Some(bytes) => spawn_state_of(saved.file, bytes)?,
            None => 0,
        };
        Ok(Read {
            apply: Box::new(move |sim| {
                if let Some(spawns) = sim.resources.get_mut::<Spawns>() {
                    spawns.restore(counter);
                }
                Ok(())
            }),
            afresh: false,
            warnings: Vec::new(),
        })
    },
};

/// The text of the counter `counter`.
///
/// # Errors
/// The errors of writing a document (none for this name).
pub(crate) fn spawn_state_text(counter: u64) -> Result<String> {
    own_text(&Document {
        header: Header {
            doc_type: SPAWN_STATE_TYPE.to_owned(),
            version: SPAWN_STATE_VERSION,
            schema: None,
        },
        value: Value::Struct(vec![("counter".to_owned(), Value::UInt(counter))]),
    })
}

/// The counter of the section `bytes` of the slot `file`.
///
/// # Errors
/// `ATL-SAVE-0006` when the bytes are not a spawn state; `ATL-FORMAT-0007` for a newer version.
pub(crate) fn spawn_state_of(file: &str, bytes: &[u8]) -> Result<u64> {
    let not_this = || {
        err!(
            BAD_WORLD,
            file = file,
            reason = "its spawns section is not a spawn state"
        )
    };
    let text = std::str::from_utf8(bytes).map_err(|_| not_this())?;
    let document = read_own_text(file, text)?;
    if document.header.doc_type != SPAWN_STATE_TYPE {
        return Err(not_this());
    }
    document.expect_version(file, SPAWN_STATE_VERSION)?;
    match &document.value {
        Value::Struct(fields) => match fields.as_slice() {
            [(name, Value::UInt(counter))] if name == "counter" => Ok(*counter),
            [(name, Value::Int(counter))] if name == "counter" => {
                u64::try_from(*counter).map_err(|_| not_this())
            }
            _ => Err(not_this()),
        },
        _ => Err(not_this()),
    }
}

#[cfg(test)]
#[path = "spawn_state_tests.rs"]
mod tests;

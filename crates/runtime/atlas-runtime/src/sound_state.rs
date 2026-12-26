//! The section `sounds` of a save (features `audio` and `saves`): what each sound asset played
//! so far remembers, as a `sound_state` document (`plays`, `last` or -1, the clips of the shuffle
//! still to play, and the ticks of cooldown left). What plays is not kept.

use std::collections::BTreeMap;

use atlas_audio::{AssetMemory, PickState};
use atlas_core::{err, AtlasError, Result};
use atlas_format::{Document, Header};
use atlas_reflect::Value;
use atlas_replay::{own_text, read_own_text};
use atlas_save::errors::BAD_WORLD;

/// The document type in the header.
const SOUND_STATE_TYPE: &str = "sound_state"; // fixed: the format name of formats.toml
/// The version this build writes and reads.
pub(crate) const SOUND_STATE_VERSION: u32 = 1; // fixed: the schema version of the section

/// The text of `memory`.
///
/// # Errors
/// The errors of writing a document (none for these names).
pub(crate) fn sound_state_text(memory: &BTreeMap<String, AssetMemory>) -> Result<String> {
    let int = |n: u64| Value::Int(i64::try_from(n).unwrap_or(i64::MAX));
    let assets = memory
        .iter()
        .map(|(path, m)| {
            let order = m.picks.order.iter().map(|&c| int(c.into())).collect();
            let last = m.picks.last.map_or(Value::Int(-1), |c| int(c.into()));
            Value::Struct(vec![
                ("sound".to_owned(), Value::Str(path.clone())),
                ("plays".to_owned(), int(m.picks.plays)),
                ("last".to_owned(), last),
                ("order".to_owned(), Value::List(order)),
                ("wait".to_owned(), int(m.wait)),
            ])
        })
        .collect();
    own_text(&Document {
        header: Header {
            doc_type: SOUND_STATE_TYPE.to_owned(),
            version: SOUND_STATE_VERSION,
            schema: None,
        },
        value: Value::Struct(vec![("assets".to_owned(), Value::List(assets))]),
    })
}

fn whole(value: Option<&Value>) -> Option<u64> {
    match value? {
        Value::Int(i) => u64::try_from(*i).ok(),
        Value::UInt(u) => Some(*u),
        _ => None,
    }
}

fn place(value: &Value) -> Option<u32> {
    whole(Some(value)).and_then(|n| u32::try_from(n).ok())
}

fn memory_of(value: &Value) -> Option<(String, AssetMemory)> {
    let Some(Value::Str(sound)) = value.field("sound") else {
        return None;
    };
    let last = match value.field("last")? {
        Value::Int(-1) => None,
        other => Some(place(other)?),
    };
    let Some(Value::List(order)) = value.field("order") else {
        return None;
    };
    let picks = PickState {
        plays: whole(value.field("plays"))?,
        last,
        order: order.iter().map(place).collect::<Option<_>>()?,
    };
    let wait = whole(value.field("wait"))?;
    Some((sound.clone(), AssetMemory { picks, wait }))
}

/// Reads the section of the save `file`.
///
/// # Errors
/// `ATL-SAVE-0010` for a section that is not this document; the errors of the format.
pub(crate) fn sound_state_of(file: &str, bytes: &[u8]) -> Result<BTreeMap<String, AssetMemory>> {
    let bad = || -> AtlasError {
        let reason = "its sounds section is not a sound state";
        err!(BAD_WORLD, file = file, reason = reason)
    };
    let text = std::str::from_utf8(bytes).map_err(|_| bad())?;
    let document = read_own_text(file, text)?;
    if document.header.doc_type != SOUND_STATE_TYPE {
        return Err(bad());
    }
    document.expect_version(file, SOUND_STATE_VERSION)?;
    let Some(Value::List(assets)) = document.value.field("assets") else {
        return Err(bad());
    };
    assets
        .iter()
        .map(|asset| memory_of(asset).ok_or_else(bad))
        .collect()
}

#[cfg(test)]
#[path = "sound_state_tests.rs"]
mod tests;

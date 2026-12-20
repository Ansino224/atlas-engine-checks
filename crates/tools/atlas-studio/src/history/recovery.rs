//! Crash recovery: rebuild the unsaved work from the autosave (the last valid snapshot, then the
//! journal records in order) and decide whether there is anything to offer: only when the rebuilt
//! state differs from the saved files ("the journal is newer than the files").

use std::collections::BTreeMap;

use atlas_core::Result;
use atlas_history::Recoverable;

use super::record::EditRecord;
use crate::errors::RECOVERY_DAMAGED;

/// Work found after an abnormal end of the last session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recovery {
    /// The rebuilt text of every document that differs from its saved file, by project path.
    pub documents: BTreeMap<String, String>,
    /// Journal records replayed.
    pub records: usize,
    /// Why replay stopped early, when it did (the records after it are lost).
    pub stopped: Option<String>,
    /// Bytes at the end of the journal that could not be read.
    pub lost_bytes: u64,
}

/// Rebuilds the work in `found`; `saved` reads a saved document by project path. `Ok(None)`
/// when nothing differs from the saved files.
///
/// # Errors
/// `ATL-STUDIO-0002` when a snapshot document is not text.
pub fn rebuild(
    found: &Recoverable,
    saved: &dyn Fn(&str) -> Option<String>,
) -> Result<Option<Recovery>> {
    let mut docs: BTreeMap<String, String> = BTreeMap::new();
    for (path, bytes) in &found.documents {
        let text = String::from_utf8(bytes.clone()).map_err(|_| {
            atlas_core::err!(
                RECOVERY_DAMAGED,
                reason = format!("the snapshot of {path} is not text")
            )
        })?;
        docs.insert(path.clone(), text);
    }
    let mut records = 0;
    let mut stopped = None;
    for bytes in &found.edits {
        let next = EditRecord::decode(bytes).and_then(|record| {
            let base = match docs.get(&record.scene) {
                Some(text) => text.clone(),
                None => saved(&record.scene).unwrap_or_default(),
            };
            Ok((record.apply(&base)?, record.scene))
        });
        match next {
            Ok((text, scene)) => {
                docs.insert(scene, text);
                records += 1;
            }
            Err(e) => {
                stopped = Some(e.to_string());
                break;
            }
        }
    }
    docs.retain(|path, text| saved(path).as_deref() != Some(text.as_str()));
    if docs.is_empty() {
        return Ok(None);
    }
    Ok(Some(Recovery {
        documents: docs,
        records,
        stopped,
        lost_bytes: found.lost_bytes,
    }))
}

//! The action cache: results of tasks, stored by content and found by key.
//!
//! The objects live in the content-addressed [`Store`] of `atlas-history` (the same store that
//! keeps project versions, SHA-256, atomic writes, verified on read). Next to it, one text file
//! (`actions.txt`) maps an **action key** to a record: the output object and the content hash of
//! every file the task read. A lookup is a hit only if every one of those files still has the
//! recorded hash and the output object is in the store and hashes to its name. Nothing in the
//! table is trusted: it is a cache, a damaged table is dropped whole and rebuilt, and a damaged
//! object is a miss.
//!
//! The key names the task and the document it ran on, never the contents: the inputs of a task
//! (the parents of a layer, the fragments a `use` pulls in) are known only after it ran once, so
//! they are recorded with the result and checked on lookup (the depfile of ninja). A key that
//! included the content would have to read the document first.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use atlas_core::{AtlasError, Diagnostic, Result};
use atlas_history::{Hash, Store};

use crate::errors::BAD_TABLE;

/// Tells action keys apart from other hashes of the same bytes and from another layout.
const KEY_TAG: &[u8] = b"atlas.action.v1\0"; // fixed: the domain tag of the key layout
/// First line of the table.
const TABLE_HEADER: &str = "atlas-actions 1"; // fixed: the version of the table format
/// The name of the table inside the cache folder.
const TABLE_FILE: &str = "actions.txt"; // fixed: the name of the file the cache keeps

/// What a task read and made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    /// The content hash of every file the task read, by project path.
    pub inputs: BTreeMap<String, Hash>,
    /// The output object.
    pub output: Hash,
}

/// Tasks and their results, in a folder.
pub struct ActionCache {
    store: Store,
    table: PathBuf,
    records: BTreeMap<Hash, Record>,
    dirty: bool,
    damage: Option<String>,
}

fn push_frame(bytes: &mut Vec<u8>, text: &str) {
    bytes.extend_from_slice(&(text.len() as u64).to_le_bytes());
    bytes.extend_from_slice(text.as_bytes());
}

impl ActionCache {
    /// Opens (or creates) the cache in `folder`. A table that cannot be read is dropped and
    /// reported by [`ActionCache::damage`].
    ///
    /// # Errors
    /// `ATL-HIST-0006` if the folder cannot be created.
    pub fn open(folder: &Path) -> Result<Self> {
        let store = Store::open(folder)?;
        let table = folder.join(TABLE_FILE);
        let (records, damage) = match std::fs::read_to_string(&table) {
            Ok(text) => match decode_table(&text) {
                Ok(records) => (records, None),
                Err(error) => (BTreeMap::new(), Some(error.to_string())),
            },
            Err(_) => (BTreeMap::new(), None),
        };
        Ok(Self {
            store,
            table,
            records,
            dirty: false,
            damage,
        })
    }

    /// The key of `task` (with its `version`: raise it when the task's logic changes) on `subject`
    /// (a project path).
    #[must_use]
    pub fn key(task: &str, version: u32, subject: &str) -> Hash {
        let mut bytes = KEY_TAG.to_vec();
        push_frame(&mut bytes, task);
        bytes.extend_from_slice(&version.to_le_bytes());
        push_frame(&mut bytes, subject);
        Hash::of(&bytes)
    }

    /// How many records.
    #[must_use]
    pub fn len(&self) -> usize {
        self.records.len()
    }

    /// Whether there are none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// Why the table was dropped when the cache was opened, if it was.
    #[must_use]
    pub fn damage(&self) -> Option<&str> {
        self.damage.as_deref()
    }

    /// The output recorded under `key`, if every input still has its recorded hash (`current`
    /// says what a file hashes to now, or `None` if it cannot be read) and the output object is
    /// intact.
    pub fn lookup(&self, key: &Hash, current: &dyn Fn(&str) -> Option<Hash>) -> Option<Vec<u8>> {
        let record = self.records.get(key)?;
        let unchanged = record
            .inputs
            .iter()
            .all(|(name, hash)| current(name) == Some(*hash));
        if !unchanged {
            return None;
        }
        self.store.get(&record.output).ok()
    }

    /// Stores the output and records it under `key` with the inputs it was made from.
    ///
    /// # Errors
    /// `ATL-HIST-0006` and `ATL-HIST-0004` from the store; an internal error for an input name
    /// with a control character (the table is one line per record).
    pub fn record(
        &mut self,
        key: Hash,
        inputs: &BTreeMap<String, Hash>,
        output: &[u8],
    ) -> Result<Hash> {
        if inputs.keys().any(|name| name.chars().any(char::is_control)) {
            return Err(AtlasError::Internal(
                "an input name has a control character".into(),
            ));
        }
        let hash = Hash::of(output);
        // Recorded already and asked for again: what is there may be damaged.
        let again = self.records.get(&key).is_some_and(|r| r.output == hash);
        let output = if again {
            self.store.put_whole(output)?
        } else {
            self.store.put(output)?
        };
        let record = Record {
            inputs: inputs.clone(),
            output,
        };
        if self.records.insert(key, record.clone()) != Some(record) {
            self.dirty = true;
        }
        Ok(output)
    }

    /// Writes the table if it changed (atomically: a cut leaves the old table or the new one).
    ///
    /// # Errors
    /// `ATL-HIST-0006` if it cannot be written.
    pub fn save(&mut self) -> Result<()> {
        if !self.dirty && self.damage.is_none() {
            return Ok(());
        }
        let text = encode_table(&self.records);
        atlas_core::fs::write_atomically(&self.table, text.as_bytes()).map_err(|error| {
            atlas_core::err!(
                atlas_history::errors::IO,
                path = self.table.display(),
                reason = error
            )
        })?;
        self.dirty = false;
        self.damage = None;
        Ok(())
    }
}

/// The table as text: a header, then one line per record, sorted by key. Tab-separated: the key,
/// the output, then pairs of input name and hash.
#[must_use]
pub fn encode_table(records: &BTreeMap<Hash, Record>) -> String {
    let mut out = String::from(TABLE_HEADER);
    out.push('\n');
    for (key, record) in records {
        let _ = write!(out, "{key}\t{}", record.output);
        for (name, hash) in &record.inputs {
            let _ = write!(out, "\t{name}\t{hash}");
        }
        out.push('\n');
    }
    out
}

fn damaged(reason: &str) -> AtlasError {
    AtlasError::coded(Diagnostic::new(
        &BAD_TABLE,
        &[("reason", reason.to_owned())],
    ))
}

/// Reads a table. Any line that is not exactly what [`encode_table`] writes makes the whole
/// table invalid: a cache is cheaper to rebuild than to repair.
///
/// # Errors
/// `ATL-CLI-0003` with the reason.
pub fn decode_table(text: &str) -> Result<BTreeMap<Hash, Record>> {
    let mut lines = text.lines();
    if lines.next() != Some(TABLE_HEADER) {
        return Err(damaged("the first line is not the table header"));
    }
    let mut records = BTreeMap::new();
    for line in lines {
        let mut fields = line.split('\t');
        let key = fields.next().and_then(Hash::from_hex);
        let output = fields.next().and_then(Hash::from_hex);
        let (Some(key), Some(output)) = (key, output) else {
            return Err(damaged("a line does not start with a key and an output"));
        };
        let mut inputs = BTreeMap::new();
        while let Some(name) = fields.next() {
            let Some(hash) = fields.next().and_then(Hash::from_hex) else {
                return Err(damaged("an input has no valid hash"));
            };
            if name.is_empty() || inputs.insert(name.to_owned(), hash).is_some() {
                return Err(damaged("an input name is empty or repeated"));
            }
        }
        if records.insert(key, Record { inputs, output }).is_some() {
            return Err(damaged("a key is repeated"));
        }
    }
    Ok(records)
}

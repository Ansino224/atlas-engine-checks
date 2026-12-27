//! The modification-time fast path of the scan: what a document looked like (size and
//! modification time) the last time it was read, with the hash and the id it had. A document
//! whose size and time are unchanged is not read, hashed or parsed again.
//!
//! Safety of the shortcut: a row is stored only for a regular file (never a link, whose target
//! may move) that was modified at least [`SETTLE_NS`] before the scan, so an edit that lands in
//! the same clock tick as the scan and keeps the size is read again on the next run (the "racy"
//! rule of Git's index). The table is valid for the project limit on file size it was written
//! with and for the default format limits of the scan; any damaged line discards the whole
//! table, which only costs one full scan.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use atlas_core::{AtlasError, Diagnostic, Result};
use atlas_format::StableId;
use atlas_history::Hash;

use crate::errors::IO;

/// First line of the file.
const HEADER: &str = "atlas-stat 1"; // fixed: the version of the table format

/// A file younger than this (nanoseconds) when scanned is not trusted by size and time.
const SETTLE_NS: u128 = 2_000_000_000; // fixed: above the coarsest file time resolution in use (FAT, 2 s)

/// What one document was when it was last read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Row {
    pub len: u64,
    pub mtime_ns: u128,
    pub hash: Hash,
    pub id: Option<StableId>,
}

/// The rows of the documents of one project.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StatTable {
    rows: BTreeMap<String, Row>,
    limit: u64,
}

impl StatTable {
    /// An empty table for a project whose files may be `limit` bytes.
    #[must_use]
    pub fn new(limit: u64) -> Self {
        Self {
            rows: BTreeMap::new(),
            limit,
        }
    }

    /// Reads the table at `path`; a missing, damaged or foreign table (another limit) is empty.
    #[must_use]
    pub fn load(path: &Path, limit: u64) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| Self::parse(&text, limit))
            .unwrap_or_else(|| Self::new(limit))
    }

    /// The table written by [`StatTable::to_text`], or `None` if any line is damaged or the
    /// limit differs.
    #[must_use]
    pub fn parse(text: &str, limit: u64) -> Option<Self> {
        let mut lines = text.lines();
        let header = lines.next()?;
        if header != format!("{HEADER} {limit}") {
            return None;
        }
        let mut rows = BTreeMap::new();
        for line in lines {
            let mut part = line.split('\t');
            let name = part.next()?.to_owned();
            let len = part.next()?.parse().ok()?;
            let mtime_ns = part.next()?.parse().ok()?;
            let hash = Hash::from_hex(part.next()?)?;
            let id = match part.next()? {
                "-" => None,
                text => Some(StableId::parse(text).ok()?),
            };
            if part.next().is_some() {
                return None;
            }
            rows.insert(
                name,
                Row {
                    len,
                    mtime_ns,
                    hash,
                    id,
                },
            );
        }
        Some(Self { rows, limit })
    }

    /// The text form: a header, then one line per document (path, size, time, hash, id or `-`).
    #[must_use]
    pub fn to_text(&self) -> String {
        let mut text = format!("{HEADER} {}\n", self.limit);
        for (name, row) in &self.rows {
            if name.contains(['\t', '\n']) {
                continue;
            }
            let id = row.id.as_ref().map_or("-", StableId::as_str);
            let _ = writeln!(
                text,
                "{name}\t{}\t{}\t{}\t{id}",
                row.len, row.mtime_ns, row.hash
            );
        }
        text
    }

    /// Writes the table atomically, creating the folder.
    ///
    /// # Errors
    /// `ATL-ASSET-0005` when the file cannot be written.
    pub fn save(&self, path: &Path) -> Result<()> {
        let io = |error: std::io::Error| {
            AtlasError::coded(Diagnostic::new(
                &IO,
                &[
                    ("path", path.display().to_string()),
                    ("reason", error.to_string()),
                ],
            ))
        };
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(io)?;
        }
        atlas_core::fs::write_atomically(path, self.to_text().as_bytes()).map_err(io)
    }

    /// Number of documents the table remembers.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether the table remembers nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The row of `name` if its size and time are those given and the file may be trusted.
    pub(crate) fn lookup(&self, name: &str, len: u64, mtime_ns: u128) -> Option<&Row> {
        self.rows
            .get(name)
            .filter(|row| row.len == len && row.mtime_ns == mtime_ns && len <= self.limit)
    }

    /// Replaces the rows with those of the documents seen by this scan.
    pub(crate) fn replace(&mut self, rows: BTreeMap<String, Row>) {
        self.rows = rows;
    }
}

/// Size and modification time (nanoseconds since the epoch) of a regular file that is not a
/// link, or `None` when the fast path must not be used for it.
pub(crate) fn stat(path: &Path) -> Option<(u64, u128)> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let mtime = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some((meta.len(), mtime.as_nanos()))
}

/// Whether a file modified at `mtime_ns` is old enough to be trusted by size and time.
pub(crate) fn settled(mtime_ns: u128) -> bool {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .is_ok_and(|now| now.as_nanos() >= mtime_ns + SETTLE_NS)
}

//! The modification-time fast path of a snapshot: what a file looked like (size and
//! modification time) the last time the repository read it, with the hash it had. A file whose
//! size and time are unchanged is not read or hashed again.
//!
//! Safety of the shortcut: a row is stored only for a regular file (never a link) that was
//! modified at least [`SETTLE_NS`] before the scan, so an edit that lands in the same clock tick
//! as the scan and keeps the size is read again on the next run (the "racy" rule of Git's
//! index). The table is valid for the object size limit it was written with; any damaged line
//! discards the whole table, which only costs one full scan. The table belongs to one
//! repository (it lives in its state folder) and holds no global state.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::Metadata;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::hash::Hash;

/// First line of the file.
const HEADER: &str = "atlas-history-stat 1"; // fixed: the version of the table format

/// A file younger than this (nanoseconds) when scanned is not trusted by size and time.
const SETTLE_NS: u128 = 2_000_000_000; // fixed: above the coarsest file time resolution in use (FAT, 2 s)

/// What one file was when it was last read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Row {
    pub len: u64,
    pub mtime_ns: u128,
    pub hash: Hash,
}

/// The rows of the files of one repository.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct StatTable {
    rows: BTreeMap<String, Row>,
    limit: u64,
}

impl StatTable {
    /// An empty table for a store whose objects may be `limit` bytes.
    pub(crate) fn new(limit: u64) -> Self {
        Self {
            rows: BTreeMap::new(),
            limit,
        }
    }

    /// Reads the table at `path`; a missing, damaged or foreign table (another limit) is empty.
    pub(crate) fn load(path: &Path, limit: u64) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| Self::parse(&text, limit))
            .unwrap_or_else(|| Self::new(limit))
    }

    /// The table written by [`StatTable::to_text`], or `None` if any line is damaged or the
    /// limit differs.
    pub(crate) fn parse(text: &str, limit: u64) -> Option<Self> {
        let mut lines = text.lines();
        if lines.next()? != format!("{HEADER} {limit}") {
            return None;
        }
        let mut rows = BTreeMap::new();
        for line in lines {
            let mut part = line.split('\t');
            let name = part.next()?.to_owned();
            let len = part.next()?.parse().ok()?;
            let mtime_ns = part.next()?.parse().ok()?;
            let hash = Hash::from_hex(part.next()?)?;
            if part.next().is_some() {
                return None;
            }
            rows.insert(
                name,
                Row {
                    len,
                    mtime_ns,
                    hash,
                },
            );
        }
        Some(Self { rows, limit })
    }

    /// The text form: a header, then one line per file (path, size, time, hash).
    pub(crate) fn to_text(&self) -> String {
        let mut text = format!("{HEADER} {}\n", self.limit);
        for (name, row) in &self.rows {
            if name.contains(['\t', '\n']) {
                continue;
            }
            let _ = writeln!(text, "{name}\t{}\t{}\t{}", row.len, row.mtime_ns, row.hash);
        }
        text
    }

    /// The hash of `name` if its size and time are those given (a row is stored only for a
    /// file that was settled when scanned).
    pub(crate) fn lookup(&self, name: &str, len: u64, mtime_ns: u128) -> Option<Hash> {
        self.rows
            .get(name)
            .filter(|row| row.len == len && row.mtime_ns == mtime_ns && len <= self.limit)
            .map(|row| row.hash)
    }

    /// Replaces the rows with those of the files seen by this scan.
    pub(crate) fn replace(&mut self, rows: BTreeMap<String, Row>) {
        self.rows = rows;
    }
}

/// Size and modification time (nanoseconds since the epoch) of a regular file that is not a
/// link, or `None` when the fast path must not be used for it. `meta` comes from
/// `symlink_metadata`, so a link is never a regular file here.
pub(crate) fn stat(meta: &Metadata) -> Option<(u64, u128)> {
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

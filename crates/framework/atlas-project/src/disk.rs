//! What a session knows about a file as it is on disk, so an edit made by someone else is seen
//! before a command and before a save (limitation L-project-01).

use std::path::Path;
use std::time::SystemTime;

use atlas_core::{err, Result};
use atlas_history::Hash;

use crate::errors::CHANGED_ON_DISK;

/// The hash of the bytes of a file, and its modification time and length when they were read or
/// written by the session.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stamp {
    pub(crate) hash: Hash,
    mtime: Option<SystemTime>,
    len: u64,
}

fn mtime_and_len(path: &Path) -> Option<(Option<SystemTime>, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok(), meta.len()))
}

impl Stamp {
    /// The stamp of bytes that were just read from `path` (or written to it).
    pub(crate) fn of(path: &Path, bytes: &[u8]) -> Self {
        let (mtime, len) = mtime_and_len(path).unwrap_or((None, bytes.len() as u64));
        Self {
            hash: Hash::of(bytes),
            mtime,
            len,
        }
    }

    /// Whether the file is still the one this stamp describes: first the modification time and
    /// length, and only when one differs the hash of the bytes (a touched file with the same
    /// content is not a conflict).
    ///
    /// # Errors
    /// `ATL-PROJECT-0009` naming `file` if the file is gone, unreadable or holds other bytes.
    pub(crate) fn check(&mut self, path: &Path, file: &str) -> Result<()> {
        let changed = || err!(CHANGED_ON_DISK, file = file);
        let (mtime, len) = mtime_and_len(path).ok_or_else(changed)?;
        if mtime.is_some() && mtime == self.mtime && len == self.len {
            return Ok(());
        }
        let bytes = std::fs::read(path).map_err(|_| changed())?;
        if Hash::of(&bytes) != self.hash {
            return Err(changed());
        }
        self.mtime = mtime;
        self.len = len;
        Ok(())
    }
}

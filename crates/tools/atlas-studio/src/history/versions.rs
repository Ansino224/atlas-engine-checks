//! Project versions in the Studio: save a version of the saved files, list the versions, and
//! restore one through the lossless restore of `atlas-history` (the current files become a
//! version of their own first, so a restore is undone by restoring that version).

use std::path::Path;

use atlas_core::{err, Result};
use atlas_history::{Hash, Repo};

use crate::errors::{NO_SUCH_VERSION, RESTORE_UNSAVED};

/// One version as the list shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionRow {
    /// The version id.
    pub id: Hash,
    /// Its name (`State before restore` for the automatic ones).
    pub name: String,
    /// Its time, seconds since the Unix epoch as the host gave it.
    pub time: u64,
}

/// The versions of the project at `root`, newest first.
///
/// # Errors
/// `ATL-HIST-*` when the store cannot be read.
pub fn list(root: &Path) -> Result<Vec<VersionRow>> {
    let repo = Repo::open(root)?;
    Ok(repo
        .versions()?
        .into_iter()
        .map(|(id, v)| VersionRow {
            id,
            name: v.name,
            time: v.time,
        })
        .collect())
}

/// Saves a version of the project files as they are on the disk.
///
/// # Errors
/// `ATL-HIST-*` when the store cannot be written.
pub fn save(root: &Path, name: &str, time: u64) -> Result<Hash> {
    Repo::open(root)?.snapshot(name, "", time)
}

/// Whether a version may be restored now: never over unsaved changes (they would be lost, as
/// the restore keeps only what is on the disk).
///
/// # Errors
/// `ATL-STUDIO-0003` when `dirty`.
pub fn check_restorable(dirty: bool) -> Result<()> {
    if dirty {
        return Err(err!(RESTORE_UNSAVED));
    }
    Ok(())
}

/// Restores the version `id` (64 hexadecimal digits); the files of the project become exactly
/// that version's, and the state before is kept as a version. Returns the new version.
///
/// # Errors
/// `ATL-STUDIO-0004` for an id the project does not have; `ATL-HIST-*` from the restore.
pub fn restore(root: &Path, id: &str, time: u64) -> Result<Hash> {
    let repo = Repo::open(root)?;
    let missing = || err!(NO_SUCH_VERSION, version = id);
    let hash = Hash::from_hex(id).ok_or_else(missing)?;
    if !repo.versions()?.iter().any(|(v, _)| *v == hash) {
        return Err(missing());
    }
    repo.restore(&hash, time)
}

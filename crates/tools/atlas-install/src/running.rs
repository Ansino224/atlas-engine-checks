//! The running check of section 6 step 1: every Hub and Studio process holds an operating-system
//! lock on `state/running/<pid>.lock` while it runs, and an uninstall that finds one still held
//! stops before it removes anything.
//!
//! The holder writes what it shows (a project folder, or `Atlas Hub`) into its file and then takes
//! a shared lock on it (std `File::try_lock_shared`, no `unsafe`), so a reader can still read the
//! text; the check reads it and tries an exclusive lock, which a held lock refuses. A file whose
//! lock nobody holds is left over from a process that ended without its clean-up, and is removed.

use std::fs::{self, File, TryLockError};
use std::io::{ErrorKind, Read as _, Write as _};
use std::path::{Path, PathBuf};

use atlas_core::{err, Result};

use crate::errors::ATLAS_RUNNING;
use crate::sentinel::io_error;

/// The folder of the lock files, under the state folder (section 3).
pub const RUNNING_DIR: &str = "running"; // fixed: the layout of the beta installer, section 3
/// The extension of a lock file.
const LOCK_EXTENSION: &str = "lock"; // fixed: section 6 step 1, `<pid>.lock`
/// The longest text a lock file names (a project folder).
const MAX_TEXT: u64 = 4096; // fixed: far above a path, small enough to read whole

/// A running process's lock, held until the value is dropped (or the process ends).
#[derive(Debug)]
pub struct RunningLock {
    file: File,
    path: PathBuf,
}

impl RunningLock {
    /// Writes `what` (the project folder, or `Atlas Hub`) into `state/running/<pid>.lock` and
    /// holds a lock on it.
    ///
    /// # Errors
    /// `ATL-INSTALL-0007` when the folder or the file cannot be made or locked.
    pub fn hold(state: &Path, what: &str) -> Result<Self> {
        Self::hold_as(state, std::process::id(), what)
    }

    /// [`RunningLock::hold`] under the process id `pid` (tests hold several in one process).
    pub(crate) fn hold_as(state: &Path, pid: u32, what: &str) -> Result<Self> {
        let folder = state.join(RUNNING_DIR);
        fs::create_dir_all(&folder).map_err(|e| io_error("create", &folder, &e))?;
        let path = folder.join(format!("{pid}.{LOCK_EXTENSION}"));
        let mut file = File::create(&path).map_err(|e| io_error("write", &path, &e))?;
        file.write_all(what.as_bytes())
            .and_then(|()| file.flush())
            .map_err(|e| io_error("write", &path, &e))?;
        match file.try_lock_shared() {
            Ok(()) => Ok(Self { file, path }),
            Err(TryLockError::WouldBlock) => {
                let error = std::io::Error::new(ErrorKind::WouldBlock, "another holder");
                Err(io_error("lock", &path, &error))
            }
            Err(TryLockError::Error(error)) => Err(io_error("lock", &path, &error)),
        }
    }

    /// The lock file.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for RunningLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
        let _ = fs::remove_file(&self.path);
    }
}

/// One running Hub or Studio.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Running {
    /// What it shows: a project folder, or `Atlas Hub`.
    pub what: String,
    /// Its process id.
    pub pid: u32,
}

/// The Hubs and Studios that hold a lock under `state` (sorted), removing lock files nobody
/// holds. No folder means nothing runs.
///
/// # Errors
/// `ATL-INSTALL-0007` when the folder or a lock file cannot be read.
pub fn running(state: &Path) -> Result<Vec<Running>> {
    let folder = state.join(RUNNING_DIR);
    let entries = match fs::read_dir(&folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(io_error("read", &folder, &error)),
    };
    let mut found = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| io_error("read", &folder, &e))?;
        let path = entry.path();
        let pid = path
            .extension()
            .filter(|ext| *ext == LOCK_EXTENSION)
            .and_then(|_| path.file_stem())
            .and_then(|stem| stem.to_str())
            .and_then(|stem| stem.parse::<u32>().ok());
        let Some(pid) = pid else { continue };
        let file = match File::open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(error) => return Err(io_error("read", &path, &error)),
        };
        let mut what = String::new();
        let _ = (&file).take(MAX_TEXT).read_to_string(&mut what);
        match file.try_lock() {
            Ok(()) => {
                drop(file);
                let _ = fs::remove_file(&path);
            }
            Err(TryLockError::WouldBlock) => found.push(Running { what, pid }),
            Err(TryLockError::Error(error)) => return Err(io_error("lock", &path, &error)),
        }
    }
    found.sort();
    Ok(found)
}

/// Stops with `ATL-INSTALL-0016`, naming what runs, when a Hub or a Studio holds a lock under
/// `state`.
///
/// # Errors
/// `ATL-INSTALL-0016`, or `0007` when the folder cannot be read.
pub fn refuse_if_running(state: &Path) -> Result<()> {
    refuse(&running(state)?)
}

/// [`refuse_if_running`] under any of `states`, leaving out the process `but` (an update holds
/// a lock itself): the one rule of the uninstall, the update and the check an uninstaller makes
/// before its temporary copy starts.
///
/// # Errors
/// `ATL-INSTALL-0016`, or `0007` when a folder cannot be read.
pub fn refuse_running(states: &[PathBuf], but: Option<u32>) -> Result<()> {
    let mut found = Vec::new();
    let mut seen: Vec<&PathBuf> = Vec::new();
    for state in states {
        if !seen.contains(&state) {
            seen.push(state);
            found.extend(running(state)?);
        }
    }
    found.retain(|r| Some(r.pid) != but);
    found.sort();
    found.dedup();
    refuse(&found)
}

/// Refuses when something was found running, naming it.
fn refuse(found: &[Running]) -> Result<()> {
    if found.is_empty() {
        return Ok(());
    }
    let mut names: Vec<&str> = found
        .iter()
        .map(|r| {
            if r.what.is_empty() {
                "Atlas"
            } else {
                r.what.as_str()
            }
        })
        .collect();
    names.dedup();
    Err(err!(ATLAS_RUNNING, running = names.join(", ")))
}

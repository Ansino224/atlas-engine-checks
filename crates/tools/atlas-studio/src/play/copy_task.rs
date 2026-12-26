//! What a run's copy is made of and what it shares with who follows it (SA-15): the project as it
//! is at the press ([`CopySource`]), the progress and the cancel of the copy ([`CopyProgress`]),
//! and the files that change on disk behind it ([`Late`]). The launch makes the copy
//! ([`super::launch`]), off the interface's thread in the window.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::sync::atomic::AtomicBool;
use std::sync::atomic::{AtomicUsize, Ordering};
#[cfg(test)]
use std::sync::Arc;
use std::sync::{Mutex, MutexGuard, PoisonError};

use atlas_core::Result;

use super::copy::mirror_file;
use crate::task::Cancel;

/// What a run's copy is made of: the project's folder, and its documents as the session held
/// them at the press.
#[derive(Clone, Debug, Default)]
pub struct CopySource {
    /// The project's folder.
    pub root: PathBuf,
    /// The text of each open document by its project path.
    pub documents: BTreeMap<String, String>,
}

/// What a launch works on.
#[derive(Clone, Debug)]
pub enum Prepared {
    /// A folder that is ready.
    Folder(PathBuf),
    /// A copy to make first.
    Copy(CopySource),
}

impl From<PathBuf> for Prepared {
    fn from(folder: PathBuf) -> Self {
        Self::Folder(folder)
    }
}

/// What a copy under way shares with who follows it.
#[derive(Debug, Default)]
pub struct CopyProgress {
    done: AtomicUsize,
    total: AtomicUsize,
    cancel: Cancel,
    /// A test keeps the copy from its first file on.
    #[cfg(test)]
    held: Option<Arc<AtomicBool>>,
}

impl CopyProgress {
    /// The number of files is known.
    pub fn files(&self, total: usize) {
        self.total.store(total, Ordering::Relaxed);
    }

    /// One file more is in the copy.
    pub fn one_done(&self) {
        self.done.fetch_add(1, Ordering::Relaxed);
    }

    /// Ends the copy at the next block of a file.
    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    /// Whether the copy was cancelled: it ends at the next block of a file.
    pub fn cancelled(&self) -> bool {
        #[cfg(test)]
        while self
            .held
            .as_ref()
            .is_some_and(|h| h.load(Ordering::Relaxed))
            && !self.cancel.cancelled()
        {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        self.cancel.cancelled()
    }

    /// What cancels it, for the task that makes the copy.
    #[must_use]
    pub fn canceller(&self) -> Cancel {
        self.cancel.clone()
    }

    /// A progress that waits while `held` is set (a test's copy of any size is under way).
    #[cfg(test)]
    pub(crate) fn held(held: &Arc<AtomicBool>) -> Self {
        Self {
            held: Some(Arc::clone(held)),
            ..Self::default()
        }
    }

    /// The share of the files in the copy, percent; 0 until they are counted.
    #[must_use]
    pub fn percent(&self) -> u8 {
        let total = self.total.load(Ordering::Relaxed);
        let done = self.done.load(Ordering::Relaxed).min(total);
        u8::try_from((done * 100).checked_div(total).unwrap_or(0)).unwrap_or(100)
    }
}

/// The files that changed on disk since a copy began: they are copied again at its end, so a run
/// starts on what is there.
#[derive(Debug, Default)]
pub struct Late(Mutex<Changes>);

#[derive(Debug, Default)]
struct Changes {
    paths: Vec<String>,
    /// The copy is whole: nothing here copies a file any more.
    whole: bool,
}

impl Late {
    fn lock(&self) -> MutexGuard<'_, Changes> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the copy is still being made.
    #[must_use]
    pub fn copying(&self) -> bool {
        !self.lock().whole
    }

    /// The file at `path` changed on disk. `false` when the copy is whole already: the caller
    /// copies the file.
    #[must_use]
    pub fn changed(&self, path: &str) -> bool {
        let mut changes = self.lock();
        if !changes.whole && !changes.paths.iter().any(|p| p == path) {
            changes.paths.push(path.to_owned());
        }
        !changes.whole
    }

    /// Copies what changed of the project at `root`, until nothing did: then the copy is whole.
    ///
    /// # Errors
    /// `ATL-RUN-0001` when the copy cannot be written.
    pub fn settle(&self, root: &Path) -> Result<()> {
        loop {
            let paths = {
                let mut changes = self.lock();
                changes.whole = changes.paths.is_empty();
                std::mem::take(&mut changes.paths)
            };
            if paths.is_empty() {
                return Ok(());
            }
            for path in paths {
                mirror_file(root, &path)?;
            }
        }
    }
}

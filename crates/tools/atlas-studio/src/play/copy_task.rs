//! The run copy off the interface's thread (SA-15): what a Play copies, taken as it is at the
//! press ([`CopySource`]), and the copy under way ([`CopyTask`]), which can be followed and
//! cancelled. A Studio over a script copies on its own thread instead, so a script's frames are
//! the same on every machine.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;

use atlas_cli::errors::RUN_START;
use atlas_core::{err, Result};

use super::copy::{copy_project, mirror_file};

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
    cancelled: AtomicBool,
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
        self.cancelled.store(true, Ordering::Relaxed);
    }

    /// Whether the copy was cancelled: it ends at the next block of a file.
    pub fn cancelled(&self) -> bool {
        #[cfg(test)]
        while self
            .held
            .as_ref()
            .is_some_and(|h| h.load(Ordering::Relaxed))
            && !self.cancelled.load(Ordering::Relaxed)
        {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        self.cancelled.load(Ordering::Relaxed)
    }

    /// The share of the files in the copy, percent; 0 until they are counted.
    #[must_use]
    pub fn percent(&self) -> u8 {
        let total = self.total.load(Ordering::Relaxed);
        let done = self.done.load(Ordering::Relaxed).min(total);
        u8::try_from((done * 100).checked_div(total).unwrap_or(0)).unwrap_or(100)
    }
}

/// A copy being made on a thread of its own.
#[derive(Debug)]
pub struct CopyTask {
    root: PathBuf,
    progress: Arc<CopyProgress>,
    /// The files that changed on disk since the copy began.
    late: Vec<String>,
    thread: Option<JoinHandle<Result<Option<PathBuf>>>>,
}

impl CopyTask {
    /// Starts the copy of `source`.
    ///
    /// # Errors
    /// `ATL-RUN-0001` when no thread can be started.
    pub fn start(source: CopySource, progress: CopyProgress) -> Result<Self> {
        let progress = Arc::new(progress);
        let shared = Arc::clone(&progress);
        let root = source.root.clone();
        let thread = std::thread::Builder::new()
            .name("run copy".to_owned())
            .spawn(move || copy_project(&source, &shared))
            .map_err(|e| err!(RUN_START, reason = format!("cannot copy the project: {e}")))?;
        Ok(Self {
            root,
            progress,
            late: Vec::new(),
            thread: Some(thread),
        })
    }

    /// A progress that waits while `held` is set (a test's copy of any size is under way).
    #[cfg(test)]
    pub(crate) fn held(held: &Arc<AtomicBool>) -> CopyProgress {
        CopyProgress {
            held: Some(Arc::clone(held)),
            ..CopyProgress::default()
        }
    }

    /// The share of the files in the copy, percent.
    #[must_use]
    pub fn percent(&self) -> u8 {
        self.progress.percent()
    }

    /// Whether the copy has ended (made, failed or cancelled): [`CopyTask::finish`] does not wait.
    #[must_use]
    pub fn ended(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }

    /// Ends the copy at the next block of a file. What it wrote stays (the next Play copies over
    /// it).
    pub fn cancel(&self) {
        self.progress.cancel();
    }

    /// The file at `path` changed on disk after the copy began: it is copied again at the end.
    pub fn changed(&mut self, path: &str) {
        if !self.late.iter().any(|p| p == path) {
            self.late.push(path.to_owned());
        }
    }

    /// Waits for the copy and gives its folder; `None` when it was cancelled.
    ///
    /// # Errors
    /// `ATL-RUN-0001` when the project cannot be read or the copy cannot be written.
    pub fn finish(mut self) -> Result<Option<PathBuf>> {
        let Some(thread) = self.thread.take() else {
            return Ok(None);
        };
        let stopped = || err!(RUN_START, reason = "the copy of the project stopped");
        let Some(folder) = thread.join().map_err(|_| stopped())?? else {
            return Ok(None);
        };
        for path in &self.late {
            mirror_file(&self.root, path)?;
        }
        Ok(Some(folder))
    }

    /// The project copied.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }
}

impl Drop for CopyTask {
    /// Cancels the copy and waits for its last block, so nothing writes after it.
    fn drop(&mut self) {
        self.cancel();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

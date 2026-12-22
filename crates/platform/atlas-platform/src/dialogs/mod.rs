//! The system's dialogs: pick a folder or files, choose where to save, say a message, and show a
//! path in the file manager. [`Dialogs`] runs one dialog at a time on its own thread over a
//! [`DialogBackend`]: the operating system's (feature `dialogs`, [`system_dialogs`]; feature
//! `message`, [`message_dialogs`]) or [`FakeDialogs`], a headless one that a test answers.

mod fake;
mod show;
#[cfg(feature = "message")]
mod system;

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, TryRecvError};

use atlas_core::{err, Result};

pub use fake::FakeDialogs;
pub use show::ShowCommand;
#[cfg(feature = "message")]
pub use system::message_dialogs;
#[cfg(feature = "dialogs")]
pub use system::system_dialogs;

use crate::errors::{DIALOG_BUSY, DIALOG_FAILED, SHOW_FAILED};

/// What a dialog asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DialogKind {
    /// One folder.
    Folder,
    /// One file that exists.
    File,
    /// One or more files that exist.
    Files,
    /// Where to save a file.
    Save {
        /// The name the dialog proposes.
        name: String,
    },
    /// Nothing: an error the person reads and closes. Its answer is no path.
    Message {
        /// What it says.
        text: String,
    },
}

/// Files a dialog offers, by their extensions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileFilter {
    /// What the person reads.
    pub name: String,
    /// The extensions, without the dot.
    pub extensions: Vec<String>,
}

impl FileFilter {
    /// Files with one of `extensions`, named `name`.
    #[must_use]
    pub fn new(name: &str, extensions: &[&str]) -> Self {
        Self {
            name: name.to_owned(),
            extensions: extensions.iter().map(|e| (*e).to_owned()).collect(),
        }
    }
}

/// A dialog to open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DialogRequest {
    /// What it asks for.
    pub kind: DialogKind,
    /// Its title.
    pub title: String,
    /// The folder it starts in; the system chooses without one, or when it is not there.
    pub start: Option<PathBuf>,
    /// The files it offers, every file without one. A dialog for a folder has none.
    pub filters: Vec<FileFilter>,
}

/// Shows a prepared dialog and waits for the person: the paths, or none when they cancel.
pub type Pick = Box<dyn FnOnce() -> Option<Vec<PathBuf>> + Send>;

/// What shows the dialogs.
pub trait DialogBackend {
    /// Prepares the dialog of `request`, on the thread of the window; the result shows it and
    /// waits, on another thread.
    ///
    /// # Errors
    /// `ATL-PLATFORM-0006` when the dialog cannot be prepared.
    fn dialog(&mut self, request: &DialogRequest) -> Result<Pick>;

    /// Starts the file manager.
    ///
    /// # Errors
    /// `ATL-PLATFORM-0006` when it does not start.
    fn launch(&mut self, command: &ShowCommand) -> Result<()>;
}

/// No dialogs: a build or a run without a window.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoDialogs;

impl NoDialogs {
    fn refused() -> atlas_core::AtlasError {
        err!(DIALOG_FAILED, reason = "there are no system dialogs here")
    }
}

impl DialogBackend for NoDialogs {
    fn dialog(&mut self, _request: &DialogRequest) -> Result<Pick> {
        Err(Self::refused())
    }

    fn launch(&mut self, _command: &ShowCommand) -> Result<()> {
        Err(Self::refused())
    }
}

/// The dialogs of an app: one open at a time, off its frame.
pub struct Dialogs {
    backend: Box<dyn DialogBackend>,
    open: Option<Receiver<Option<Vec<PathBuf>>>>,
}

impl std::fmt::Debug for Dialogs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Dialogs")
            .field("open", &self.is_open())
            .finish_non_exhaustive()
    }
}

impl Default for Dialogs {
    /// [`NoDialogs`].
    fn default() -> Self {
        Self::new(NoDialogs)
    }
}

/// Calls back when the dialog's thread ends, however it ends.
struct Wake<F: FnOnce()>(Option<F>);

impl<F: FnOnce()> Drop for Wake<F> {
    fn drop(&mut self) {
        if let Some(wake) = self.0.take() {
            wake();
        }
    }
}

impl Dialogs {
    /// Dialogs shown by `backend`.
    #[must_use]
    pub fn new(backend: impl DialogBackend + 'static) -> Self {
        Self {
            backend: Box::new(backend),
            open: None,
        }
    }

    /// Whether a dialog is open (or its answer was not taken yet).
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Opens a dialog and returns at once; `wake` is called from the dialog's thread when
    /// [`Dialogs::poll`] has the answer.
    ///
    /// # Errors
    /// `ATL-PLATFORM-0005` while a dialog is open, `ATL-PLATFORM-0006` when the system gives none.
    pub fn open(
        &mut self,
        request: &DialogRequest,
        wake: impl FnOnce() + Send + 'static,
    ) -> Result<()> {
        if self.is_open() {
            return Err(err!(DIALOG_BUSY));
        }
        let pick = self.backend.dialog(request)?;
        let (answer, answers) = channel();
        std::thread::Builder::new()
            .name("system dialog".to_owned())
            .spawn(move || {
                // Dropped after the sender: the answer, or its absence, is there at the wake.
                let _wake = Wake(Some(wake));
                let answer = answer;
                let _ = answer.send(pick());
            })
            .map_err(|e| err!(DIALOG_FAILED, reason = e))?;
        self.open = Some(answers);
        Ok(())
    }

    /// The answer of the open dialog, once: the paths, none when the person cancelled.
    ///
    /// # Errors
    /// `ATL-PLATFORM-0006` when the dialog ended without an answer.
    pub fn poll(&mut self) -> Option<Result<Vec<PathBuf>>> {
        let answer = match self.open.as_ref()?.try_recv() {
            Err(TryRecvError::Empty) => return None,
            Ok(picked) => Ok(picked.unwrap_or_default()),
            Err(TryRecvError::Disconnected) => {
                Err(err!(DIALOG_FAILED, reason = "it ended without an answer"))
            }
        };
        self.open = None;
        Some(answer)
    }

    /// Shows `path` selected in the system's file manager (a drive or another root: its content).
    ///
    /// # Errors
    /// `ATL-PLATFORM-0007` when nothing is at `path` or it cannot be passed on,
    /// `ATL-PLATFORM-0006` when the file manager does not start.
    pub fn show_in_folder(&mut self, path: &Path) -> Result<()> {
        let refuse = |reason: &dyn std::fmt::Display| {
            err!(SHOW_FAILED, path = path.display(), reason = reason)
        };
        let full = std::path::absolute(path).map_err(|e| refuse(&e))?;
        full.symlink_metadata().map_err(|e| refuse(&e))?;
        let text = full
            .to_str()
            .ok_or_else(|| refuse(&"the path is not Unicode text"))?;
        self.backend.launch(&ShowCommand::explorer(text)?)
    }
}

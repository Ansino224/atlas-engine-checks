//! Flushing a file to the disk before the step that relies on it (INS-9): after a power cut a file
//! that was only written may be there with its size and full of zeros.

use std::fs::File;
use std::io::Write;
use std::path::Path;

use atlas_core::Result;

use crate::sentinel::io_error;

/// Waits until `file`, at `path`, is on the disk.
///
/// # Errors
/// `ATL-INSTALL-0007`.
pub(crate) fn flush(file: &File, path: &Path) -> Result<()> {
    file.sync_all()
        .map_err(|error| io_error("write", path, &error))?;
    #[cfg(test)]
    events::note(events::Event::Flushed(path.to_path_buf()));
    Ok(())
}

/// Writes `bytes` into the file at `path`, whatever it held, and flushes it.
///
/// # Errors
/// `ATL-INSTALL-0007`.
pub(crate) fn write_flushed(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = File::create(path).map_err(|error| io_error("write", path, &error))?;
    file.write_all(bytes)
        .map_err(|error| io_error("write", path, &error))?;
    flush(&file, path)
}

/// What this thread flushed and put in place, in order, for the tests: no test can cut the power.
#[cfg(test)]
pub(crate) mod events {
    use std::cell::RefCell;
    use std::path::PathBuf;

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub(crate) enum Event {
        /// The file is on the disk.
        Flushed(PathBuf),
        /// A document with this text was renamed into place.
        Placed(PathBuf, String),
    }

    thread_local! {
        static LOG: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) };
    }

    pub(crate) fn note(event: Event) {
        LOG.with_borrow_mut(|log| log.push(event));
    }

    /// The events so far, forgotten.
    pub(crate) fn take() -> Vec<Event> {
        LOG.take()
    }
}

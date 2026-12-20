//! Atomic file writes, shared by every part of the engine that saves something.
//!
//! The bytes go to a temporary file in the **same folder** (so the final rename never crosses a
//! file system), are flushed to disk, and replace the target in one step. A cut at any point
//! leaves the old file intact or the new file complete, never a partial one, and a failed write
//! removes its temporary file. On systems where the rename itself is only durable once the
//! folder is flushed, the folder is flushed too.

use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

/// Makes the names of temporary files unique inside one process.
static TEMP_COUNTER: AtomicU32 = AtomicU32::new(0);

/// Writes `bytes` to `path` atomically.
///
/// The parent folder must exist (it is not created: creating a folder is a decision of the
/// caller, and a mistyped path should be an error).
///
/// # Errors
/// Any I/O error of creating, writing, flushing or renaming; the target is left as it was.
pub fn write_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_atomically_verified(path, bytes, |_| true)
}

/// Like [`write_atomically`], but reads the flushed temporary file back and replaces the target
/// only if `accept` approves what was read. Use it for files whose damage would be costly (a
/// save): it catches a write that went wrong before the old good file is given up.
///
/// # Errors
/// The errors of [`write_atomically`], and `InvalidData` if `accept` refuses the bytes read
/// back; in every case the target is left as it was.
pub fn write_atomically_verified(
    path: &Path,
    bytes: &[u8],
    accept: impl FnOnce(&[u8]) -> bool,
) -> io::Result<()> {
    let temporary = temporary_name(path);
    let result = write_steps(path, &temporary, bytes, accept, None);
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

/// The steps of an atomic write, in order. A crash after any of them leaves the old target or
/// the new one, never a torn one; the crash-point tests stop a write after each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Step {
    /// The temporary file exists, empty.
    Create,
    /// The bytes are being written (a crash here leaves half of them).
    Write,
    /// The data and the file are flushed to disk.
    Flush,
    /// The temporary file was read back and accepted.
    ReadBack,
    /// The temporary file replaced the target.
    Rename,
    /// The folder was flushed, so the rename survives a power cut.
    SyncFolder,
}

#[cfg(test)]
impl Step {
    /// Every step, in order.
    pub(crate) const ALL: [Self; 6] = [
        Self::Create,
        Self::Write,
        Self::Flush,
        Self::ReadBack,
        Self::Rename,
        Self::SyncFolder,
    ];
}

/// A write that stops after `crash` without cleaning up, as a crash would (tests only).
#[cfg(test)]
pub(crate) fn write_until(
    path: &Path,
    bytes: &[u8],
    accept: impl FnOnce(&[u8]) -> bool,
    crash: Option<Step>,
) -> io::Result<()> {
    write_steps(path, &temporary_name(path), bytes, accept, crash)
}

fn crashed(step: Step) -> io::Error {
    io::Error::other(format!("the write stopped after the step {step:?}"))
}

/// The write, step by step; with `crash`, it returns an error right after that step.
fn write_steps(
    path: &Path,
    temporary: &Path,
    bytes: &[u8],
    accept: impl FnOnce(&[u8]) -> bool,
    crash: Option<Step>,
) -> io::Result<()> {
    let stop = |step: Step| match crash {
        Some(at) if at == step => Err(crashed(step)),
        _ => Ok(()),
    };
    let mut file = File::create(temporary)?;
    stop(Step::Create)?;
    if crash == Some(Step::Write) {
        file.write_all(&bytes[..bytes.len() / 2])?;
        return Err(crashed(Step::Write));
    }
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    stop(Step::Flush)?;
    let read_back = fs::read(temporary)?;
    if read_back.len() != bytes.len() || !accept(&read_back) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the file written did not read back as expected",
        ));
    }
    stop(Step::ReadBack)?;
    fs::rename(temporary, path)?;
    stop(Step::Rename)?;
    sync_folder(path);
    stop(Step::SyncFolder)
}

/// A temporary name next to the target, unique for this process and call.
fn temporary_name(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map_or_else(|| "file".into(), |n| n.to_string_lossy().into_owned());
    let n = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    path.with_file_name(format!(".{name}.tmp-{}-{n}", std::process::id()))
}

/// Flushes the folder that holds `path`, so the rename survives a power cut. Where a folder
/// cannot be opened for this (Windows) the replace call of the operating system already is the
/// durable step, and a failure here never fails the write that already succeeded.
fn sync_folder(path: &Path) {
    #[cfg(unix)]
    if let Some(parent) = path.parent() {
        let folder = if parent.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent
        };
        if let Ok(handle) = File::open(folder) {
            let _ = handle.sync_all();
        }
    }
    #[cfg(not(unix))]
    let _ = path;
}

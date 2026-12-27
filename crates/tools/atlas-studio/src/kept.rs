//! A person's file is never lost to a write over it (L-studio-74): before the Studio writes one
//! of the files it keeps for a person or a project (the layouts, the preferences, the recent
//! projects, what is hidden, locked or folded, the console's filters, the run's mode, the last
//! scene, the camera), a file there that does not read in this version (damaged, or written by
//! a newer Studio) is first copied aside beside it, as `<file>.bad`, then `<file>.bad2` and on:
//! a copy kept is never written over. An empty file holds nothing and is not kept.

use std::io::Write;
use std::path::{Path, PathBuf};

use atlas_core::{err, Result};
use atlas_project::errors::PROJECT_IO;

use crate::start::recent::write_whole;

/// The copies of one file kept aside; past them the write is refused, so none is lost.
const ASIDE_MAX: u32 = 100; // fixed: a person clears them; a hundred damaged copies is a fault

/// Writes `text` over the state file `file` ([`write_whole`]) after [`keep_unread`].
///
/// # Errors
/// `ATL-PROJECT-0005` naming the file when it cannot be read, kept aside or written.
pub fn write_kept(file: &Path, text: &str, reads: impl Fn(&str) -> bool) -> Result<()> {
    keep_unread(file, reads)?;
    write_whole(file, text)
}

/// Copies `file` aside ([`aside`]) when it holds something that does not read: not text, or a
/// text `reads` refuses. Returns the copy made, if any.
///
/// # Errors
/// `ATL-PROJECT-0005` when the file cannot be read or the copy cannot be made.
pub fn keep_unread(file: &Path, reads: impl Fn(&str) -> bool) -> Result<Option<PathBuf>> {
    let bytes = match std::fs::read(file) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(failed("read", file, &e)),
    };
    if bytes.iter().all(u8::is_ascii_whitespace) || std::str::from_utf8(&bytes).is_ok_and(reads) {
        return Ok(None);
    }
    keep(file, &bytes).map(Some)
}

/// The `n`th copy of `file` kept aside: `<file>.bad`, then `<file>.bad2` and on.
#[must_use]
pub fn aside(file: &Path, n: u32) -> PathBuf {
    let mut name = file.as_os_str().to_owned();
    name.push(".bad");
    if n > 1 {
        name.push(n.to_string());
    }
    PathBuf::from(name)
}

/// Whether a text starts with the line `header` (the files of one line of header and version).
pub fn first_line(header: &str) -> impl Fn(&str) -> bool + '_ {
    move |text| text.lines().next() == Some(header)
}

/// Writes `bytes` to the first copy of `file` that is not there yet, made new so that no copy
/// is ever written over.
fn keep(file: &Path, bytes: &[u8]) -> Result<PathBuf> {
    for n in 1..=ASIDE_MAX {
        let copy = aside(file, n);
        let mut open = std::fs::OpenOptions::new();
        match open.write(true).create_new(true).open(&copy) {
            Ok(mut out) => {
                return match out.write_all(bytes) {
                    Ok(()) => Ok(copy),
                    Err(e) => {
                        drop(out);
                        let _ = std::fs::remove_file(&copy);
                        Err(failed("write", &copy, &e))
                    }
                };
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(failed("write", &copy, &e)),
        }
    }
    let full = std::io::Error::other("every place for a copy kept aside is taken");
    Err(failed("write", file, &full))
}

fn failed(action: &str, path: &Path, e: &std::io::Error) -> atlas_core::AtlasError {
    err!(
        PROJECT_IO,
        action = action,
        path = path.display(),
        reason = e
    )
}

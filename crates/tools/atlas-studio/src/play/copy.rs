//! The copy a run works on (design 1.4: stopping never changes what was edited): the content of
//! the project as it is on disk, with the open documents as the session holds them (unsaved
//! edits included) over it.
//!
//! **Why a copy of the content, not a list of what a document names:** a script may open a file
//! by a name it builds, so no list is complete. **Why not the project's own files in place (or
//! hard links to them):** a run writes where it is told, and nothing it does may reach the
//! project. What is no content stays out ([`is_content`]), and a file whose length and time are
//! those of its copy is not read again, so a Play after the first copies only what changed (a
//! native project's cargo rebuilds only after a change of its crate).
//!
//! While a run is live, a file that changes on disk is mirrored into the copy ([`mirror_file`]),
//! where the runner's live reload watches.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use atlas_cli::errors::RUN_START;
use atlas_core::{err, AtlasError, Result};

use super::copy_task::{CopyProgress, CopySource};
use super::words::say;
use super::COPY_DIR;

/// The folders at the project root that a run does not read: the tests (the export leaves them
/// out too) and cargo's output. A copy's own `target/` is kept between runs.
const NOT_CONTENT: [&str; 2] = ["target", "tests"]; // fixed: ADR 0041 and the template's folders
/// The file that marks a folder as a cache (cargo and other tools write it).
const CACHE_TAG: &str = "CACHEDIR.TAG"; // fixed: the Cache Directory Tagging Specification
/// The bytes of one block of a copied file, between looks at whether the copy was cancelled.
const CHUNK: usize = 1 << 20; // fixed: 1 MiB, few calls for a large file
/// The files copied at once, at most.
const WORKERS: usize = 4; // fixed: small files wait on the disk and the virus scanner, not the CPU; half of a common machine stays free

fn failed(e: impl std::fmt::Display) -> AtlasError {
    let why = e.to_string();
    let e = err!(
        RUN_START,
        reason = format!("cannot write the run copy: {why}")
    );
    say(&e, "reason", "run.reason.copy", &[("why", why.as_str())])
}

/// Whether the entry `name` of the folder `parent` (relative to the project, `/` between names,
/// empty for the root) is content a run may read: not a name with a dot in front (`.atlas`,
/// `.git`) and not a folder of [`NOT_CONTENT`].
fn is_content(parent: &str, name: &str) -> bool {
    !name.starts_with('.') && (!parent.is_empty() || !NOT_CONTENT.contains(&name))
}

/// `parent/name`, or `name` at the root.
fn child(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        name.to_owned()
    } else {
        format!("{parent}/{name}")
    }
}

/// Removes `path` (a file or a folder) when it exists.
fn remove(path: &Path) -> Result<()> {
    let gone = if path.is_dir() {
        fs::remove_dir_all(path)
    } else if path.exists() {
        fs::remove_file(path)
    } else {
        Ok(())
    };
    gone.map_err(failed)
}

/// Writes `bytes` at `path` unless it already holds them.
fn write_if_changed(path: &Path, bytes: &[u8]) -> Result<()> {
    if fs::read(path).is_ok_and(|old| old == bytes) {
        return Ok(());
    }
    if path.is_dir() {
        remove(path)?;
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(failed)?;
    }
    atlas_core::fs::write_atomically(path, bytes).map_err(failed)
}

/// Copies the file `from` to `to` through `block` unless `to` has its length and time, until
/// `stop`. The copy gets the time last, so one cut short is copied again; its permissions are
/// its own (a read-only file copies).
fn copy_file(from: &Path, to: &Path, block: &mut Vec<u8>, stop: &dyn Fn() -> bool) -> Result<()> {
    let stamp = |m: &fs::Metadata| m.modified().ok().map(|t| (m.len(), t));
    let source = fs::metadata(from).map_err(failed)?;
    if let Ok(old) = fs::metadata(to) {
        if old.is_file() && stamp(&source).is_some() && stamp(&old) == stamp(&source) {
            return Ok(());
        }
        if old.is_dir() {
            remove(to)?;
        }
    }
    let mut reader = File::open(from).map_err(failed)?;
    let mut file = File::create(to).map_err(failed)?;
    block.resize(CHUNK, 0);
    loop {
        if stop() {
            return Ok(());
        }
        let n = reader.read(block).map_err(failed)?;
        if n == 0 {
            break;
        }
        file.write_all(&block[..n]).map_err(failed)?;
    }
    if let Some((_, time)) = stamp(&source) {
        file.set_modified(time).map_err(failed)?;
    }
    Ok(())
}

/// The entries of a folder: the name and the kind. A name that is not text is no project path.
fn entries(dir: &Path) -> Result<Vec<(String, fs::FileType)>> {
    let mut out = Vec::new();
    for entry in fs::read_dir(dir).map_err(failed)? {
        let entry = entry.map_err(failed)?;
        if let Ok(name) = entry.file_name().into_string() {
            out.push((name, entry.file_type().map_err(failed)?));
        }
    }
    Ok(out)
}

/// Makes the copy's folder `at` ready for the content of the project's, the documents apart, and
/// adds the files to copy to `files`. What the copy has and the project does not goes, except
/// what is never content (the run's own state, cargo's output). Links are not followed (the
/// project's own listing leaves them out).
fn mirror(
    root: &Path,
    copy: &Path,
    at: &str,
    (documents, progress): (&BTreeMap<String, String>, &CopyProgress),
    files: &mut Vec<(PathBuf, PathBuf)>,
) -> Result<()> {
    if progress.cancelled() {
        return Ok(());
    }
    let (from, to) = (root.join(at), copy.join(at));
    fs::create_dir_all(&to).map_err(failed)?;
    let mut wanted = entries(&from)?;
    wanted.retain(|(name, kind)| {
        is_content(at, name)
            && !kind.is_symlink()
            && !(kind.is_dir() && from.join(name).join(CACHE_TAG).is_file())
    });
    for (name, _) in entries(&to)? {
        let path = child(at, &name);
        let holds = |d: &String| *d == path || d.starts_with(&format!("{path}/"));
        let keep = wanted.iter().any(|(w, _)| *w == name) || documents.keys().any(holds);
        if is_content(at, &name) && !keep {
            remove(&to.join(&name))?;
        }
    }
    for (name, kind) in wanted {
        let path = child(at, &name);
        if kind.is_dir() {
            if to.join(&name).is_file() {
                remove(&to.join(&name))?;
            }
            mirror(root, copy, &path, (documents, progress), files)?;
        } else if !documents.contains_key(path.as_str()) {
            files.push((from.join(&name), to.join(&name)));
        }
    }
    Ok(())
}

/// Copies `files` ([`WORKERS`] at once, at most) until one fails or the copy is cancelled; the
/// error is that of the first file in the order that failed.
pub(super) fn copy_files(files: &[(PathBuf, PathBuf)], progress: &CopyProgress) -> Result<()> {
    let next = AtomicUsize::new(0);
    let failure: Mutex<Option<(usize, AtlasError)>> = Mutex::new(None);
    let lock = || failure.lock().unwrap_or_else(PoisonError::into_inner);
    let work = || {
        let mut block = Vec::new();
        loop {
            let i = next.fetch_add(1, Ordering::Relaxed);
            let Some((from, to)) = files.get(i) else {
                return;
            };
            if progress.cancelled() || lock().is_some() {
                return;
            }
            match copy_file(from, to, &mut block, &|| progress.cancelled()) {
                Ok(()) => progress.one_done(),
                Err(e) => {
                    let mut first = lock();
                    if first.as_ref().is_none_or(|(at, _)| i < *at) {
                        *first = Some((i, e));
                    }
                }
            }
        }
    };
    let workers = std::thread::available_parallelism().map_or(1, usize::from);
    let workers = workers.min(WORKERS).min(files.len());
    std::thread::scope(|scope| {
        for _ in 1..workers {
            scope.spawn(work);
        }
        work();
    });
    let first = lock().take();
    first.map_or(Ok(()), |(_, e)| Err(e))
}

/// Writes the copy a run works on under `<root>/.atlas/play` and returns that folder: the
/// project's content on disk with the documents over it. `None` when `progress` was cancelled.
///
/// # Errors
/// `ATL-RUN-0001` when the project cannot be read or the copy cannot be written.
pub fn copy_project(source: &CopySource, progress: &CopyProgress) -> Result<Option<PathBuf>> {
    let dir = source.root.join(COPY_DIR);
    let mut files = Vec::new();
    let shared = (&source.documents, progress);
    mirror(&source.root, &dir, "", shared, &mut files)?;
    progress.files(files.len());
    copy_files(&files, progress)?;
    if progress.cancelled() {
        return Ok(None);
    }
    for (path, text) in &source.documents {
        write_if_changed(&dir.join(path), text.as_bytes())?;
    }
    Ok(Some(dir))
}

/// Mirrors one file of the project that changed on disk (`path` with `/`) into the copy of a
/// live run: copied, or removed when it is gone. A file that is no content is left out.
///
/// # Errors
/// `ATL-RUN-0001` when the copy cannot be written.
pub fn mirror_file(root: &Path, path: &str) -> Result<()> {
    let mut parent = String::new();
    for name in path.split('/') {
        if !is_content(&parent, name) || root.join(&parent).join(CACHE_TAG).is_file() {
            return Ok(());
        }
        parent = child(&parent, name);
    }
    let (from, to) = (root.join(path), root.join(COPY_DIR).join(path));
    if !from.is_file() {
        return remove(&to);
    }
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent).map_err(failed)?;
    }
    copy_file(&from, &to, &mut Vec::new(), &|| false)
}

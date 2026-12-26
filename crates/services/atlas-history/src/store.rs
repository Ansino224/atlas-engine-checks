//! Content-addressed object store with atomic writes.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use atlas_core::{err, AtlasError, Result};

use crate::errors::{HASH_MISMATCH, IO, OBJECT_MISSING, OBJECT_TOO_LARGE};
use crate::hash::Hash;

/// Default maximum size per object if none is given (1 GiB).
// tunable: history.max_object_bytes (planned)
const DEFAULT_MAX_OBJECT_SIZE: u64 = 1 << 30;

/// I/O error with the path, as a coded error.
pub(crate) fn io_error(path: &Path, error: &std::io::Error) -> AtlasError {
    err!(IO, path = path.display(), reason = error)
}

/// Writes a file atomically (see [`atlas_core::fs::write_atomically`]): a cut midway leaves
/// either the previous file intact or the new one complete, never a partial one. The folder is
/// created if it is missing.
pub(crate) fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|e| io_error(parent, &e))?;
    atlas_core::fs::write_atomically(path, bytes).map_err(|e| io_error(path, &e))
}

/// Does `work` for every item on up to `threads` threads (the caller's is one of them) and
/// returns the results in the order of the items, so the number of threads changes only the
/// time. An error stops the work that is left; the one returned is that of the first item that
/// failed, as one thread would give.
pub(crate) fn in_parallel<T: Sync, R: Send>(
    items: &[T],
    threads: usize,
    work: impl Fn(&T) -> Result<R> + Sync,
) -> Result<Vec<R>> {
    let next = AtomicUsize::new(0);
    let worker = || {
        let mut done = Vec::new();
        loop {
            let index = next.fetch_add(1, Ordering::Relaxed);
            let Some(item) = items.get(index) else {
                return done;
            };
            let result = work(item);
            if result.is_err() {
                // Every item before this one was already taken, so the first error is found.
                next.store(items.len(), Ordering::Relaxed);
            }
            done.push((index, result));
        }
    };
    let mut done = std::thread::scope(|scope| {
        // A thread the system refuses is one helper less, never a failed save.
        let others: Vec<_> = (1..threads.min(items.len()))
            .map_while(|_| {
                let builder = std::thread::Builder::new();
                builder.spawn_scoped(scope, worker).ok()
            })
            .collect();
        let mut done = worker();
        for other in others {
            match other.join() {
                Ok(part) => done.extend(part),
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
        done
    });
    done.sort_unstable_by_key(|(index, _)| *index);
    done.into_iter().map(|(_, result)| result).collect()
}

/// Object store: each content is stored once, with its hash as the name.
#[derive(Clone, Debug)]
pub struct Store {
    root: PathBuf,
    max_object_size: u64,
}

impl Store {
    /// Opens (or creates) a store in that folder.
    ///
    /// # Errors
    /// `ATL-HIST-0006` if the folder cannot be created.
    pub fn open(root: impl Into<PathBuf>) -> Result<Self> {
        let root = root.into();
        let objects = root.join("objects");
        fs::create_dir_all(&objects).map_err(|e| io_error(&objects, &e))?;
        Ok(Self {
            root,
            max_object_size: DEFAULT_MAX_OBJECT_SIZE,
        })
    }

    /// Changes the maximum size of an object.
    #[must_use]
    pub fn with_max_object_size(mut self, limit: u64) -> Self {
        self.max_object_size = limit;
        self
    }

    /// Returns the store folder.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Returns the maximum size of an object.
    pub(crate) fn max_object_size(&self) -> u64 {
        self.max_object_size
    }

    fn object_path(&self, hash: &Hash) -> PathBuf {
        let hex = hash.to_string();
        self.root.join("objects").join(&hex[..2]).join(&hex[2..])
    }

    /// Returns whether the object is in the store.
    #[must_use]
    pub fn contains(&self, hash: &Hash) -> bool {
        self.object_path(hash).is_file()
    }

    /// Returns whether the object is in the store with that size: a cut may leave an object with
    /// its name and without its bytes.
    fn is_whole(&self, hash: &Hash, size: u64) -> bool {
        fs::metadata(self.object_path(hash)).is_ok_and(|m| m.is_file() && m.len() == size)
    }

    /// Returns the size of every object in the folders that would hold the `wanted` ones, so the
    /// caller learns which of those are stored: listing at most 256 folders costs far less than
    /// asking the system about each object. A folder that cannot be listed counts as empty.
    pub(crate) fn sizes(&self, wanted: &[Hash], threads: usize) -> BTreeMap<Hash, u64> {
        let folders: BTreeSet<u8> = wanted.iter().map(|hash| hash.as_bytes()[0]).collect();
        let folders: Vec<u8> = folders.into_iter().collect();
        in_parallel(&folders, threads, |folder| Ok(self.folder_sizes(*folder)))
            .unwrap_or_default()
            .into_iter()
            .flatten()
            .collect()
    }

    fn folder_sizes(&self, folder: u8) -> Vec<(Hash, u64)> {
        let head = format!("{folder:02x}");
        let Ok(entries) = fs::read_dir(self.root.join("objects").join(&head)) else {
            return Vec::new();
        };
        let object = |entry: fs::DirEntry| {
            let hash = Hash::from_hex(&format!("{head}{}", entry.file_name().to_str()?))?;
            let metadata = entry.metadata().ok().filter(fs::Metadata::is_file)?;
            Some((hash, metadata.len()))
        };
        entries.flatten().filter_map(object).collect()
    }

    /// Returns the hashes of all stored objects (temporary and foreign files are ignored).
    pub(crate) fn hashes(&self) -> Result<Vec<Hash>> {
        let objects = self.root.join("objects");
        let mut out = Vec::new();
        for prefix in fs::read_dir(&objects).map_err(|e| io_error(&objects, &e))? {
            let prefix = prefix.map_err(|e| io_error(&objects, &e))?.path();
            let Some(head) = prefix
                .file_name()
                .and_then(|n| n.to_str())
                .map(str::to_owned)
            else {
                continue;
            };
            let Ok(entries) = fs::read_dir(&prefix) else {
                continue;
            };
            for entry in entries.flatten() {
                let name = entry.file_name();
                if let Some(hash) = name
                    .to_str()
                    .and_then(|tail| Hash::from_hex(&format!("{head}{tail}")))
                {
                    out.push(hash);
                }
            }
        }
        Ok(out)
    }

    /// Deletes an object (does not fail if it was already gone).
    pub(crate) fn remove(&self, hash: &Hash) -> Result<()> {
        let path = self.object_path(hash);
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(io_error(&path, &e)),
        }
    }

    /// Stores a content and returns its hash; if it was already there, writes nothing.
    ///
    /// # Errors
    /// `ATL-HIST-0004` if it exceeds the limit, `ATL-HIST-0006` if the disk fails.
    pub fn put(&self, bytes: &[u8]) -> Result<Hash> {
        let size = bytes.len() as u64;
        if size > self.max_object_size {
            return Err(err!(
                OBJECT_TOO_LARGE,
                size = size,
                limit = self.max_object_size
            ));
        }
        let hash = Hash::of(bytes);
        if !self.is_whole(&hash, size) {
            let written = atomic_write(&self.object_path(&hash), bytes);
            // Another thread or program may have stored the same content at the same time.
            if !self.is_whole(&hash, size) {
                written?;
            }
        }
        Ok(hash)
    }

    /// [`Store::put`], and an object that is there but is not whole is written again.
    ///
    /// # Errors
    /// As [`Store::put`].
    pub fn put_whole(&self, bytes: &[u8]) -> Result<Hash> {
        let hash = self.put(bytes)?;
        if self.get(&hash).is_err() {
            atomic_write(&self.object_path(&hash), bytes)?;
        }
        Ok(hash)
    }

    /// Reads an object and **checks that its content matches its hash**.
    ///
    /// # Errors
    /// `ATL-HIST-0001` if missing, `ATL-HIST-0002` if damaged, `ATL-HIST-0004` if it exceeds the
    /// limit.
    pub fn get(&self, hash: &Hash) -> Result<Vec<u8>> {
        let path = self.object_path(hash);
        let metadata = match fs::metadata(&path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(err!(OBJECT_MISSING, hash = hash));
            }
            Err(e) => return Err(io_error(&path, &e)),
        };
        if metadata.len() > self.max_object_size {
            return Err(err!(
                OBJECT_TOO_LARGE,
                size = metadata.len(),
                limit = self.max_object_size
            ));
        }
        let bytes = fs::read(&path).map_err(|e| io_error(&path, &e))?;
        let actual = Hash::of(&bytes);
        if actual != *hash {
            return Err(err!(HASH_MISMATCH, hash = hash, actual = actual));
        }
        Ok(bytes)
    }
}

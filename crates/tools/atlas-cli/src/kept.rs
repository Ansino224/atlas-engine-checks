//! Entries kept between the runs of a project: an [`ActionCache`] in one folder of the project's
//! cache outside the project (build-system design, section 6.1), beside the folders of its
//! profiles, so a folder run and an export share it and no other project sees it. `atlas clean`
//! empties it with the rest. The cooked sounds and the composed shaders are kept so.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use atlas_history::Hash;
use atlas_project::project_cache;

use crate::actions::ActionCache;

/// The version of the tasks: of the layout only, since a key says the version of what it is for.
const TASK_VERSION: u32 = 1; // fixed: raised when an entry is another thing under the same key

/// The entries of one task kept in a folder. The folder is made with the first one; the table is
/// read for each, so a run and an export of one project at the same time see each other's (one
/// of two writes at the same moment may be lost, and its entry is made again).
#[derive(Debug)]
pub(crate) struct Kept {
    folder: PathBuf,
    task: &'static str,
    /// One write at a time in this process.
    writes: Mutex<()>,
}

impl Kept {
    /// The entries of `task` in `folder`.
    pub(crate) fn new(folder: &Path, task: &'static str) -> Self {
        Self {
            folder: folder.to_path_buf(),
            task,
            writes: Mutex::new(()),
        }
    }

    /// The entries of `task` of the project named `name` in `dir`, in the folder `kind` of its
    /// cache under `cache_base`.
    pub(crate) fn of(
        (name, dir): (&str, &Path),
        cache_base: &Path,
        (kind, task): (&str, &'static str),
    ) -> Self {
        let root = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        Self::new(&project_cache(cache_base, name, &root).join(kind), task)
    }

    pub(crate) fn folder(&self) -> &Path {
        &self.folder
    }

    /// The entry of `key`, which is all that it is made from.
    pub(crate) fn get(&self, key: &str) -> Option<Vec<u8>> {
        if !self.folder.is_dir() {
            return None;
        }
        // The key is the content, so no file is recorded to look at again.
        let cache = ActionCache::open(&self.folder).ok()?;
        cache.lookup(&self.action(key), &|_| None)
    }

    /// Keeps `entry` for `key`; with `most` of them there already, in their place.
    pub(crate) fn put(&self, key: &str, entry: &[u8], most: usize) {
        let _one = self.writes.lock().unwrap_or_else(PoisonError::into_inner);
        let open = || ActionCache::open(&self.folder).ok();
        let Some(mut cache) = open() else {
            return;
        };
        if cache.len() >= most {
            // Nothing says which are of use: what is, is made and kept again.
            let _ = std::fs::remove_dir_all(&self.folder);
            let Some(empty) = open() else {
                return;
            };
            cache = empty;
        }
        let action = self.action(key);
        if cache.record(action, &BTreeMap::new(), entry).is_ok() {
            // A table that is not written means the entry is made again.
            let _ = cache.save();
        }
    }

    fn action(&self, key: &str) -> Hash {
        ActionCache::key(self.task, TASK_VERSION, key)
    }
}

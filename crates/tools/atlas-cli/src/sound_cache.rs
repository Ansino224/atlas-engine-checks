//! The cooked sounds of a project on disk (L-import-15): an [`ActionCache`] in the folder `sounds`
//! of the project's cache outside the project (build-system design, section 6.1), beside the
//! folders of its profiles, so a folder run and an export of any profile share it. `atlas clean`
//! empties it with the rest.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use atlas_history::Hash;
use atlas_import::SoundCache;
use atlas_project::project_cache;

use crate::actions::ActionCache;
use crate::export::read_manifest;

/// The task of the cooked sounds. Their own key says what they are made of and in which version.
const TASK: &str = "atlas.sound"; // fixed: the name of the task
/// The version of [`TASK`].
const TASK_VERSION: u32 = 1; // fixed: of the layout only
/// The folder of the cooked sounds under a project's cache.
const FOLDER: &str = "sounds"; // fixed: not the name of a build profile

/// The cooked sounds kept in a folder. The folder is made with the first one; the table is read
/// for each, so a run and an export of one project at the same time see each other's (one of two
/// writes at the same moment may be lost, and its sound is cooked again).
#[derive(Debug)]
pub struct ActionSounds {
    folder: PathBuf,
    /// One write at a time in this process.
    writes: Mutex<()>,
}

impl ActionSounds {
    /// The cooked sounds in `folder`.
    #[must_use]
    pub fn new(folder: &Path) -> Self {
        Self {
            folder: folder.to_path_buf(),
            writes: Mutex::new(()),
        }
    }

    /// The cooked sounds of the project named `name` in `dir`, under `cache_base`.
    #[must_use]
    pub fn of(name: &str, dir: &Path, cache_base: &Path) -> Self {
        let root = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        Self::new(&project_cache(cache_base, name, &root).join(FOLDER))
    }

    /// The folder.
    #[must_use]
    pub fn folder(&self) -> &Path {
        &self.folder
    }
}

/// The action key of the sound `key`.
fn action(key: &Hash) -> Hash {
    ActionCache::key(TASK, TASK_VERSION, &key.to_string())
}

impl SoundCache for ActionSounds {
    fn get(&self, key: &Hash) -> Option<Vec<u8>> {
        if !self.folder.is_dir() {
            return None;
        }
        // The key is the content, so no file is recorded to look at again.
        let cache = ActionCache::open(&self.folder).ok()?;
        cache.lookup(&action(key), &|_| None)
    }

    fn put(&self, key: &Hash, entry: &[u8]) {
        let _one = self.writes.lock().unwrap_or_else(PoisonError::into_inner);
        let Ok(mut cache) = ActionCache::open(&self.folder) else {
            return;
        };
        if cache.record(action(key), &BTreeMap::new(), entry).is_ok() {
            // A table that is not written means the sound is cooked again.
            let _ = cache.save();
        }
    }
}

/// The cooked sounds of the project in `dir` under `cache_base`; `None` when it has no manifest
/// that reads.
#[must_use]
pub fn sound_cache(dir: &Path, cache_base: &Path) -> Option<ActionSounds> {
    let manifest = read_manifest(dir).ok()?;
    Some(ActionSounds::of(&manifest.name, dir, cache_base))
}

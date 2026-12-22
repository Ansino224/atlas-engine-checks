//! The cooked sounds of a project on disk (L-import-15): the folder `sounds` of the project's
//! cache ([`Kept`]), shared by a folder run and an export of any profile.

use std::path::Path;

use atlas_history::Hash;
use atlas_import::SoundCache;

use crate::export::read_manifest;
use crate::kept::Kept;

/// The task of the cooked sounds. Their own key says what they are made of and in which version.
const TASK: &str = "atlas.sound"; // fixed: the name of the task
/// The folder of the cooked sounds under a project's cache.
const FOLDER: &str = "sounds"; // fixed: not the name of a build profile

/// The cooked sounds kept in a folder, which is made with the first one.
#[derive(Debug)]
pub struct ActionSounds(Kept);

impl ActionSounds {
    /// The cooked sounds in `folder`.
    #[must_use]
    pub fn new(folder: &Path) -> Self {
        Self(Kept::new(folder, TASK))
    }

    /// The cooked sounds of the project named `name` in `dir`, under `cache_base`.
    #[must_use]
    pub fn of(name: &str, dir: &Path, cache_base: &Path) -> Self {
        Self(Kept::of((name, dir), cache_base, (FOLDER, TASK)))
    }

    /// The folder.
    #[must_use]
    pub fn folder(&self) -> &Path {
        self.0.folder()
    }
}

impl SoundCache for ActionSounds {
    fn get(&self, key: &Hash) -> Option<Vec<u8>> {
        self.0.get(&key.to_string())
    }

    fn put(&self, key: &Hash, entry: &[u8]) {
        self.0.put(&key.to_string(), entry, usize::MAX);
    }
}

/// The cooked sounds of the project in `dir` under `cache_base`; `None` when it has no manifest
/// that reads.
#[must_use]
pub fn sound_cache(dir: &Path, cache_base: &Path) -> Option<ActionSounds> {
    let manifest = read_manifest(dir).ok()?;
    Some(ActionSounds::of(&manifest.name, dir, cache_base))
}

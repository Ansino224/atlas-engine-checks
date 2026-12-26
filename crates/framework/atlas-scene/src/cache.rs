//! A cache for flattening: the same scene against the same prefabs is flattened once.

use atlas_core::{AtlasError, Result};

use crate::flatten::{flatten, Flat, FlattenLimits, PrefabLibrary};
use crate::prefab::Prefab;

/// The inputs of the last successful flatten and its result.
struct Entry {
    root: Prefab,
    library: PrefabLibrary,
    limits: FlattenLimits,
    flat: Flat,
}

/// Remembers the last flatten. The inputs are compared by value, so any change to the scene, to
/// a prefab it names (or to any prefab of the library) or to the limits flattens again; there is
/// no key to go stale.
#[derive(Default)]
pub struct FlattenCache {
    entry: Option<Entry>,
    hits: u64,
    misses: u64,
}

impl FlattenCache {
    /// An empty cache.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Times the previous result was reused.
    #[must_use]
    pub fn hits(&self) -> u64 {
        self.hits
    }

    /// Times the inputs were flattened.
    #[must_use]
    pub fn misses(&self) -> u64 {
        self.misses
    }

    /// The flat table of `root`: the previous result if the inputs are equal to those that made
    /// it, a fresh [`flatten`] otherwise. A failed flatten leaves the cache as it was.
    ///
    /// # Errors
    /// The errors of [`flatten`].
    pub fn flatten(
        &mut self,
        root: &Prefab,
        library: &PrefabLibrary,
        limits: &FlattenLimits,
    ) -> Result<&Flat> {
        let fresh = self
            .entry
            .as_ref()
            .is_some_and(|e| e.limits == *limits && e.root == *root && e.library == *library);
        if fresh {
            self.hits += 1;
        } else {
            self.misses += 1;
            let flat = flatten(root, library, limits)?;
            self.entry = Some(Entry {
                root: root.clone(),
                library: library.clone(),
                limits: *limits,
                flat,
            });
        }
        self.entry
            .as_ref()
            .map(|e| &e.flat)
            .ok_or_else(|| AtlasError::Internal("the flatten cache lost its entry".into()))
    }
}

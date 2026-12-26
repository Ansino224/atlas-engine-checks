//! The composed shaders of a project on disk (SH-6): the folder `shaders` of the project's cache
//! ([`Kept`]). An entry is found by everything it was made from, and each project has a folder of
//! its own, so two projects never share one, not even of the same shader.

use std::path::Path;

use atlas_render::ShaderCache;

use crate::export::read_manifest;
use crate::kept::Kept;

/// The task of the composed shaders.
const TASK: &str = "atlas.shader"; // fixed: the name of the task
/// Their folder under a project's cache.
const FOLDER: &str = "shaders"; // fixed: not the name of a build profile
/// The most kept: a shader being written leaves one for each text it had.
const MOST: usize = 1024; // fixed: past the variant budgets of many types

/// The composed shaders kept in a folder, which is made with the first one.
#[derive(Debug)]
pub struct ActionShaders {
    kept: Kept,
    most: usize,
}

impl ActionShaders {
    /// The composed shaders in `folder`.
    #[must_use]
    pub fn new(folder: &Path) -> Self {
        Self {
            kept: Kept::new(folder, TASK),
            most: MOST,
        }
    }

    /// The folder.
    #[must_use]
    pub fn folder(&self) -> &Path {
        self.kept.folder()
    }

    /// The same with at most `most` shaders.
    #[cfg(test)]
    pub(crate) fn at_most(self, most: usize) -> Self {
        Self { most, ..self }
    }
}

impl ShaderCache for ActionShaders {
    fn get(&self, made_of: &str) -> Option<String> {
        String::from_utf8(self.kept.get(made_of)?).ok()
    }

    fn put(&self, made_of: &str, text: &str) {
        self.kept.put(made_of, text.as_bytes(), self.most);
    }
}

/// The composed shaders of the project in `dir` under `cache_base`; `None` when it has no
/// manifest that reads.
#[must_use]
pub fn shader_cache(dir: &Path, cache_base: &Path) -> Option<ActionShaders> {
    let manifest = read_manifest(dir).ok()?;
    Some(ActionShaders {
        kept: Kept::of((manifest.name.as_str(), dir), cache_base, (FOLDER, TASK)),
        most: MOST,
    })
}

//! The files a `Mesh` component names, read into the viewport by the loader of
//! `atlas-scene-render` (the one the runtime uses), reporting with the Studio's own codes
//! (`ATL-STUDIO-0006`, `0007`: their fix says the viewport shows a marker).

use std::ops::{Deref, DerefMut};

use atlas_core::AtlasError;
use atlas_scene_render::LoadCodes;

pub use atlas_scene_render::Models;

use crate::errors::{MODEL_LOAD, WRONG_FILE_KIND};

/// The codes of the viewport's loader.
pub const CODES: LoadCodes = LoadCodes {
    model_load: MODEL_LOAD,
    wrong_kind: WRONG_FILE_KIND,
};

/// The engine's model loader with the Studio's codes.
#[derive(Clone, Debug)]
pub struct ModelLoader(atlas_scene_render::ModelLoader);

impl Default for ModelLoader {
    fn default() -> Self {
        Self(atlas_scene_render::ModelLoader::with_codes(CODES))
    }
}

impl Deref for ModelLoader {
    type Target = atlas_scene_render::ModelLoader;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for ModelLoader {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

/// `ATL-STUDIO-0006`: `entity` cannot show the model at `path` because of `reason` (the first
/// hint names a missing file the model refers to, see `atlas_scene_render::loader::model_load`).
#[must_use]
pub fn model_load(entity: &str, path: &str, reason: &AtlasError) -> AtlasError {
    atlas_scene_render::loader::model_load(&CODES, entity, path, reason)
}

/// `ATL-STUDIO-0007`: the file at `path` is `found`, the component asked for `wanted`.
#[must_use]
pub fn wrong_kind(path: &str, found: &str, wanted: &str) -> AtlasError {
    atlas_scene_render::loader::wrong_kind(&CODES, path, found, wanted)
}

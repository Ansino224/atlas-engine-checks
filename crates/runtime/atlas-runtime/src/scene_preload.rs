//! The preloads of a run (BL-2, L-runtime-72): `preload` asks for the files of a prefab before
//! its first spawn, and a file of it that fails is a coded warning when it settles, once, as the
//! file of an entity is.

use atlas_scene_render::Status;

use super::SceneMeshes;

impl SceneMeshes {
    /// Starts loading the files of the prefab `prefab` (on the worker when the run loads in the
    /// background, else in place). Answers nothing; `Err` with the line of a prefab the library
    /// does not have.
    pub(crate) fn preload(&mut self, prefab: &str) -> std::result::Result<(), String> {
        let Some(files) = self.prefabs.get(prefab) else {
            let error = atlas_core::AtlasError::coded(atlas_core::Diagnostic::new(
                &atlas_scene::errors::UNKNOWN_PREFAB,
                &[
                    ("instance", "preload".to_owned()),
                    ("host", "the run".to_owned()),
                    ("prefab", prefab.to_owned()),
                ],
            ));
            return Err(format!("atlas run: warning: {error}"));
        };
        for (path, kind) in files {
            let (loader, library) = (&mut self.loader, &mut self.library);
            self.loads.request(loader, library, path, *kind);
            self.loads.keep(path);
            self.preloaded.insert(path.clone());
        }
        Ok(())
    }

    /// The warning lines of the preloaded files that settled failed since the last call (each
    /// file once; an entity that uses one later is not told again).
    pub(crate) fn preload_warnings(&mut self) -> Vec<String> {
        let settled: Vec<String> = (self.preloaded.iter())
            .filter(|path| !self.loads.is_waiting(path))
            .cloned()
            .collect();
        let mut lines = Vec::new();
        for path in settled {
            self.preloaded.remove(&path);
            if let Status::Failed(Some(error)) = self.loads.status(&path) {
                lines.push(format!("atlas run: warning: {error}"));
            }
        }
        lines
    }
}

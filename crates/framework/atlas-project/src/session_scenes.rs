//! The scenes a session holds: open, close, the external-edit check and the text-level undo.

use atlas_core::{err, Result};

use crate::errors::{BAD_SCENE, SCENE_NOT_OPEN, UNSAVED_SCENE};
use crate::manifest::valid_path;
use crate::scene::SceneDoc;
use crate::session::{io_error, Session};

/// Most scenes open in one session.
const MAX_OPEN_SCENES: usize = 64; // fixed: bounds the memory a client can make the session hold

impl Session {
    /// Opens the scene at `path` (relative to the project, `/`-separated, ending in `.atl`), or
    /// returns it when it is open already. The text is kept byte for byte.
    ///
    /// # Errors
    /// `ATL-PROJECT-0011` for a bad path or a scene that does not read as a scene,
    /// `ATL-PROJECT-0005` if the file cannot be read, the reader's errors for bad syntax.
    pub fn open_scene(&mut self, path: &str) -> Result<&SceneDoc> {
        if !self.scenes.contains_key(path) {
            if !valid_path(path) {
                return Err(err!(
                    BAD_SCENE,
                    scene = path,
                    reason = "a scene path is relative to the project, uses / and ends in .atl"
                ));
            }
            if self.scenes.len() >= MAX_OPEN_SCENES {
                return Err(err!(
                    BAD_SCENE,
                    scene = path,
                    reason = format!("{MAX_OPEN_SCENES} scenes are open already")
                ));
            }
            let file = self.root.join(path);
            let bytes = std::fs::read(&file).map_err(|e| io_error("read", &file, &e))?;
            let doc = SceneDoc::read(&self.root, path, &bytes, &self.limits)?;
            self.scenes.insert(path.to_owned(), doc);
        }
        self.scenes
            .get(path)
            .ok_or_else(|| err!(SCENE_NOT_OPEN, scene = path))
    }

    /// The open scene at `path`.
    #[must_use]
    pub fn scene(&self, path: &str) -> Option<&SceneDoc> {
        self.scenes.get(path)
    }

    /// The paths of the open scenes.
    pub fn open_scenes(&self) -> impl Iterator<Item = &str> {
        self.scenes.keys().map(String::as_str)
    }

    /// Closes a scene. Unsaved changes need `discard`.
    ///
    /// # Errors
    /// `ATL-PROJECT-0010` if it is not open, `ATL-PROJECT-0016` for unsaved changes.
    pub fn close_scene(&mut self, path: &str, discard: bool) -> Result<()> {
        let doc = self
            .scenes
            .get(path)
            .ok_or_else(|| err!(SCENE_NOT_OPEN, scene = path))?;
        if doc.is_dirty() && !discard {
            return Err(err!(UNSAVED_SCENE, scene = path));
        }
        self.scenes.remove(path);
        Ok(())
    }

    /// Keeps only the newest `keep` change records of each open scene.
    pub fn set_log_limit(&mut self, keep: usize) {
        for doc in self.scenes.values_mut() {
            doc.set_log_limit(keep);
        }
    }

    /// The open scene at `path`, after checking that its file was not changed outside.
    ///
    /// # Errors
    /// `ATL-PROJECT-0010` if it is not open, `ATL-PROJECT-0009` for an outside change.
    pub(crate) fn scene_checked(&mut self, path: &str) -> Result<&mut SceneDoc> {
        let root = self.root.clone();
        let doc = self
            .scenes
            .get_mut(path)
            .ok_or_else(|| err!(SCENE_NOT_OPEN, scene = path))?;
        doc.check_disk(&root)?;
        Ok(doc)
    }
}

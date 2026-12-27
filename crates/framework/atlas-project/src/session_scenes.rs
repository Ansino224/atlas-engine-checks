//! The scenes a session holds: open, close, the external-edit check and the text-level undo.

use atlas_core::{err, Result};

use crate::errors::{BAD_SCENE, FILE_NOT_FOUND, SCENE_NOT_OPEN, UNSAVED_SCENE};
use crate::manifest::{valid_path, PATH_RULE};
use crate::scene::SceneDoc;
use crate::session::{io_error, Session};

/// Most scenes open in one session.
pub(crate) const MAX_OPEN_SCENES: usize = 64; // fixed: bounds the memory a client can make the session hold
/// The text of a new, empty scene.
const EMPTY_SCENE: &str = "//! atlas scene 1\n{ entities: [] }\n"; // fixed: the scene format, version 1

/// The refusal of a scene path [`valid_path`] does not take (L-project-19).
fn bad_path(path: &str) -> atlas_core::AtlasError {
    err!(
        BAD_SCENE,
        scene = path,
        reason = format!(
            "a scene path is relative to the project, uses / and ends in .atl, with {PATH_RULE}"
        )
    )
}

impl Session {
    /// Opens the scene at `path` (relative to the project, `/`-separated, ending in `.atl`), or
    /// returns it when it is open already. The text is kept byte for byte.
    ///
    /// # Errors
    /// `ATL-PROJECT-0011` for a bad path or a scene that does not read as a scene,
    /// `ATL-PROJECT-0035` naming `path` when there is no such file, `ATL-PROJECT-0005` if the
    /// file cannot be read, the reader's errors for bad syntax.
    pub fn open_scene(&mut self, path: &str) -> Result<&SceneDoc> {
        if !self.scenes.contains_key(path) {
            if !valid_path(path) {
                return Err(bad_path(path));
            }
            if self.scenes.len() >= MAX_OPEN_SCENES {
                return Err(err!(
                    BAD_SCENE,
                    scene = path,
                    reason = format!("{MAX_OPEN_SCENES} scenes are open already")
                ));
            }
            let file = self.root.join(path);
            let bytes = std::fs::read(&file).map_err(|e| match e.kind() {
                std::io::ErrorKind::NotFound => err!(FILE_NOT_FOUND, path = path),
                _ => io_error("read", &file, &e),
            })?;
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

    /// Takes the file of the open scene at `path`, as it is on disk now, as the base the next
    /// save checks, and keeps the session's text (Keep mine after a change made outside,
    /// L-studio-25): the next save writes the session's text over that file, and a change made
    /// outside after this is caught again (`ATL-PROJECT-0009`). The text, its revision and its
    /// undo history do not change.
    ///
    /// # Errors
    /// `ATL-PROJECT-0010` if it is not open, `ATL-PROJECT-0035` when its file is gone,
    /// `ATL-PROJECT-0005` if the file cannot be read; nothing changes.
    pub fn rebase_scene(&mut self, path: &str) -> Result<()> {
        let file = self.root.join(path);
        let doc = self
            .scenes
            .get_mut(path)
            .ok_or_else(|| err!(SCENE_NOT_OPEN, scene = path))?;
        let bytes = std::fs::read(&file).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => err!(FILE_NOT_FOUND, path = path),
            _ => io_error("read", &file, &e),
        })?;
        doc.rebase(&file, &bytes);
        Ok(())
    }

    /// Writes a new scene file at `path` (as [`Session::open_scene`] takes it): the text the
    /// session holds of the open scene `from`, unsaved work included, else an empty scene. Its
    /// folders are made; a file already there is never written over. Nothing opens or closes,
    /// and `from` stays as it is (Save Scene As and New Scene, SE-8).
    ///
    /// # Errors
    /// `ATL-PROJECT-0011` for a bad path or a file already there, `ATL-PROJECT-0010` when `from`
    /// is not open, `ATL-PROJECT-0005` if it cannot be written (nothing is left behind).
    pub fn write_scene_as(&self, path: &str, from: Option<&str>) -> Result<()> {
        if !valid_path(path) {
            return Err(bad_path(path));
        }
        let text = match from {
            Some(from) => self
                .scenes
                .get(from)
                .ok_or_else(|| err!(SCENE_NOT_OPEN, scene = from))?
                .text(),
            None => EMPTY_SCENE,
        };
        let file = self.root.join(path);
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir).map_err(|e| io_error("create", dir, &e))?;
        }
        let mut out = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&file)
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::AlreadyExists => err!(
                    BAD_SCENE,
                    scene = path,
                    reason = "a file is there already, and a new scene never writes over one"
                ),
                _ => io_error("create", &file, &e),
            })?;
        std::io::Write::write_all(&mut out, text.as_bytes()).map_err(|e| {
            drop(std::fs::remove_file(&file));
            io_error("write", &file, &e)
        })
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

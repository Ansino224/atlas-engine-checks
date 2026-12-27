//! The world builder of a Rust test: a project folder made from a scene text (a manifest, the
//! scene and an empty settings document, nothing else), so a test and a scenario load the world
//! the same way a project run does.

use std::path::Path;

use atlas_core::{err, Result};
use atlas_project::{Manifest, MANIFEST_FILE};

use crate::errors::TEST_IO;

/// The settings document of a test project: every setting at its default.
const EMPTY_SETTINGS: &str = "//! atlas settings 1\n{}\n"; // fixed: an empty settings document

fn write(path: &Path, text: &str) -> Result<()> {
    let io = |e: std::io::Error| err!(TEST_IO, action = "write", path = path.display(), reason = e);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(io)?;
    }
    std::fs::write(path, text).map_err(io)
}

/// Makes a project named `test` in `dir` whose entry scene is `scene`, with the extra `files`
/// (path relative to the folder, text), such as scenarios under `tests/`. Files already there
/// are replaced.
///
/// # Errors
/// `ATL-TEST-0007` when a file cannot be written.
pub fn write_project(dir: &Path, scene: &str, files: &[(&str, &str)]) -> Result<()> {
    let manifest = Manifest::new("test")?;
    write(&dir.join(&manifest.entry_scene), scene)?;
    write(&dir.join(&manifest.settings), EMPTY_SETTINGS)?;
    for (path, text) in files {
        write(&dir.join(path), text)?;
    }
    write(&dir.join(MANIFEST_FILE), &manifest.to_text()?)
}

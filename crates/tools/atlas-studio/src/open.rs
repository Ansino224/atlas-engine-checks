//! `--open <file>`: what a double-click on an `.atl` file runs (INS-10, section 10.1 of the beta
//! installer design). The file's project is the nearest folder above it with a `project.atl`
//! (ADR 0036 decision 1); its Studio starts as a process of its own, with the file when it is a
//! scene, else with the file selected in Files. A file in no project, or a project that does not
//! open, is a coded error the Hub's window shows.

use std::path::{Path, PathBuf};

use atlas_assets::ProjectPath;
use atlas_core::{err, Result};
use atlas_project::MANIFEST_FILE;

use crate::child::ProjectStarter;
use crate::errors::OPEN_FILE;
use crate::panels::files::list::document_type;
use crate::start::recent::full_path;

/// What a project's Studio shows first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Show {
    /// The scene it had open last, else its entry scene.
    #[default]
    Last,
    /// This scene, by its project path.
    Scene(String),
    /// The last scene, with this file selected in Files.
    File(String),
}

/// The project that holds `file`, and what its Studio shows of it. Nothing is opened or written.
///
/// # Errors
/// `ATL-STUDIO-0018` for a file that is not there or that no project holds.
pub fn find(file: &Path) -> Result<(PathBuf, Show)> {
    let refused = |reason: &str| err!(OPEN_FILE, file = file.display(), reason = reason);
    let full = full_path(file);
    if !full.is_file() {
        return Err(refused("it is not there or is not a file"));
    }
    let mut above = full.ancestors().skip(1);
    let Some(project) = above.find(|dir| dir.join(MANIFEST_FILE).is_file()) else {
        return Err(refused("no folder above it holds an Atlas project"));
    };
    let inside = full.strip_prefix(project).unwrap_or(&full);
    let parts: Vec<_> = inside.iter().map(|part| part.to_string_lossy()).collect();
    let path = parts.join("/");
    // The manifest is the project itself; a path the project does not take (a hidden folder, a
    // name that is not text) has no row in Files.
    let hidden = parts.iter().any(|part| part.starts_with('.'));
    let show = if path == MANIFEST_FILE || hidden || ProjectPath::new(&path).is_err() {
        Show::Last
    } else if document_type(&full).as_deref() == Some("scene") {
        Show::Scene(path)
    } else {
        Show::File(path)
    };
    Ok((project.to_path_buf(), show))
}

/// Starts the Studio of the project that holds `file`, showing the file.
///
/// # Errors
/// What [`find`] refuses; what opening the project refuses (`ATL-PROJECT-0003` when a Studio
/// already has it open, a manifest that does not read), asked here because the new process has no
/// window to say it; what `starter` refuses.
pub fn open_file(file: &Path, starter: &mut dyn ProjectStarter) -> Result<()> {
    let (project, show) = find(file)?;
    // Opened and closed again: the Studio takes the project's lock itself.
    drop(atlas_project::Session::open(&project)?);
    starter.start_showing(&project, &show)
}

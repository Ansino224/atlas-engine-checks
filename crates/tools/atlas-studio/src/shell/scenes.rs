//! The scene a project opens with: the last one the person had open in it, kept in their layer of
//! the project, else its entry scene.

use std::path::Path;

use atlas_core::{err, Result};
use atlas_project::errors::PROJECT_IO;

use super::Studio;
use crate::panel::Diagnostic;
use crate::project::{First, Project};

/// The file of the scene the person had open (the person's layer of the project folder).
pub const SCENE_FILE: &str = ".atlas/studio-scene.atl"; // fixed: the person's layer of the project folder
/// The first line of the scene file, with its version.
const HEADER: &str = "atlas-open-scene 1"; // fixed: the version of the scene file

/// The scene the person had open last in the project at `root`, when it is there; none when the
/// file is missing, damaged or of another version.
fn last_scene(root: &Path) -> Option<String> {
    let text = std::fs::read_to_string(root.join(SCENE_FILE)).ok()?;
    let mut lines = text.lines();
    let path = lines.next().filter(|l| *l == HEADER).and(lines.next())?;
    // A path the session refuses never reaches the disk: only its file is asked for here.
    let inside = atlas_assets::ProjectPath::new(path).is_ok();
    (inside && root.join(path).is_file()).then(|| path.to_owned())
}

impl Studio {
    /// Opens the project in `dir`, with the person's last scene (or its entry scene) when `scene`.
    /// A last scene that does not read is reported and gives the entry scene.
    ///
    /// # Errors
    /// As [`Project::open`].
    pub(super) fn open_project(&mut self, dir: &Path, scene: bool) -> Result<Project> {
        let open = |first| Project::open_at(dir, self.components.clone(), first);
        if !scene {
            return open(First::None);
        }
        let Some(path) = last_scene(dir) else {
            return open(First::Entry);
        };
        let refused = match open(First::Scene(&path)) {
            Ok(project) => return Ok(project),
            Err(e) => e,
        };
        // The entry scene's own refusal says more: the project does not open at all.
        let project = open(First::Entry)?;
        self.shared.report(Diagnostic::of(&refused, None));
        Ok(project)
    }

    /// Keeps `path` as the scene the project opens with; a failed write is a console line.
    pub(super) fn remember_scene(&mut self, path: &str) {
        let root = self.shared.project.as_ref().and_then(Project::root);
        let Some(file) = root.map(|r| r.join(SCENE_FILE)) else {
            return;
        };
        let written = file
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&file, format!("{HEADER}\n{path}\n")));
        if let Err(e) = written {
            let e = err!(
                PROJECT_IO,
                action = "write",
                path = file.display(),
                reason = e
            );
            self.shared.report(Diagnostic::of(&e, None));
        }
    }
}

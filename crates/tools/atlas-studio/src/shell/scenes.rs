//! The scene a project opens with: the last one the person had open in it, kept in their layer of
//! the project, else its entry scene. New Scene and Save Scene As (SE-8): a new scene file of the
//! project, empty or a copy of the open scene, that opens in its place.

use std::path::Path;

use atlas_core::{err, Result};
use atlas_project::errors::{BAD_SCENE, PROJECT_IO};
use atlas_reflect::Value;
use atlas_ui_host::Ui;

use super::leaving::Leave;
use super::Studio;
use crate::commands::{SCENE_NEW, SCENE_SAVE_AS};
use crate::errors::OPEN_FILE;
use crate::open::Show;
use crate::panel::{arg_text, Diagnostic};
use crate::project::{First, Project};

/// The file name of a new scene; the next ones end in `_2`, `_3` and on.
const NEW_NAME: &str = "new_scene"; // fixed: studio-essentials SE-8, the name a new scene is given

/// The first path in the project folder `dir` (`/`-separated, ending in `/` or empty) for a new
/// scene that no file of the project at `root` has.
fn free_path(root: &Path, dir: &str) -> String {
    let mut n = 1_u32;
    loop {
        let path = match n {
            1 => format!("{dir}{NEW_NAME}.atl"),
            _ => format!("{dir}{NEW_NAME}_{n}.atl"),
        };
        if !root.join(&path).exists() {
            return path;
        }
        n += 1;
    }
}

/// The project path of the file `picked` in the save dialog (a name with no extension is given
/// `.atl`), when it is inside the project folder `root`.
///
/// # Errors
/// `ATL-PROJECT-0011` for a file outside the project.
fn project_path(root: &Path, picked: &Path) -> Result<String> {
    let mut picked = picked.to_path_buf();
    if picked.extension().is_none() {
        picked.set_extension("atl");
    }
    let outside = || {
        err!(
            BAD_SCENE,
            scene = picked.display(),
            reason = "it is outside the project folder"
        )
    };
    // The dialog picked in a folder that is there; the file need not be.
    let dir = picked.parent().and_then(|d| d.canonicalize().ok());
    let (Some(dir), Ok(root), Some(name)) = (dir, root.canonicalize(), picked.file_name()) else {
        return Err(outside());
    };
    let inside = dir.strip_prefix(&root).map_err(|_| outside())?;
    let mut parts: Vec<String> = inside
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    parts.push(name.to_string_lossy().into_owned());
    Ok(parts.join("/"))
}

/// The folder part of the project path `path`: empty or ending in `/`.
fn folder_of(path: &str) -> &str {
    path.rfind('/').map_or("", |i| &path[..=i])
}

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

    /// [`Studio::open`] of a project that is not open here, showing `show`: a scene becomes the person's last one of the project; a
    /// file is selected in Files, the panel brought to the front. A scene that is not there is a
    /// console line and the project opens as it would without it.
    ///
    /// # Errors
    /// As [`Studio::open`].
    pub fn open_showing(&mut self, dir: &Path, show: &Show) -> Result<()> {
        let scene = match show {
            Show::Scene(path) => Some(path),
            _ => None,
        };
        let gone = scene.filter(|path| !dir.join(path).is_file());
        if let Some(path) = scene.filter(|_| gone.is_none()) {
            self.write_scene(dir, path);
        }
        self.open(dir)?;
        if let Some(path) = gone {
            let e = err!(OPEN_FILE, file = path, reason = "it is not in the project");
            self.shared.report(Diagnostic::of(&e, None));
        }
        if let Show::File(path) = show {
            self.show_panel(crate::panels::files::ID);
            self.shared.reveal_file(path);
        }
        Ok(())
    }

    /// Keeps `path` as the scene the open project opens with.
    pub(super) fn remember_scene(&mut self, path: &str) {
        let root = self.shared.project.as_ref().and_then(Project::root);
        if let Some(root) = root.map(Path::to_path_buf) {
            self.write_scene(&root, path);
        }
    }

    /// Keeps `path` as the scene the project at `root` opens with; a failed write is a console
    /// line.
    fn write_scene(&mut self, root: &Path, path: &str) {
        let file = root.join(SCENE_FILE);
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

    /// Carries out New Scene and Save Scene As; `false` when `id` is neither.
    pub(super) fn scene_intent(&mut self, ui: &mut Ui<'_>, id: &str, args: &Value) -> bool {
        match id {
            SCENE_NEW if self.shared.project.is_some() => self.leave(ui, Leave::NewScene),
            SCENE_SAVE_AS => match arg_text(args, "path") {
                Some(path) => self.save_scene_as(&path),
                None => self.ask_scene_file(),
            },
            SCENE_NEW => {}
            _ => return false,
        }
        true
    }

    /// New Scene, once the work that was open is saved or dropped (`discard`): an empty scene
    /// beside the open one opens in its place.
    pub(super) fn new_scene(&mut self, discard: bool) {
        let Some(project) = self.shared.project.as_ref() else {
            return;
        };
        let Some(root) = project.root() else {
            return;
        };
        let dir = project
            .scene()
            .map_or("scenes/", |s| folder_of(s.path()))
            .to_owned();
        let path = free_path(root, &dir);
        match project.write_scene(&path, false) {
            Ok(()) => self.change_scene(&path, discard),
            Err(e) => self.shared.report(Diagnostic::of(&e, None)),
        }
    }

    /// Save Scene As to the project path `path`: the open scene, unsaved work included, is
    /// written there and opens in its place; the scene it came from keeps its last save. Its
    /// own path is Save; a file already there is refused (`ATL-PROJECT-0011`), never written over.
    fn save_scene_as(&mut self, path: &str) {
        let Some(project) = self.shared.project.as_ref() else {
            return;
        };
        if project.scene().is_some_and(|s| s.path() == path) {
            return self.marks.ask();
        }
        match project.write_scene(path, true) {
            // The work lives in the copy now.
            Ok(()) => self.change_scene(path, true),
            Err(e) => self.shared.report(Diagnostic::of(&e, None)),
        }
    }

    /// Asks where Save Scene As writes, in the open scene's folder with its name.
    fn ask_scene_file(&mut self) {
        let project = self.shared.project.as_ref();
        let (Some(root), Some(scene)) = (
            project.and_then(Project::root),
            project.and_then(Project::scene),
        ) else {
            return;
        };
        let path = scene.path();
        let dir = folder_of(path);
        let folder = dir
            .split('/')
            .filter(|s| !s.is_empty())
            .fold(root.to_path_buf(), |p, s| p.join(s));
        let name = path[dir.len()..].to_owned();
        if let Err(e) = self.choose_scene_file(folder, name) {
            self.shared.report(Diagnostic::of(&e, None));
        }
    }

    /// The answer of the save dialog of Save Scene As.
    pub(super) fn save_scene_to(&mut self, picked: &Path) {
        let root = self.shared.project.as_ref().and_then(Project::root);
        let Some(root) = root.map(Path::to_path_buf) else {
            return;
        };
        match project_path(&root, picked) {
            Ok(path) => self.save_scene_as(&path),
            Err(e) => self.shared.report(Diagnostic::of(&e, None)),
        }
    }
}

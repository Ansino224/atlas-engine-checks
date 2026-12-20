//! The start screen: what the Studio shows when it opens without a project. The recent projects
//! of the person ([`recent`]), New project through `project.create`, Open, and the option to open
//! a project without its scene; [`view`] declares it and [`thumbnail`] keeps the pictures.

pub mod recent;
pub mod thumbnail;
pub mod view;

use std::path::{Path, PathBuf};

use recent::RecentProjects;
use thumbnail::Picture;

/// Whether a folder still holds a project (the tests make every listed folder present).
pub type Exists = fn(&Path) -> bool;
/// The thumbnail of a project folder, if it has one.
pub type Thumb = fn(&Path) -> Option<Picture>;

/// The state of the start screen.
#[derive(Debug)]
pub struct Start {
    /// The file of the recent list in the person's state folder.
    pub file: PathBuf,
    /// The recent projects.
    pub recent: RecentProjects,
    /// The template chosen for New project (an index of `atlas_cli::TEMPLATES`).
    pub template: usize,
    /// The New project form is shown.
    pub form: bool,
    /// Open the next project without its scene.
    pub without_scene: bool,
    /// The entry whose folder the open field locates.
    pub locating: Option<String>,
    /// Whether a folder holds a project.
    pub exists: Exists,
    /// The thumbnail of a folder.
    pub thumb: Thumb,
}

impl Start {
    /// The start screen over the list in `file`.
    #[must_use]
    pub fn new(file: PathBuf, recent: RecentProjects) -> Self {
        Self {
            file,
            recent,
            template: 0,
            form: false,
            without_scene: false,
            locating: None,
            exists: |dir| dir.join(atlas_project::MANIFEST_FILE).is_file(),
            thumb: thumbnail::read,
        }
    }
}

//! The start screen: what the Studio shows when it opens without a project (the Hub's Projects
//! section in the Studio, `hub.md` section 4.1). The recent projects of the person
//! ([`recent`]) at the left, the selected one with its picture and its actions at the right, and
//! the New project view through `project.create`; [`view`] declares it and [`thumbnail`] keeps
//! the pictures.

pub mod recent;
pub mod thumbnail;
pub mod view;

use std::path::{Path, PathBuf};

use recent::{RecentProject, RecentProjects};

/// Whether a folder still holds a project (the tests make every listed folder present).
pub type Exists = fn(&Path) -> bool;
/// A picture of a project folder (its row copy or its large picture), if it has one.
pub type Thumb = thumbnail::Probe;

/// The state of the start screen.
#[derive(Debug)]
pub struct Start {
    /// The file of the recent list in the person's state folder; `None` keeps the list in memory
    /// (a Studio started without a state folder still has its start screen).
    pub file: Option<PathBuf>,
    /// The recent projects.
    pub recent: RecentProjects,
    /// The list as last read from or written to the file: what a write compares with to find
    /// this instance's changes (another instance may have written the file since).
    base: RecentProjects,
    /// The New project view is shown.
    pub form: bool,
    /// The next open goes without its scene (set for one open by its command).
    pub without_scene: bool,
    /// The entry whose folder the open field locates.
    pub locating: Option<String>,
    /// The folder of the selected project.
    pub selected: Option<String>,
    /// No list file was found: the first run, which starts in the New project view.
    pub first_run: bool,
    /// The project last removed from the list, which its notice can put back.
    pub removed: Option<RecentProject>,
    /// Whether a folder holds a project.
    pub exists: Exists,
    /// The pictures of a folder.
    pub thumb: Thumb,
}

impl Start {
    /// The start screen over the list read from `file` (`None`: kept in memory); `first_run`
    /// when there was no list file. The last opened project is selected.
    #[must_use]
    pub fn new(file: Option<PathBuf>, recent: RecentProjects, first_run: bool) -> Self {
        let selected = recent.newest().map(|e| e.path.clone());
        Self {
            file,
            base: recent.clone(),
            recent,
            form: first_run,
            without_scene: false,
            locating: None,
            selected,
            first_run,
            removed: None,
            exists: |dir| dir.join(atlas_project::MANIFEST_FILE).is_file(),
            thumb: thumbnail::read,
        }
    }

    /// Writes this instance's changes to the list file, merged with what other instances wrote
    /// there meanwhile; the list then shows their projects too (a list kept in memory writes
    /// nothing).
    ///
    /// # Errors
    /// `ATL-STUDIO-0008` when the file on disk is damaged (it is kept, never overwritten);
    /// `ATL-PROJECT-0005` naming the file when it cannot be written.
    pub fn save(&mut self) -> atlas_core::Result<()> {
        match &self.file {
            Some(file) => self.recent.save_merged(&mut self.base, file),
            None => Ok(()),
        }
    }

    /// The index of the selected project in the list, when there is one.
    #[must_use]
    pub fn selected_index(&self) -> Option<usize> {
        let path = self.selected.as_deref()?;
        self.recent.entries().iter().position(|e| e.path == path)
    }

    /// The selected project.
    #[must_use]
    pub fn selected_entry(&self) -> Option<&RecentProject> {
        self.selected_index()
            .and_then(|i| self.recent.entries().get(i))
    }

    /// Whether the folder of the project `e` holds it.
    #[must_use]
    pub fn present(&self, e: &RecentProject) -> bool {
        (self.exists)(Path::new(&e.path))
    }

    /// Moves the selection by `delta` rows (clamped to the list), or to the first or the last
    /// row; with nothing selected the first row is.
    pub fn step(&mut self, to: Step) {
        let n = self.recent.entries().len();
        if n == 0 {
            return;
        }
        let last = n - 1;
        let at = self.selected_index();
        let next = match (to, at) {
            (Step::First, _) | (Step::By(_), None) => 0,
            (Step::Last, _) => last,
            (Step::By(d), Some(i)) => i.saturating_add_signed(d).min(last),
        };
        self.selected = self.recent.entries().get(next).map(|e| e.path.clone());
    }

    /// Keeps the selection on a listed project: the newest when the selected one left the list.
    pub fn keep_selection(&mut self) {
        if self.selected_index().is_none() {
            self.selected = self.recent.newest().map(|e| e.path.clone());
        }
    }
}

/// A move of the selection in the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// By a number of rows (negative: up).
    By(isize),
    /// To the first row.
    First,
    /// To the last row.
    Last,
}

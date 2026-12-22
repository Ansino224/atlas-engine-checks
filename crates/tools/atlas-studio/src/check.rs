//! The check of the open project's files (what `atlas check` runs) off the interface's thread
//! (SR-1, T-167). A save asks for one, and so does the Problems view when it is shown. One check
//! runs at a time: what is asked meanwhile makes its answer an old one, which is dropped, and one
//! new check starts. The last list stays until the next is there. A Studio over a script checks
//! at once, so its frames are the same on every machine.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use atlas_cli::Problem;
use atlas_core::Result;

use crate::task::{Cancel, Task};
use crate::wake::Wake;

/// The problems of a project, or why it cannot be checked.
pub type Checked = Result<Vec<Problem>>;

/// Checks the project in a folder.
type Work = Arc<dyn Fn(&Path) -> Checked + Send + Sync>;

/// The problems of the project in `root`, through the entry `atlas check` runs.
///
/// # Errors
/// As [`atlas_cli::check_folder`].
pub fn check_files(root: &Path) -> Checked {
    let summary = atlas_cli::check_folder(root, atlas_cli::Mode::Check)?;
    Ok(atlas_cli::problems(&summary))
}

/// `checked` as a list: a check that cannot run is one problem of the project.
fn rows(checked: &Checked) -> Vec<Problem> {
    match checked {
        Ok(problems) => problems.clone(),
        Err(e) => vec![Problem {
            code: crate::project::code(e),
            path: "(project)".to_owned(),
            message: e.to_string(),
            hint: String::new(),
        }],
    }
}

/// The check of the open project.
pub struct ProjectCheck {
    work: Work,
    background: bool,
    wake: Wake,
    /// The open project.
    root: Option<PathBuf>,
    /// Moves with everything that makes a running check's answer an old one.
    revision: u64,
    /// A save waits for the next answer, which goes in the log.
    saved: bool,
    /// The Problems view shows the list.
    watched: bool,
    /// The check at work, and the revision it reads.
    running: Option<(u64, Task<Checked>)>,
    list: Option<Rc<Vec<Problem>>>,
    report: Option<Checked>,
}

impl Default for ProjectCheck {
    fn default() -> Self {
        Self {
            work: Arc::new(check_files),
            background: false,
            wake: Wake::default(),
            root: None,
            revision: 0,
            saved: false,
            watched: false,
            running: None,
            list: None,
            report: None,
        }
    }
}

impl ProjectCheck {
    /// Checks on a thread of its own from now on (the window), or at once (a script).
    pub fn set_background(&mut self, on: bool) {
        self.background = on;
    }

    /// Calls `wake` when a check has ended.
    pub fn set_wake(&mut self, wake: Wake) {
        self.wake = wake;
    }

    /// Checks with `work` instead.
    #[cfg(test)]
    pub(crate) fn set_work(&mut self, work: Work) {
        self.work = work;
    }

    /// The project at `root` was opened, or none is: the list of the one before goes.
    pub fn set_project(&mut self, root: Option<&Path>) {
        self.root = root.map(Path::to_path_buf);
        self.revision += 1;
        self.saved = false;
        self.list = None;
        self.report = None;
        if self.watched {
            self.start();
        }
    }

    /// The Problems view shows the list from now on, checked again, or no longer does.
    pub fn watch(&mut self, on: bool) {
        self.watched = on;
        if on {
            self.ask();
        }
    }

    /// The project was saved: its files are checked, and the answer goes in the log.
    pub fn saved(&mut self) {
        self.saved = true;
        self.ask();
    }

    fn ask(&mut self) {
        self.revision += 1;
        self.start();
    }

    /// Starts a check of the open project unless one is at work, whose end starts the next.
    fn start(&mut self) {
        let Some(root) = self.root.clone().filter(|_| self.running.is_none()) else {
            return;
        };
        if !self.background {
            let checked = (self.work)(&root);
            return self.show(checked);
        }
        let work = Arc::clone(&self.work);
        let wake = self.wake.clone();
        match Task::start("project check", Cancel::default(), wake, move || {
            work(&root)
        }) {
            Ok(task) => self.running = Some((self.revision, task)),
            Err(e) => self.show(Err(e)),
        }
    }

    fn show(&mut self, checked: Checked) {
        self.list = Some(Rc::new(rows(&checked)));
        if std::mem::take(&mut self.saved) {
            self.report = Some(checked);
        }
    }

    /// Once a frame: takes the answer of a check that ended, or drops an old one and checks
    /// again. `true` when the list is a new one.
    pub fn poll(&mut self) -> bool {
        let Some((revision, task)) = self.running.as_mut() else {
            return false;
        };
        let Some(checked) = task.take() else {
            return false;
        };
        let newest = *revision == self.revision;
        self.running = None;
        if newest {
            self.show(checked.and_then(|c| c));
        } else {
            self.start();
        }
        newest
    }

    /// The problems of the last check; `None` before there is one.
    #[must_use]
    pub fn list(&self) -> Option<&Rc<Vec<Problem>>> {
        self.list.as_ref()
    }

    /// Whether the open project has no answer yet.
    #[must_use]
    pub fn waits(&self) -> bool {
        self.root.is_some() && self.list.is_none()
    }

    /// What the check after a save gave, once.
    pub fn take_report(&mut self) -> Option<Checked> {
        self.report.take()
    }
}

#[cfg(test)]
#[path = "check_tests.rs"]
mod tests;

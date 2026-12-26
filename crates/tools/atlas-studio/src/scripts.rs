//! What the project's behaviour scripts export, for the inspector (IN-2, inspector-scripts section
//! 5): `atlas_runtime::script_info` reads every script when a project opens and again when one of
//! them, the settings or the manifest changes on disk, on a thread of its own when a window waits
//! (a script of the command line reads in place), and the list goes to the project's component
//! types. The frame never waits for a read, and one of a project that closed is dropped.
//!
//! A script that does not load keeps the fields it had and has its error, which is a console line
//! once; a list that cannot be read at all leaves everything as it was, with a console line.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use atlas_core::{AtlasError, Result};
use atlas_project::ScriptComponent;

use crate::panel::{Diagnostic, Shared};
use crate::task::{Cancel, Task};

/// The reads of the open project's scripts.
#[derive(Debug, Default)]
pub struct Scripts {
    /// Something changed since the last read began.
    due: bool,
    task: Option<Task<Read>>,
    #[cfg(test)]
    by: Option<std::thread::ThreadId>,
}

/// What a read found.
#[derive(Debug)]
struct Read {
    root: PathBuf,
    found: Result<BTreeMap<String, ScriptComponent>>,
    #[cfg(test)]
    by: std::thread::ThreadId,
}

#[cfg(test)]
impl Scripts {
    /// The thread of the last read that was taken.
    pub(crate) fn read_by(&self) -> Option<std::thread::ThreadId> {
        self.by
    }
}

/// Reads the scripts of `root`. The components of a project's own crate are known to its own
/// program alone, so a script that does not load without them is left out instead of blamed.
fn read(root: PathBuf) -> Read {
    let mut found = atlas_runtime::script_info(&root);
    if let Ok(scripts) = &mut found {
        if atlas_cli::native::is_native(&root) {
            scripts.retain(|_, script| script.error().is_none());
        }
    }
    Read {
        root,
        found,
        #[cfg(test)]
        by: std::thread::current().id(),
    }
}

/// Asks for a read of the scripts on the next frame.
pub(crate) fn again(shared: &mut Shared) {
    shared.scripts.due = true;
}

/// Asks for a read when `path`, which changed on disk, is a script, the settings or the manifest.
pub(crate) fn changed(shared: &mut Shared, path: &str) {
    let ending = path.rsplit_once('.').map(|(_, ending)| ending);
    let script = matches!(ending, Some("as" | "ats" | "lua"));
    let of_project = ending == Some("atl") && !path.contains('/');
    shared.scripts.due |= script || of_project;
}

/// The work of a frame on the project in `root`: takes a read that ended and starts one that is
/// due.
pub(crate) fn frame(shared: &mut Shared, root: &Path) {
    if let Some(done) = shared.scripts.task.as_mut().and_then(Task::take) {
        shared.scripts.task = None;
        match done {
            Ok(read) if read.root == root => take(shared, read),
            Ok(_) => {}
            Err(e) => refuse(shared, &e),
        }
    }
    if shared.scripts.task.is_some() || !std::mem::take(&mut shared.scripts.due) {
        return;
    }
    let root = root.to_path_buf();
    let Some(wake) = shared.wake.clone() else {
        let read = read(root);
        return take(shared, read);
    };
    match Task::start("studio scripts", Cancel::default(), wake, || read(root)) {
        Ok(task) => shared.scripts.task = Some(task),
        Err(e) => refuse(shared, &e),
    }
}

/// Nothing new is known: the console says why.
fn refuse(shared: &mut Shared, error: &AtlasError) {
    shared.report(Diagnostic::of(error, None));
    shared.changed = true;
}

/// Takes in what a read found.
fn take(shared: &mut Shared, read: Read) {
    #[cfg(test)]
    {
        shared.scripts.by = Some(read.by);
    }
    let found = match read.found {
        Ok(found) => found,
        Err(e) => return refuse(shared, &e),
    };
    let known = shared
        .project
        .as_ref()
        .map(crate::project::Project::components);
    if known.is_none_or(|types| found.is_empty() && !types.has_scripts()) {
        return;
    }
    let told = |name: &str| known.and_then(|types| types.script(name)?.error());
    let errors = found.iter().filter_map(|(name, script)| {
        let error = script.error()?;
        (told(name) != Some(error)).then(|| AtlasError::coded(error.clone()))
    });
    let errors: Vec<AtlasError> = errors.collect();
    if let Some(project) = shared.project.as_mut() {
        project.set_scripts(found);
    }
    for error in errors {
        shared.report(Diagnostic::of(&error, None));
    }
    shared.changed = true;
}

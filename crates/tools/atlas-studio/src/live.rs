//! Live reload in the Studio: the open project's folder is watched (`atlas_assets::PollWatcher`,
//! polled with the frame clock, in the window on a thread of its own), and what changed on disk reaches the editor.
//!
//! - **The open scene.** When its file changes and the scene has no unsaved edits, it is read
//!   again silently. With unsaved edits the status bar shows "Changed on disk" with Reload
//!   (take the file, drop the edits) and Keep mine (`scene.rebase`: the edits stay and the next
//!   save writes them over the file). A save of the
//!   Studio itself is not a change: the file then holds the text the session holds. A file that
//!   does not read as a scene keeps the open one, with `ATL-ASSET-0010` in the console.
//! - **What the viewport draws.** A model or picture a `Mesh` reads is imported again and the
//!   entities that use it are drawn again ([`crate::viewport::state::ViewState::reload_file`]);
//!   a file that does not import keeps the old picture, with `ATL-ASSET-0010`. A material, its
//!   type and its shaders are made again off the frame ([`crate::shaders`]).
//! - **The scripts.** The fields they export are read again ([`crate::scripts`]).
//! - **A live run.** The file is mirrored into the run's copy, where the runner reloads it.

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use atlas_assets::{kept_old, FileWatcher, PollWatcher, Project as Files, WatchOptions};
use atlas_core::{AtlasError, Result};
use atlas_reflect::Value;

use crate::panel::{Diagnostic, Shared};
use crate::panels::files::list::{walk, Listed};
use crate::project::{obj, text};
use crate::wake::Wake;

/// Reload the open scene from its file (Reload on the changed-on-disk bar).
pub const DISK_RELOAD: &str = "studio.disk.reload"; // fixed: a command id of the registry
/// Keep the unsaved edits of the open scene (Keep mine on the changed-on-disk bar).
pub const DISK_KEEP: &str = "studio.disk.keep"; // fixed: a command id of the registry
/// The context key that is set while the changed-on-disk bar is shown.
pub const DISK_CHANGED: &str = "disk.changed"; // fixed: a context key of the `when` clauses

/// How often the thread asks the watcher, which looks at the disk when its own interval passed.
const LOOK: Duration = Duration::from_millis(25); // fixed: half the quiet time a saved file waits
/// The shortest and the longest time between two listings of the thread.
const LISTINGS: [Duration; 2] = [Duration::from_millis(50), Duration::from_millis(250)]; // fixed: a save shows at once; the longest is the watcher's own default
/// A listing is followed by this many times its own time without one.
const LISTING_REST: u32 = 20; // fixed: the thread lists a twentieth of the time at most

/// The watcher of the open project's folder: it looks on the frame when a script runs, and in the
/// window on a thread of its own, which walks the folder and wakes the window.
pub struct LiveFiles {
    root: PathBuf,
    source: Source,
    listing: crate::panels::files::Listing,
    #[cfg(test)]
    walked_by: Option<std::thread::ThreadId>,
}

/// Where the looks are made.
enum Source {
    /// On the frame.
    Frame(Box<Worker>),
    /// On a thread, which ends when this is dropped.
    Thread {
        looks: mpsc::Receiver<Look>,
        _stop: mpsc::Sender<()>,
    },
}

/// What one look at the folder found.
struct Look {
    /// The files that changed, by project path.
    changed: Vec<String>,
    /// The folder walked again, with the revision of the walk.
    walked: Option<(u64, Result<Listed>)>,
    /// A listing of the watcher that failed.
    error: Option<AtlasError>,
    #[cfg(test)]
    by: std::thread::ThreadId,
}

/// The watcher and the walks of a folder.
struct Worker {
    root: PathBuf,
    watcher: PollWatcher,
    revision: u64,
    walked: Option<u64>,
    /// A listing of the watcher failed since the last change it saw: that was told.
    failed: bool,
}

impl Worker {
    fn new(root: &Path) -> Result<Self> {
        let watcher = PollWatcher::new(Files::open(root)?, WatchOptions::default())?;
        Ok(Self {
            root: root.to_path_buf(),
            watcher,
            revision: 0,
            walked: None,
            failed: false,
        })
    }

    /// Lists a folder that lists fast more often, so a save shows sooner.
    fn pace(&mut self, look: Duration) {
        let interval = (look * LISTING_REST).clamp(LISTINGS[0], LISTINGS[1]);
        self.watcher.set_interval(interval);
    }

    /// Looks at the folder at `now`: what the watcher saw change, and the folder walked again when
    /// something did (and at the first look); a failure is told once. `None` when there is nothing to
    /// tell.
    fn look(&mut self, now: Duration) -> Option<Look> {
        let (changed, error) = match self.watcher.poll(now) {
            Ok(changed) => {
                self.failed &= changed.is_empty();
                (changed, None)
            }
            Err(e) => (Vec::new(), Some(e)),
        };
        let error = error.filter(|_| !std::mem::replace(&mut self.failed, true));
        self.revision += u64::from(!changed.is_empty());
        let walked = (self.walked != Some(self.revision)).then(|| {
            self.walked = Some(self.revision);
            let walked = Files::open(&self.root).and_then(|files| walk(&files));
            (self.revision, walked)
        });
        (walked.is_some() || error.is_some()).then(|| Look {
            changed: changed.iter().map(|p| p.as_str().to_owned()).collect(),
            walked,
            error,
            #[cfg(test)]
            by: std::thread::current().id(),
        })
    }
}

/// The thread of a [`Source::Thread`]: looks until the window lets it go.
fn looks(root: &Path, wake: &Wake, tell: &mpsc::Sender<Look>, stop: &mpsc::Receiver<()>) {
    let start = Instant::now();
    let mut worker = None;
    let mut refused = false;
    loop {
        let look = match worker.as_mut() {
            None => match Worker::new(root) {
                Ok(w) => worker.insert(w).look(Duration::ZERO),
                // Told once, and tried again.
                Err(e) => (!std::mem::replace(&mut refused, true)).then(|| Look {
                    changed: Vec::new(),
                    walked: None,
                    error: Some(e),
                    #[cfg(test)]
                    by: std::thread::current().id(),
                }),
            },
            Some(worker) => {
                let (now, listed) = (start.elapsed(), worker.watcher.listings());
                let look = worker.look(now);
                if worker.watcher.listings() != listed {
                    worker.pace(start.elapsed().saturating_sub(now));
                }
                look
            }
        };
        if let Some(look) = look {
            if tell.send(look).is_err() {
                return;
            }
            wake.wake();
        }
        if stop.recv_timeout(LOOK) != Err(mpsc::RecvTimeoutError::Timeout) {
            return;
        }
    }
}

impl LiveFiles {
    /// Watches the folder `root`: on a thread that calls `wake`, or on the frame without one.
    ///
    /// # Errors
    /// The folder cannot be listed, or no thread starts.
    fn start(root: &Path, wake: Option<Wake>) -> Result<Self> {
        let source = match wake {
            None => Source::Frame(Box::new(Worker::new(root)?)),
            Some(wake) => {
                let (tell, looks_made) = mpsc::channel();
                let (stop, stopped) = mpsc::channel();
                let of = root.to_path_buf();
                std::thread::Builder::new()
                    .name("studio files".to_owned())
                    .spawn(move || looks(&of, &wake, &tell, &stopped))?;
                Source::Thread {
                    looks: looks_made,
                    _stop: stop,
                }
            }
        };
        Ok(Self {
            root: root.to_path_buf(),
            source,
            listing: crate::panels::files::Listing::default(),
            #[cfg(test)]
            walked_by: None,
        })
    }

    /// The looks made since the last call.
    fn looks(&mut self, now: Duration) -> Vec<Look> {
        match &mut self.source {
            Source::Frame(worker) => worker.look(now).into_iter().collect(),
            Source::Thread { looks, .. } => looks.try_iter().collect(),
        }
    }

    /// The project's files as last listed (the Files panel shows them; its revision grows when the
    /// watcher saw a file change, appear or go).
    #[must_use]
    pub fn listing(&self) -> &crate::panels::files::Listing {
        &self.listing
    }

    /// The thread the folder was last walked on.
    #[cfg(test)]
    pub(crate) fn walked_by(&self) -> Option<std::thread::ThreadId> {
        self.walked_by
    }
}

impl std::fmt::Debug for LiveFiles {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LiveFiles")
            .field("root", &self.root)
            .finish_non_exhaustive()
    }
}

/// The work of a frame at `now` (the frame clock): starts watching a newly opened project and
/// takes in what changed on disk since the last frame.
pub fn frame(shared: &mut Shared, now: Duration) {
    let root = shared
        .project
        .as_ref()
        .and_then(crate::project::Project::root)
        .map(Path::to_path_buf);
    let Some(root) = root else {
        if shared.live.is_some() {
            *shared.live = None;
        }
        shared.disk_changed.assign(None);
        crate::shaders::frame(shared);
        return;
    };
    if shared.live.as_ref().is_none_or(|l| l.root != root) {
        shared.disk_changed.assign(None);
        crate::scripts::again(shared);
        match LiveFiles::start(&root, shared.wake.clone()) {
            Ok(live) => *shared.live = Some(live),
            Err(e) => {
                *shared.live = None;
                shared.report(Diagnostic::of(&e, None));
            }
        }
    }
    // What a look found is taken below.
    let look = |live: &mut Option<LiveFiles>| live.as_mut().map(|l| l.looks(now));
    let looks = shared.live.change_if(look, |_| false);
    for look in looks.unwrap_or_default() {
        take(shared, &root, look);
    }
    crate::scripts::frame(shared, &root);
    crate::shaders::frame(shared);
}

/// Takes in what a look found.
fn take(shared: &mut Shared, root: &Path, look: Look) {
    let mut errors: Vec<AtlasError> = look.error.into_iter().collect();
    if let (Some(live), Some((revision, walked))) = (shared.live.as_mut(), look.walked) {
        // A walk that failed keeps the rows and is reported once.
        errors.extend(live.listing.take(revision, walked));
        #[cfg(test)]
        {
            live.walked_by = Some(look.by);
        }
        shared.changed = true;
    }
    for e in errors {
        shared.report(Diagnostic::of(&e, None));
        shared.changed = true;
    }
    for path in look.changed {
        mirror_to_run(shared, root, &path);
        changed_on_disk(shared, root, &path);
    }
}

/// Gives a live run a file that changed on disk, in the copy its live reload watches (once it is
/// made). The documents the session holds are left out: the edit state never reaches a live run.
fn mirror_to_run(shared: &mut Shared, root: &Path, path: &str) {
    let held = shared.project.as_ref().is_some_and(|p| p.holds(path));
    if held {
        return;
    }
    if let Err(e) = shared.play.file_changed(root, path) {
        shared.report(Diagnostic::of(&e, None));
    }
}

/// Takes in one file that changed on disk.
fn changed_on_disk(shared: &mut Shared, root: &Path, path: &str) {
    crate::shaders::changed(shared, root, path);
    crate::scripts::changed(shared, path);
    let Some(scene) = shared.project.as_ref().and_then(|p| p.scene()) else {
        return;
    };
    if path == scene.path() {
        let disk = std::fs::read(root.join(path)).unwrap_or_default();
        if disk == scene.text().as_bytes() {
            // The Studio's own save, or a write of the same text.
            return;
        }
        if scene.is_dirty() {
            shared.disk_changed.assign(Some(path.to_owned()));
            shared.changed = true;
        } else if let Err(e) = reload_scene(shared, root) {
            shared.report(Diagnostic::of(&e, None));
        }
        return;
    }
    if let Some(error) = shared.view.reload_file(scene, path) {
        shared.report(Diagnostic::of(&error, None));
    }
}

/// Reads the open scene again from its file, dropping unsaved edits. A file that does not read
/// as a scene keeps the open one (`ATL-ASSET-0010`).
///
/// # Errors
/// `ATL-ASSET-0010` naming the file and line; the refusal of `scene.close` or `scene.open`.
fn reload_scene(shared: &mut Shared, root: &Path) -> Result<()> {
    let Some(project) = shared.project.as_mut() else {
        return Ok(());
    };
    let Some(path) = project.scene().map(|s| s.path().to_owned()) else {
        return Ok(());
    };
    let text_on_disk = std::fs::read_to_string(root.join(&path)).unwrap_or_default();
    let limits = atlas_format::Limits::default();
    if let Err(e) = atlas_format::parse(&path, &text_on_disk, &limits)
        .and_then(|d| d.expect_version(&path, atlas_project::SCENE_VERSION))
    {
        return Err(kept_old(&path, Some(&text_on_disk), &e));
    }
    project.run("scene.close", obj(&[("discard", Value::Bool(true))]))?;
    project.run("scene.open", obj(&[("path", text(&path))]))?;
    shared.disk_changed.assign(None);
    shared.view.scene_reread();
    shared.changed = true;
    Ok(())
}

/// Carries out a changed-on-disk command; `false` when `id` is not one.
pub fn intent(shared: &mut Shared, id: &str) -> bool {
    match id {
        DISK_RELOAD => {
            let root = shared.live.as_ref().map(|l| l.root.clone());
            if let Some(root) = root {
                if let Err(e) = reload_scene(shared, &root) {
                    shared.report(Diagnostic::of(&e, None));
                }
            }
        }
        DISK_KEEP => {
            // The file as it is now becomes the scene's base, so the next save writes the
            // person's version over it instead of being refused (L-studio-25).
            let path = shared
                .project
                .as_ref()
                .and_then(|p| p.scene().map(|s| s.path().to_owned()));
            if let (Some(project), Some(path)) = (shared.project.as_mut(), path) {
                if let Err(e) = project.run("scene.rebase", obj(&[("scene", text(&path))])) {
                    shared.report(Diagnostic::of(&e, None));
                    return true;
                }
            }
            shared.disk_changed.assign(None);
            shared.changed = true;
        }
        _ => return false,
    }
    true
}

#[cfg(test)]
#[path = "live_tests.rs"]
mod tests;

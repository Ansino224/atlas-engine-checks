//! The launch of a run: the runner is asked, the copy made, the Game view opened and the process
//! started, in that order ([`launch`]). In the window it is one [`LaunchTask`], so none of it
//! holds a frame (SR-1, T-167); a Studio over a script calls [`launch`] at the press.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use atlas_cli::errors::{RUN_PROTOCOL, RUN_START};
use atlas_core::{err, AtlasError, Result};
use atlas_runtime::camera::CameraAt;

use super::copy::copy_project;
use super::copy_task::{CopyProgress, Late, Prepared};
use super::words::say;
use super::{FrameSource, Launcher, PlayMode, RunChild};
use crate::errors::VIEW_FALLBACK;
use crate::task::{Cancel, Task};
use crate::wake::Wake;

/// The launcher of the runs, held by the controller and by the task at work with it.
pub type SharedLauncher = Arc<Mutex<Box<dyn Launcher>>>;

/// What is launched, and how.
#[derive(Clone, Debug)]
pub struct Order {
    /// The folder, or the copy to make first.
    pub prepared: Prepared,
    /// How the run is shown.
    pub mode: PlayMode,
    /// The camera of *Play from here*.
    pub camera: Option<CameraAt>,
}

/// A run that started.
pub struct Run {
    /// Its process.
    pub child: Box<dyn RunChild>,
    /// Its frames, for a run in the Game panel.
    pub view: Option<Box<dyn FrameSource>>,
    /// How it is shown.
    pub shown: PlayMode,
}

/// How a launch ended.
pub enum Outcome {
    /// The run is there.
    Started(Run),
    /// The runner cannot run projects for this Studio.
    Refused(AtlasError),
    /// The copy or the process failed.
    Failed(AtlasError),
    /// It was cancelled; no process is left.
    Cancelled,
}

/// What a launch gave.
pub struct Launched {
    /// Why a Game run draws in its own window instead.
    pub fallback: Option<AtlasError>,
    /// How it ended.
    pub outcome: Outcome,
}

/// Whether `e` says that the runner cannot run projects for this Studio, not that it did not answer.
#[must_use]
pub fn refuses(e: &AtlasError) -> bool {
    e.code() == RUN_PROTOCOL.code
}

/// Asks the runner whether it can run projects for this Studio ([`Launcher::check`]), until
/// `cancel`.
///
/// # Errors
/// As [`Launcher::check`].
pub fn ask(launcher: &SharedLauncher, cancel: &Cancel) -> Result<()> {
    let mut launcher = launcher.lock().unwrap_or_else(PoisonError::into_inner);
    launcher.check(cancel)
}

/// Carries out `order`, until `progress` is cancelled.
pub fn launch(
    launcher: &SharedLauncher,
    order: Order,
    progress: &CopyProgress,
    late: &Late,
) -> Launched {
    let mut fallback = None;
    let outcome = if progress.cancelled() {
        Outcome::Cancelled
    } else if let Err(e) = ask(launcher, &progress.canceller()) {
        if progress.canceller().cancelled() {
            Outcome::Cancelled
        } else if refuses(&e) {
            Outcome::Refused(e)
        } else {
            Outcome::Failed(e)
        }
    } else {
        match run(launcher, order, (progress, late), &mut fallback) {
            Ok(Some(run)) => Outcome::Started(run),
            Ok(None) => Outcome::Cancelled,
            Err(e) => Outcome::Failed(e),
        }
    };
    Launched { fallback, outcome }
}

/// Makes the copy, then starts the run on it; `None` when it was cancelled, with a process that
/// had started ended.
fn run(
    launcher: &SharedLauncher,
    order: Order,
    (progress, late): (&CopyProgress, &Late),
    fallback: &mut Option<AtlasError>,
) -> Result<Option<Run>> {
    let folder = match order.prepared {
        Prepared::Folder(folder) => folder,
        Prepared::Copy(source) => {
            let Some(folder) = copy_project(&source, progress)? else {
                return Ok(None);
            };
            late.settle(&source.root)?;
            folder
        }
    };
    if progress.cancelled() {
        return Ok(None);
    }
    let mut launcher = launcher.lock().unwrap_or_else(PoisonError::into_inner);
    let how = (order.mode, order.camera.as_ref());
    let run = start(&mut **launcher, &folder, how, fallback)?;
    Ok((!progress.cancelled()).then_some(run))
}

/// Starts the process in the chosen mode. A Game run opens the view first; a project with its
/// own crate (the runner refuses `--view` for it) or a view that cannot open runs in its own
/// window instead, with `ATL-STUDIO-0009` in the console.
fn start(
    launcher: &mut dyn Launcher,
    folder: &Path,
    (mode, camera): (PlayMode, Option<&CameraAt>),
    fallback: &mut Option<AtlasError>,
) -> Result<Run> {
    let mut shown = mode;
    if mode == PlayMode::Game {
        let own_crate = folder.join("Cargo.toml").is_file();
        let view = if own_crate {
            Err("a project with its own crate draws in its own window".to_owned())
        } else {
            launcher.open_view().map_err(|e| e.to_string())
        };
        match view {
            Ok((source, address)) => {
                return Ok(Run {
                    child: launcher.launch_view(folder, &address, camera)?,
                    view: Some(source),
                    shown,
                });
            }
            Err(reason) => {
                let e = err!(VIEW_FALLBACK, reason = reason);
                *fallback = Some(if own_crate {
                    say(&e, "reason", "run.reason.own_crate", &[])
                } else {
                    e
                });
                shown = PlayMode::Window;
            }
        }
    }
    Ok(Run {
        child: launcher.launch_as(folder, shown, camera)?,
        view: None,
        shown,
    })
}

/// A launch on a thread of its own. Dropping it cancels it and waits for its end, so no process
/// is left.
pub struct LaunchTask {
    task: Task<Launched>,
    /// The project that is copied; none when the folder was ready.
    root: Option<PathBuf>,
    progress: Arc<CopyProgress>,
    late: Arc<Late>,
}

impl LaunchTask {
    /// Starts to carry out `order`; its end calls `wake`.
    ///
    /// # Errors
    /// `ATL-RUN-0001` when no thread can be started.
    pub fn start(
        launcher: SharedLauncher,
        order: Order,
        progress: CopyProgress,
        wake: Wake,
    ) -> Result<Self> {
        let root = match &order.prepared {
            Prepared::Folder(_) => None,
            Prepared::Copy(source) => Some(source.root.clone()),
        };
        let (progress, late) = (Arc::new(progress), Arc::new(Late::default()));
        let cancel = progress.canceller();
        let (p, l) = (Arc::clone(&progress), Arc::clone(&late));
        let work = move || launch(&launcher, order, &p, &l);
        let task = Task::start("run launch", cancel, wake, work)
            .map_err(|e| err!(RUN_START, reason = format!("cannot start the launch: {e}")))?;
        Ok(Self {
            task,
            root,
            progress,
            late,
        })
    }

    /// The share of the project in the copy, percent, while it is made.
    #[must_use]
    pub fn copying(&self) -> Option<u8> {
        let copying = self.root.is_some() && self.late.copying();
        copying.then(|| self.progress.percent())
    }

    /// The file at `path` of the project at `root` changed on disk. Whether the launch has no
    /// need of the caller: it copies the file itself, or works on another project.
    #[must_use]
    pub fn changed(&self, root: &Path, path: &str) -> bool {
        self.root.as_deref() != Some(root) || self.late.changed(path)
    }

    /// Ends the launch at the next block of a file, or once its process has started, which ends
    /// with it.
    pub fn cancel(&self) {
        self.task.cancel();
    }

    /// What the launch gave, once, when it has ended.
    pub fn take(&mut self) -> Option<Launched> {
        let given = self.task.take()?;
        Some(given.unwrap_or_else(|e| Launched {
            fallback: None,
            outcome: Outcome::Failed(err!(RUN_START, reason = e.to_string())),
        }))
    }
}

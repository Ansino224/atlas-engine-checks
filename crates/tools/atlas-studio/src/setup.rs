//! The one-file setup and the uninstaller (INS-7, sections 5, 6 and 9 of the beta installer
//! design): one small window each, or no window with `--yes`, over `atlas-install`.
//!
//! - [`Task`]: what a run does, with everything it needs given (the places, the traces), so a
//!   test runs it on folders of its own.
//! - [`SetupApp`] (in [`app`]): the window's screens and its work on another thread; [`view`]
//!   draws them.
//! - [`run`]: the command line on this machine.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use atlas_cli::engine_identity::{Role, COMPANY};
use atlas_cli::Outcome;
use atlas_core::Result;
use atlas_install::{
    group_sizes, install_reporting, new_install_id, read_manifest, read_release,
    uninstall_reporting, wait_for_exit, Group, InstallRequest, Installed, Keep, Places, Progress,
    Registry, UninstallRequest, Uninstalled, Watch, ROOT_NAME, SENTINEL_FILE, STATE_DIR,
};

use crate::cli::SetupOptions;
use crate::session::ThemeChoice;
use crate::start::recent::{RecentProjects, RECENT_FILE};
use crate::strings::Lang;

pub mod app;
pub(crate) mod machine;
pub mod view;
#[cfg(feature = "window")]
mod window;

pub use app::{Screen, SetupApp};
pub use machine::{arguments, run};

/// How long the uninstaller's temporary copy waits for the program that started it to end.
const PARENT_WAIT: Duration = Duration::from_mins(1); // fixed: far above a program's exit, short enough to report

/// The registry a run writes, shared with the thread that does the work.
pub type SharedRegistry = Arc<Mutex<dyn Registry + Send>>;

/// One box of the uninstall window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// What it stands for.
    pub group: Group,
    /// What it holds on the machine; `None` when it cannot be read.
    pub bytes: Option<u64>,
    /// Ticked: it goes.
    pub remove: bool,
}

/// What a run does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Task {
    /// Install the release `version`.
    Install {
        /// What to install and where.
        request: InstallRequest,
        /// The release, for the window.
        version: String,
    },
    /// Uninstall.
    Uninstall {
        /// What from; the boxes left clear are kept too.
        request: UninstallRequest,
        /// The boxes.
        rows: Vec<Row>,
        /// The program that started this temporary copy: waited for before anything is removed.
        parent: Option<PathBuf>,
    },
}

/// What a finished run did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ended {
    /// An install.
    Installed(Box<Installed>),
    /// An uninstall.
    Uninstalled(Box<Uninstalled>),
}

impl Task {
    /// The install of the release in `source` (a one-file setup, a payload zip or a release
    /// folder) into `places`, dated `date`. Nothing is written.
    ///
    /// # Errors
    /// What [`read_release`] refuses.
    pub fn install(source: &Path, places: Places, date: String) -> Result<Self> {
        let version = read_release(source)?.version;
        let hub = Role::Hub.entry();
        Ok(Self::Install {
            request: InstallRequest {
                source: source.to_path_buf(),
                places,
                app_id: hub.app_id.unwrap_or("AtlasEngine.Hub").to_owned(),
                publisher: COMPANY.to_owned(),
                date,
                install_id: new_install_id(),
                adopt: false,
                take_association: false,
            },
            version,
        })
    }

    /// The uninstall of the install at `root`: a box for each group of its manifest, all ticked
    /// but the settings (section 12 of the design). Nothing is removed. `states` are the person's
    /// state folders ([`atlas_install::person_states`]).
    ///
    /// # Errors
    /// What [`read_manifest`] refuses.
    pub fn uninstall(
        root: &Path,
        states: Vec<PathBuf>,
        traces: Watch,
        parent: Option<PathBuf>,
    ) -> Result<Self> {
        let manifest = read_manifest(root)?;
        let rows = group_sizes(root, &manifest)
            .into_iter()
            .map(|(group, bytes)| Row {
                remove: group != Group::Settings,
                group,
                bytes,
            })
            .collect();
        // A recent list that cannot be read names no project; a project inside a folder that
        // goes is still found by the plan.
        let (recent, _) = RecentProjects::load(&root.join(STATE_DIR).join(RECENT_FILE));
        let projects = recent.entries().iter().map(|p| PathBuf::from(&p.path));
        Ok(Self::Uninstall {
            request: UninstallRequest {
                root: root.to_path_buf(),
                keep: Keep::nothing(),
                projects: projects.collect(),
                traces,
                states,
            },
            rows,
            parent,
        })
    }

    /// Whether there is something to do: an uninstall needs a ticked box.
    #[must_use]
    pub fn ready(&self) -> bool {
        match self {
            Self::Install { .. } => true,
            Self::Uninstall { rows, .. } => rows.iter().any(|row| row.remove),
        }
    }

    /// Does it, telling `report` how far it is. `adopt`: the person agreed to the folders an
    /// install would adopt.
    ///
    /// # Errors
    /// What [`atlas_install::install`] and [`atlas_install::uninstall`] refuse.
    pub fn run(
        &self,
        registry: &SharedRegistry,
        adopt: bool,
        report: &mut dyn FnMut(Progress),
    ) -> Result<Ended> {
        let mut registry = registry.lock().unwrap_or_else(PoisonError::into_inner);
        match self {
            Self::Install { request, .. } => {
                let request = InstallRequest {
                    adopt,
                    ..request.clone()
                };
                install_reporting(&request, &mut *registry, report)
                    .map(|done| Ended::Installed(Box::new(done)))
            }
            Self::Uninstall {
                request,
                rows,
                parent,
            } => {
                let mut request = request.clone();
                for row in rows.iter().filter(|row| !row.remove) {
                    request.keep = request.keep.with(row.group.clone());
                }
                if let Some(parent) = parent {
                    // One still running is named as a file that could not be removed.
                    let _ = wait_for_exit(parent, PARENT_WAIT);
                }
                uninstall_reporting(&request, &mut *registry, report)
                    .map(|done| Ended::Uninstalled(Box::new(done)))
            }
        }
    }
}

/// The run without a window (`--yes`): what `atlas install --yes` and `atlas uninstall --yes` do.
#[must_use]
pub fn run_quiet(task: &Task, registry: &SharedRegistry) -> Outcome {
    match task.run(registry, true, &mut |_| {}) {
        Ok(Ended::Installed(done)) => Outcome {
            code: 0,
            stdout: vec![format!("atlas setup: {} installed", done.version)],
            stderr: Vec::new(),
        },
        Ok(Ended::Uninstalled(done)) => {
            let mut stdout = vec![format!("atlas setup: {} bytes removed", done.plan.bytes)];
            let kept = done.plan.kept.iter();
            stdout.extend(kept.map(|group| format!("  kept {}", group.name())));
            let left = done.plan.left.iter();
            stdout.extend(left.map(|path| format!("  left {path} (not installed by Atlas)")));
            Outcome {
                code: u8::from(!done.finished()),
                stdout,
                stderr: done
                    .locked
                    .iter()
                    .map(|l| format!("  locked {l}"))
                    .collect(),
            }
        }
        Err(error) => refused(&error),
    }
}

/// The outcome of a run that was refused.
fn refused(error: &atlas_core::AtlasError) -> Outcome {
    let message = crate::viewport::render::coded_message(error);
    Outcome {
        code: 1,
        stdout: Vec::new(),
        stderr: message.lines().map(str::to_owned).collect(),
    }
}

/// The install folder for a folder the person chose: itself when it is new, empty, an install or
/// named as one, else an `Atlas` folder in it, so a folder with other files is never filled.
#[must_use]
pub fn install_folder(chosen: &Path) -> PathBuf {
    let named = chosen
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case(ROOT_NAME));
    let empty = std::fs::read_dir(chosen).map_or(true, |mut entries| entries.next().is_none());
    // A drive is never an install folder, however empty.
    let free = empty && chosen.parent().is_some();
    if named || free || chosen.join(SENTINEL_FILE).is_file() {
        chosen.to_path_buf()
    } else {
        chosen.join(ROOT_NAME)
    }
}

impl SetupOptions {
    /// The command line of the uninstaller's temporary copy: the uninstall of `root` with the
    /// same options, started by the program `exe`.
    #[must_use]
    pub fn for_copy(&self, root: &Path, exe: &Path) -> Vec<String> {
        let lang = match self.session.lang {
            Lang::En => "en",
            Lang::Es => "es",
        };
        let theme = match self.session.theme {
            ThemeChoice::Dark => "dark",
            ThemeChoice::Light => "light",
        };
        let mut args = vec!["--uninstall".to_owned()];
        for (name, value) in [
            ("--root", root.to_string_lossy().as_ref()),
            ("--from-copy", exe.to_string_lossy().as_ref()),
            ("--lang", lang),
            ("--theme", theme),
        ] {
            args.extend([name.to_owned(), value.to_owned()]);
        }
        if self.yes {
            args.push("--yes".to_owned());
        }
        args
    }
}

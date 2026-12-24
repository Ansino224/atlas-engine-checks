//! The one place where the Studio builds a process. On Windows every process it starts (the run
//! of Play, the probe of the runner, the Gate A chain's cargo and game, a project's Studio
//! started by the Hub) is created without a console window: the Studio is a Windows-subsystem
//! program with no console to share, so a console child would otherwise open a Terminal window
//! of its own. Its output still reaches the pipes the Studio reads. A test fails when another
//! source file builds a process (`child_tests`).

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;

use atlas_core::err;
use atlas_install::InstalledState;

use crate::cli::WindowOptions;
use crate::open::Show;
use crate::session::ThemeChoice;
use crate::shell::Studio;
use crate::strings::Lang;

/// `CREATE_NO_WINDOW`: a console program gets no console window.
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000; // fixed: the Windows process creation flag

/// A process to start by a path of any length, with no console window on Windows.
pub fn command(program: impl AsRef<OsStr>) -> Command {
    let mut command = atlas_core::process::command(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Starts the Studio of a project in a process of its own: what a Hub window does instead of
/// opening the project itself (beta-installer design section 2.3).
pub trait ProjectStarter {
    /// Starts the Studio of the project in `dir`, with its entry scene when `scene`.
    ///
    /// # Errors
    /// `ATL-STUDIO-0016` when the process does not start.
    fn start(&mut self, dir: &Path, scene: bool) -> atlas_core::Result<()>;

    /// Starts the Studio of the project in `dir`, showing `show` (`--open`).
    ///
    /// # Errors
    /// As [`ProjectStarter::start`].
    fn start_showing(&mut self, dir: &Path, show: &Show) -> atlas_core::Result<()>;
}

/// The real [`ProjectStarter`]: `atlas-studio --project <folder>` with the window options the
/// Hub was given (a test's hidden window and frame count, the state folder, the runner, a
/// language or theme other than the default). The Hub's script is its own.
#[derive(Clone, Debug)]
pub struct StudioProcess {
    program: PathBuf,
    /// The install folder of an installed Hub: the program is then chosen per project.
    install: Option<PathBuf>,
    forwarded: Vec<OsString>,
}

/// The Hub's folder in an install (beta-installer design section 3).
const HUB_FOLDER: &str = "hub"; // fixed: the layout of the beta installer, section 3

/// The Studio executable's file name on this system.
fn studio_exe() -> String {
    format!("atlas-studio{}", std::env::consts::EXE_SUFFIX)
}

impl StudioProcess {
    /// The Studio `program`, given the options the Hub window was started with.
    #[must_use]
    pub fn new(program: PathBuf, options: &WindowOptions) -> Self {
        let mut forwarded: Vec<OsString> = Vec::new();
        let mut pair = |flag: &str, value: OsString| forwarded.extend([flag.into(), value]);
        if options.session.lang == Lang::Es {
            pair("--lang", "es".into());
        }
        if options.session.theme == ThemeChoice::Light {
            pair("--theme", "light".into());
        }
        if let Some(state) = &options.state {
            pair("--state", state.into());
        }
        if let Some(runner) = &options.runner {
            pair("--runner", runner.into());
        }
        if options.hidden {
            forwarded.push("--hidden".into());
        }
        if let Some(frames) = options.frames {
            forwarded.extend(["--frames".into(), frames.to_string().into()]);
        }
        Self {
            program,
            install: None,
            forwarded,
        }
    }

    /// The Studio this executable starts ([`StudioProcess::for_exe`]), or `None` when this
    /// executable's path is unknown.
    #[must_use]
    pub fn this_hub(options: &WindowOptions) -> Option<Self> {
        let exe = std::env::current_exe().ok()?;
        Some(Self::for_exe(&exe, options))
    }

    /// The Studio a Hub at `exe` starts. An installed Hub (`<install>/hub/`, the install folder
    /// holding its `.atlas-root` sentinel) starts the Studio of an installed release
    /// (`engines/<version>/`, beta-installer design section 3), chosen when a project opens; any
    /// other place (a development build in `target/`) the Studio beside it.
    #[must_use]
    pub fn for_exe(exe: &Path, options: &WindowOptions) -> Self {
        let folder = exe.parent().unwrap_or(Path::new(""));
        let root = folder.parent().filter(|root| {
            folder.file_name() == Some(OsStr::new(HUB_FOLDER))
                && root.join(atlas_install::SENTINEL_FILE).is_file()
        });
        let mut process = Self::new(folder.join(studio_exe()), options);
        if let Some(root) = root {
            process.install = Some(root.to_path_buf());
        }
        process
    }

    /// The program it starts for a project that pins `pin` (an exact release or a line; `None`
    /// for no pin): in an install, `atlas-studio` of the release `installed.atl` names for it
    /// (`atlas_install::InstalledState::release_for`); otherwise the program it was given.
    ///
    /// # Errors
    /// `ATL-STUDIO-0017` when the install has no `installed.atl`, no release that fits, or no
    /// Studio in that release's folder; `ATL-INSTALL-0001` or a format error for a damaged
    /// `installed.atl`.
    pub fn program(&self, pin: Option<&str>) -> atlas_core::Result<PathBuf> {
        let Some(root) = &self.install else {
            return Ok(self.program.clone());
        };
        let wanted = pin.map_or_else(
            || "the default release".to_owned(),
            |pin| format!("release {pin}"),
        );
        let missing =
            |reason: String| err!(crate::errors::NO_ENGINE, wanted = wanted, reason = reason);
        let file = root.join(atlas_install::INSTALLED_FILE);
        let text = match std::fs::read_to_string(&file) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(missing(format!(
                    "{} is missing",
                    atlas_install::INSTALLED_FILE
                )));
            }
            Err(e) => return Err(missing(format!("{}: {e}", file.display()))),
        };
        let state = InstalledState::parse(atlas_install::INSTALLED_FILE, &text)?;
        let Some(release) = state.release_for(pin) else {
            let installed: Vec<&str> = state.releases.iter().map(|r| r.version.as_str()).collect();
            return Err(missing(if installed.is_empty() {
                "no release is installed".to_owned()
            } else {
                format!("the installed releases are {}", installed.join(", "))
            }));
        };
        let program = release.folder.on(root).join(studio_exe());
        if !program.is_file() {
            return Err(missing(format!(
                "the release {} has no {}",
                release.version,
                studio_exe()
            )));
        }
        Ok(program)
    }

    /// The arguments of the process for the project in `dir`.
    #[must_use]
    pub fn args(&self, dir: &Path) -> Vec<OsString> {
        self.args_showing(dir, &Show::Last)
    }

    /// [`StudioProcess::args`] with what the Studio shows.
    #[must_use]
    pub fn args_showing(&self, dir: &Path, show: &Show) -> Vec<OsString> {
        let mut args = vec![OsString::from("--project"), dir.into()];
        match show {
            Show::Last => {}
            Show::Scene(path) => args.extend(["--scene".into(), path.into()]),
            Show::File(path) => args.extend(["--select".into(), path.into()]),
        }
        args.extend(self.forwarded.iter().cloned());
        args
    }
}

impl ProjectStarter for StudioProcess {
    /// The process is not waited for: it outlives the Hub, which closes. Opening without the
    /// last scene is not carried over (the command line has no option for it, L-studio-100).
    /// A project names no engine yet (manifest version 1, L-project-08): it opens with the
    /// install's default release.
    fn start(&mut self, dir: &Path, _scene: bool) -> atlas_core::Result<()> {
        self.start_showing(dir, &Show::Last)
    }

    fn start_showing(&mut self, dir: &Path, show: &Show) -> atlas_core::Result<()> {
        let program = self.program(None)?;
        command(&program)
            .args(self.args_showing(dir, show))
            .spawn()
            .map(drop)
            .map_err(|e| {
                err!(
                    crate::errors::PROJECT_START,
                    folder = dir.display().to_string(),
                    reason = format!("{}: {e}", program.display())
                )
            })
    }
}

/// Opens `file` in its project's own Studio ([`crate::open::open_file`]), as a window started with
/// `options` would: what `--open` does.
///
/// # Errors
/// What [`crate::open::open_file`] refuses.
pub fn open(file: &Path, options: &WindowOptions) -> atlas_core::Result<()> {
    let mut studio = StudioProcess::this_hub(options).ok_or_else(|| {
        err!(
            crate::errors::PROJECT_START,
            folder = file.display().to_string(),
            reason = "the place of this program is not known"
        )
    })?;
    crate::open::open_file(file, &mut studio)
}

/// The processes a window started with `options` starts: Play's runner, and, for a window with
/// no project (the Hub), the Studio of each project it opens; and why the file the Hub was asked
/// for did not open.
pub fn wire(studio: &mut Studio, options: &WindowOptions) {
    if let Some(exe) = &options.runner {
        studio.set_launcher(Box::new(crate::play::ProcessLauncher::new(exe.clone())));
    }
    if !options.hidden {
        let prefs = options.state.as_deref();
        let prefs = prefs.map(|state| state.join(crate::prefs::PREFS_FILE));
        studio.shared_mut().editor = Some(crate::editor::of_person(prefs));
    }
    if options.project.is_none() {
        if let Some(hub) = StudioProcess::this_hub(options) {
            studio.set_hub(Box::new(hub));
        }
        if let Some(error) = &options.refused {
            studio.refuse(error);
        }
    }
}

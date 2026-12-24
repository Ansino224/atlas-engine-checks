//! The setup and the uninstaller on this machine: the one place of them that reads the
//! environment and writes the person's registry. No test calls [`run`].

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use atlas_cli::install_commands::process_install_variables;
use atlas_cli::Outcome;
use atlas_core::Result;
use atlas_install::{
    clean_up_later, copy_to_temp, date_of, person_states, start_copy, uninstall_check, Places,
    SetupPayload, SystemRegistry, Watch, SENTINEL_FILE,
};
use atlas_ui_text::TextBridge;

use super::{refused, run_quiet, view, SetupApp, SharedRegistry, Task};
use crate::cli::SetupOptions;
use crate::session::{Session, SessionOptions};
use crate::start::recent::full_path;

/// The start of the download's file name (`AtlasSetup-<version>.exe`).
const SETUP_NAME: &str = "atlassetup"; // fixed: the identity table's setup file, lower case

/// The arguments the program `exe` runs with: the person's `args`, with its own payload as the
/// release to install when it is a setup (it ends with one, or is named as one and lost it) and
/// `args` ask for no other work.
#[must_use]
pub fn arguments(exe: &Path, mut args: Vec<String>) -> Vec<String> {
    let other = ["--setup", "--uninstall", "--help", "-h"];
    if args.iter().any(|arg| other.contains(&arg.as_str())) {
        return args;
    }
    let named = exe.file_name().is_some_and(|name| {
        let name = name.to_string_lossy().to_lowercase();
        name.starts_with(SETUP_NAME)
    });
    // A trailer that does not fit its file is a damaged setup: its window says so.
    if named || !matches!(SetupPayload::find(exe), Ok(None)) {
        args.extend(["--setup".to_owned(), exe.to_string_lossy().into_owned()]);
    }
    args
}

/// Whether the program `exe` lies inside the install folder `root`: it then uninstalls from a
/// copy, because a running program cannot be removed.
pub(crate) fn inside(exe: &Path, root: &Path) -> bool {
    let real = |path: &Path| std::fs::canonicalize(path).unwrap_or_else(|_| full_path(path));
    real(exe).starts_with(real(root))
}

/// The install folder the Hub's copy `exe` belongs to (`<root>/hub/atlas-hub.exe`).
pub(crate) fn root_of(exe: &Path) -> Option<PathBuf> {
    let root = exe.parent()?.parent()?;
    let installed = root.join(SENTINEL_FILE).is_file();
    installed.then(|| root.to_path_buf())
}

/// The work `options` asks for on this machine, by the program `exe`.
fn task(options: &SetupOptions, exe: &Path) -> Result<Task> {
    let variables = process_install_variables();
    let var = |name: &str| {
        let found = variables.iter().find(|(known, _)| *known == name);
        found.map(|(_, value)| value.clone())
    };
    let root = options.root.as_deref().map(full_path);
    if options.uninstall {
        let places = Places::from_variables(root.or_else(|| root_of(exe)), &var)?;
        let app_data = PathBuf::from(var("APPDATA").unwrap_or_default());
        let traces = Watch::of(&places, &app_data);
        let local = var("LOCALAPPDATA")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
        let states = person_states(local.as_deref());
        return Task::uninstall(&places.root, states, traces, options.from_copy.clone());
    }
    let places = Places::from_variables(root, &var)?;
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let source = options.payload.as_deref().unwrap_or(exe);
    Task::install(&full_path(source), places, date_of(seconds))
}

/// Starts, with `start`, the copy of an uninstaller that runs from inside the install folder
/// (section 6 step 3), after the check of step 1 so that this program refuses itself while a Hub
/// or a Studio runs; this program then ends. `None` when this program can do the work itself.
pub(crate) fn handed_over(
    options: &SetupOptions,
    exe: &Path,
    task: &Task,
    start: &mut dyn FnMut(&[String]) -> Result<()>,
) -> Option<Result<()>> {
    let Task::Uninstall { request, .. } = task else {
        return None;
    };
    if options.from_copy.is_some() || options.screenshot.is_some() || !inside(exe, &request.root) {
        return None;
    }
    let args = options.for_copy(&request.root, exe);
    Some(uninstall_check(request).and_then(|()| start(&args)))
}

fn ended(code: u8) -> Outcome {
    Outcome {
        code,
        stdout: Vec::new(),
        stderr: Vec::new(),
    }
}

fn failed(message: &str) -> Outcome {
    Outcome {
        stderr: vec![format!("error: {message}")],
        ..ended(1)
    }
}

/// Runs `--setup` or `--uninstall` on this machine: quietly, as a picture, or in its window.
/// `text` makes the text system, only when there is something to draw.
#[must_use]
pub fn run(options: &SetupOptions, text: impl FnOnce() -> TextBridge) -> Outcome {
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(error) => return failed(&error.to_string()),
    };
    let task = task(options, &exe);
    let temp = std::env::temp_dir();
    let mut start = |args: &[String]| -> Result<()> {
        let copy = copy_to_temp(&exe, &temp)?;
        start_copy(&copy, args, &temp)
    };
    match task
        .as_ref()
        .map(|task| handed_over(options, &exe, task, &mut start))
    {
        Ok(Some(Ok(()))) => return ended(0),
        Ok(Some(Err(error))) => return refused(&error),
        Ok(None) | Err(_) => {}
    }
    let registry: SharedRegistry = Arc::new(Mutex::new(SystemRegistry));
    let outcome = if options.yes {
        match task {
            Ok(task) => run_quiet(&task, &registry),
            Err(error) => refused(&error),
        }
    } else {
        let session = session(options, task, registry, text());
        let shown = match &options.screenshot {
            Some(path) => picture(session, path),
            None => open(session, options),
        };
        shown.map_or_else(|message| failed(&message), ended)
    };
    // The copy's own folder goes after this program ended, whatever the person chose. Only a
    // folder named as a copy's is ever removed.
    if options.from_copy.is_some() {
        if let Some(folder) = exe.parent() {
            let _ = clean_up_later(folder);
        }
    }
    outcome
}

/// The session of the window `options` asks for.
fn session(
    options: &SetupOptions,
    task: Result<Task>,
    registry: SharedRegistry,
    text: TextBridge,
) -> Session<SetupApp> {
    let scale = options.session.scale;
    let (width, height) = view::window_size(task.as_ref().ok());
    let physical = |side: u32| (f64::from(side) * scale).round() as u32;
    let start = SessionOptions {
        size: (physical(width), physical(height)),
        ..options.session
    };
    let mut app = SetupApp::new(task, registry, options.session.lang, options.session.theme);
    if options.uninstall {
        app.set_uninstall();
    }
    Session::with_app(text, &start, app)
}

/// Writes the window as it opens to `path`; nothing is installed or removed.
fn picture(mut session: Session<SetupApp>, path: &Path) -> std::result::Result<u8, String> {
    session.app_mut().hold_still();
    session.settle();
    std::fs::write(path, session.png())
        .map(|()| 0)
        .map_err(|error| format!("cannot write {}: {}", path.display(), error.kind()))
}

#[cfg(feature = "window")]
fn open(session: Session<SetupApp>, options: &SetupOptions) -> std::result::Result<u8, String> {
    super::window::run(session, options)
}

#[cfg(not(feature = "window"))]
fn open(_: Session<SetupApp>, _: &SetupOptions) -> std::result::Result<u8, String> {
    Err("this build has no window; use --yes or --screenshot".to_owned())
}

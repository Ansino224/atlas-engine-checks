//! The runner contract of an exported game (build-system design, section 6.2), shared by the
//! prebuilt runner (`atlas-runner`) and a native project's own binary ([`project_main`] takes
//! this path when it is given a pack):
//!
//! 1. **The content** is the pack `--pack <file>`, else `<exe stem>.atlaspack` beside the
//!    executable; nothing else of the project is read ([`PackSource`]).
//! 2. **Checks before the run:** the pack's layout and hashes, a newer pack version
//!    (`ATL-FORMAT-0007`), every engine feature it needs (`ATL-PACK-0005`), a tick rate a
//!    run can have (`ATL-PACK-0010`). The run takes the pack's seed and tick rate.
//! 3. **Writes** go to the user's data folder only (`<user>/<project>/saves`, `reports`, `logs`:
//!    every run writes a log; before the project is read its name is the pack's).
//! 4. **Command line:** no option plays in a window; `--headless [--frames N] [--result]` runs
//!    N ticks ([`DEFAULT_FRAMES`] without `--frames`) and with `--result` ends with
//!    `atlas runner: <ticks> ticks, result <hash>` (the hash `atlas run` prints for the same
//!    project); `--version` prints the engine version and the pack version it reads. Exit codes
//!    0 (ran), 1 (the game failed), 2 (it could not start).
//! 5. **A failure the person sees:** a run in a window that cannot start, or that an error ends,
//!    shows one message (a sentence, the code, the log). Never with `--headless` (so never under
//!    `atlas export --verify`), with `--frames` (a tool's run) or for a wrong command line.
//!
//! [`project_main`]: crate::project_main

use std::ffi::OsString;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use atlas_assets::errors::NO_USER_FOLDER;
use atlas_assets::PACK_VERSION;
use atlas_core::{err, AtlasError, LogLine, LogTail, Result};
use atlas_platform::Dialogs;
use atlas_project::errors::PROJECT_IO;

use crate::content::{user_base_reason, PackSource, Writes};
use crate::project::{run_source, Project, ProjectRun, RunReport};
use crate::project_main::{run_loaded_reported, RunArgs, DEFAULT_FRAMES, ERROR_PREFIX};
use crate::report::{now_s, panic_text, LOG_LINES};
use crate::shown_failure;

/// The extension of a pack beside its executable.
pub const PACK_EXTENSION: &str = "atlaspack"; // fixed: build-system design section 6.2, contract item 1
/// The engine version a runner prints with `--version`.
pub(crate) const ENGINE_VERSION: &str = env!("CARGO_PKG_VERSION"); // fixed: the version of the engine build

/// The arguments of a runner.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunnerArgs {
    /// The pack to play, instead of the one beside the executable.
    pub pack: Option<PathBuf>,
    /// Run without a window.
    pub headless: bool,
    /// Ticks to run (frames of a window run).
    pub frames: Option<u64>,
    /// End a headless run with the result line.
    pub result: bool,
    /// Print the versions and stop.
    pub version: bool,
}

/// Reads `[--pack <file>] [--headless] [--frames N] [--result] [--version]`.
///
/// # Errors
/// `InvalidArgument` naming the bad argument.
pub fn parse_runner_args(args: &[String]) -> Result<RunnerArgs> {
    let mut out = RunnerArgs::default();
    let mut args = args.iter().map(String::as_str);
    let bad = |reason: String| AtlasError::InvalidArgument(reason);
    while let Some(arg) = args.next() {
        match arg {
            "--headless" => out.headless = true,
            "--result" => out.result = true,
            "--version" => out.version = true,
            "--pack" => match args.next() {
                Some(file) if !file.starts_with('-') => out.pack = Some(PathBuf::from(file)),
                _ => return Err(bad("`--pack` needs a file".into())),
            },
            "--frames" => match args.next().and_then(|n| n.parse::<u64>().ok()) {
                Some(n) => out.frames = Some(n),
                None => return Err(bad("`--frames` needs a whole number".into())),
            },
            other => return Err(bad(format!("`{other}` is not an option of the runner"))),
        }
    }
    Ok(out)
}

/// What a runner learns from its process: its executable and the user's data folder (or why
/// there is none).
#[derive(Clone, Debug)]
pub struct RunnerEnv {
    /// The runner's executable (its pack is `<stem>.atlaspack` beside it).
    pub exe: PathBuf,
    /// The folder that holds one data folder per game, or the reason it cannot be found.
    pub user_base: std::result::Result<PathBuf, String>,
}

/// The pack a runner plays: the one `--pack` names, else `<exe stem>.atlaspack` beside `exe`.
#[must_use]
pub fn pack_path(args: &RunnerArgs, exe: &Path) -> PathBuf {
    args.pack
        .clone()
        .unwrap_or_else(|| exe.with_extension(PACK_EXTENSION))
}

/// Opens and checks the pack `file`, and loads its run writing to the user's data folder.
fn start(file: &Path, env: &RunnerEnv, setup: impl FnOnce(&mut Project)) -> Result<ProjectRun> {
    let bytes = std::fs::read(file).map_err(|e| {
        err!(
            PROJECT_IO,
            action = "read",
            path = file.display(),
            reason = e
        )
    })?;
    let pack = PackSource::open(&file.display().to_string(), bytes)?;
    pack.check_runtime()?;
    let base = env
        .user_base
        .clone()
        .map_err(|reason| err!(NO_USER_FOLDER, reason = reason))?;
    run_source(Arc::new(pack), &Writes::User(base), setup)
}

/// A runner from its command line: every line goes to `out`; a failure is a message over `dialogs`
/// when the run is a person's (contract item 5) and, always, one line starting
/// with `error: `. Returns the exit code: 0 ran, 1 the game failed, 2 it could not start.
pub fn run_runner(
    args: &[String],
    env: &RunnerEnv,
    dialogs: &mut Dialogs,
    setup: impl FnOnce(&mut Project),
    out: &mut dyn FnMut(String),
) -> u8 {
    let args = match parse_runner_args(args) {
        Ok(args) => args,
        Err(error) => {
            out(format!("{ERROR_PREFIX}{error}"));
            return 2;
        }
    };
    if args.version {
        out(format!(
            "atlas runner {ENGINE_VERSION}, pack version {PACK_VERSION}"
        ));
        return 0;
    }
    if !args.headless && !cfg!(feature = "window") {
        out(format!(
            "{ERROR_PREFIX}{}",
            AtlasError::InvalidArgument(
                "this runner was built without a window: run it with `--headless`".into(),
            )
        ));
        return 2;
    }
    run_parsed(&args, env, dialogs, setup, play, out)
}

/// The run itself, in a window or headless as `args` say.
fn play(run: ProjectRun, args: &RunArgs, out: &mut dyn FnMut(String)) -> Result<Option<RunReport>> {
    run_loaded_reported(run, args, &mut || None, &mut |_| {}, out)
}

/// [`run_runner`] with its arguments read, the run being `play` (a test has no window).
pub(crate) fn run_parsed(
    args: &RunnerArgs,
    env: &RunnerEnv,
    dialogs: &mut Dialogs,
    setup: impl FnOnce(&mut Project),
    play: impl FnOnce(ProjectRun, &RunArgs, &mut dyn FnMut(String)) -> Result<Option<RunReport>>,
    out: &mut dyn FnMut(String),
) -> u8 {
    let pack = pack_path(args, &env.exe);
    // A window opens while the models of the scene load (BL-2); a headless run loads in place.
    let windowed = !args.headless;
    let setup = |project: &mut Project| {
        setup(project);
        if windowed {
            project.load_in_background();
        }
    };
    let loaded =
        catch_unwind(AssertUnwindSafe(|| start(&pack, env, setup))).unwrap_or_else(|payload| {
            let reason = panic_text(payload.as_ref());
            Err(AtlasError::Internal(format!("the load panicked: {reason}")))
        });
    // An export names the pack by the project: the same log folder when the project is not read.
    let game = match &loaded {
        Ok(run) => run.name().to_owned(),
        Err(_) => pack
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default(),
    };
    let tail = Arc::new(match shown_failure::open_log(&env.user_base, &game) {
        Some(file) => LogTail::with_file(LOG_LINES, file),
        None => LogTail::new(LOG_LINES),
    });
    let run_args = RunArgs {
        frames: match (args.frames, args.headless) {
            (None, true) => Some(DEFAULT_FRAMES),
            (frames, _) => frames,
        },
        window: !args.headless,
        ..RunArgs::default()
    };
    let (started, result) = match loaded {
        Ok(mut run) => {
            run.tail = Some(Arc::clone(&tail));
            (true, play(run, &run_args, out))
        }
        Err(error) => (false, Err(error)),
    };
    let error = match result {
        Ok(report) => {
            if let (true, Some(report)) = (args.result, report) {
                out(format!(
                    "atlas runner: {} ticks, result {}",
                    report.ticks, report.hash
                ));
            }
            return 0;
        }
        Err(error) => error,
    };
    let line = format!("{ERROR_PREFIX}{error}");
    let mut logged = LogLine::run_line(now_s(), &line);
    logged.code = error.code().to_string();
    if let Some(span) = error.to_diagnostic().span {
        // The file of the project, for the creator who is sent the log.
        logged.source = format!("{} byte {}", span.file, span.start);
    }
    tail.push(logged);
    out(line);
    if !args.headless && args.frames.is_none() {
        let log = tail.log_path();
        let failed = (&error, started);
        if let Err(hidden) = shown_failure::show(dialogs, &game, &pack, failed, log.as_deref()) {
            let line = format!("{ERROR_PREFIX}{hidden}");
            tail.push(LogLine::run_line(now_s(), &line));
        }
    }
    if started {
        1
    } else {
        2
    }
}

/// The message box of the system; none in a build without a window.
fn process_dialogs() -> Dialogs {
    #[cfg(feature = "window")]
    return atlas_platform::message_dialogs();
    #[cfg(not(feature = "window"))]
    return Dialogs::default();
}

/// The user's data folder of this process (see [`user_base_folder`](crate::user_base_folder)).
fn process_user_base() -> std::result::Result<PathBuf, String> {
    user_base_reason(&|name: &str| -> Option<OsString> { std::env::var_os(name) })
}

/// The process side of a runner: the executable, the user's data folder, and the lines printed
/// (failures on standard error).
pub(crate) fn runner_process(args: &[String], setup: impl FnOnce(&mut Project)) -> ExitCode {
    let env = RunnerEnv {
        exe: std::env::current_exe().unwrap_or_default(),
        user_base: process_user_base(),
    };
    let code = run_runner(args, &env, &mut process_dialogs(), setup, &mut |line| {
        if line.starts_with(ERROR_PREFIX) {
            eprintln!("{line}"); // api-style: allow(print) a runner reports failures on stderr
        } else {
            println!("{line}"); // api-style: allow(print) a runner reports its run on stdout
        }
    });
    ExitCode::from(code)
}

/// The `main` of the prebuilt runner: [`run_runner`] over the process arguments with the
/// project registering nothing beyond `setup` (a data project: `|_| {}`).
pub fn runner_main(setup: impl FnOnce(&mut Project)) -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    runner_process(&args, setup)
}

/// Whether this is the build of a native project's export, which compiles with
/// `--cfg atlas_native_export` (`atlas_cli::shipped::NATIVE_EXPORT_FLAG`); no other build does.
#[expect(
    unexpected_cfgs,
    reason = "the export of a native project gives it to the compiler"
)]
pub(crate) const NATIVE_EXPORT: bool = cfg!(atlas_native_export); // fixed: decided by the build

/// Whether a project binary started with `args` from `exe` plays a pack: `--pack` is given, or no
/// argument names a folder and it is `exported` or `<exe stem>.atlaspack` sits beside it. So an
/// export whose pack is missing fails as a runner, where the person sees it.
pub(crate) fn wants_pack(args: &[String], exe: &Path, exported: bool) -> bool {
    if args.iter().any(|a| a == "--pack") {
        return true;
    }
    let names_folder = args.iter().any(|a| Path::new(a).is_dir());
    !names_folder && (exported || exe.with_extension(PACK_EXTENSION).is_file())
}

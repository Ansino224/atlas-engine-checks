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
//! 6. **A panic on any thread** is a report in `reports` and that message: the `main` of a game
//!    installs the one panic hook of its process ([`PanicReports`]); [`run_runner`] and the other
//!    library entries install none.
//! 7. **An end no hook sees** (a stack overflow, an abort, a native crash) is a report and the
//!    message too: the process a person starts is the [`watcher`](crate::watcher), and the game is
//!    the same program started again by it. `--no-watch` (a debugger) or the project's
//!    `runtime.crash_watcher: false` plays in one process; `--watch` watches a tool's run.
//!
//! [`project_main`]: crate::project_main

use std::ffi::OsString;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use atlas_assets::errors::NO_USER_FOLDER;
use atlas_assets::{PackFile, PACK_VERSION};
use atlas_core::{err, AtlasError, LogLine, LogTail, Result};
use atlas_platform::Dialogs;
use atlas_project::errors::PROJECT_IO;
use atlas_project::{Manifest, MANIFEST_FILE};

use crate::content::{user_base_reason, user_reports, user_root, PackSource, Writes};
use crate::project::{run_source, Project, ProjectRun, RunReport};
use crate::project_main::{run_loaded_reported, RunArgs, DEFAULT_FRAMES, ERROR_PREFIX};
use crate::report::{now_s, panic_text, PanicReports, Reports, LOG_LINES};
use crate::shown_failure::{self, Crash};
use crate::watcher;

/// The extension of a pack beside its executable.
pub const PACK_EXTENSION: &str = "atlaspack"; // fixed: build-system design section 6.2, contract item 1
/// The engine version a runner prints with `--version`.
pub(crate) const ENGINE_VERSION: &str = env!("CARGO_PKG_VERSION"); // fixed: the version of the engine build

/// The arguments of a runner.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is one independent switch of the command line"
)]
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
    /// Whether a second process reports a crash; without it a person's run is watched when the
    /// project does not say no.
    pub watch: Option<bool>,
    /// This is the game of a watcher, which alone gives `--watched`.
    pub watched: bool,
}

impl RunnerArgs {
    /// Whether a person plays: in a window, for as long as they want. Only they see messages.
    #[must_use]
    pub fn is_a_persons(&self) -> bool {
        !self.headless && self.frames.is_none()
    }
}

/// Reads `[--pack <file>] [--headless] [--frames N] [--result] [--version] [--watch | --no-watch]`.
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
            "--watch" => out.watch = Some(true),
            "--no-watch" => out.watch = Some(false),
            watcher::WATCHED => out.watched = true,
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

/// The name of a game before its project is read: an export names the pack by the project.
pub(crate) fn pack_name(pack: &Path) -> String {
    pack.file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The name of the data folder of the game of `pack` before its project is loaded, or when it is
/// not: the id its manifest gives (RR-26), else the name of the pack.
pub(crate) fn pack_folder(pack: &Path) -> String {
    let id = || {
        let bytes = PackFile::open(pack).ok()?.read(MANIFEST_FILE).ok()??;
        let text = String::from_utf8(bytes).ok()?;
        Manifest::parse(MANIFEST_FILE, &text).ok()?.id
    };
    id().unwrap_or_else(|| pack_name(pack))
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
    run_command(args, env, None, dialogs, setup, play, out)
}

/// [`run_runner`] as the `main` of a game: the process gets the panic hook of contract item 6.
pub(crate) fn play_process(
    args: &[String],
    env: &RunnerEnv,
    dialogs: &mut Dialogs,
    setup: impl FnOnce(&mut Project),
    play: impl FnOnce(ProjectRun, &RunArgs, &mut dyn FnMut(String)) -> Result<Option<RunReport>>,
    out: &mut dyn FnMut(String),
) -> u8 {
    let panics = Arc::new(PanicReports::default());
    panics.install();
    run_command(args, env, Some(panics), dialogs, setup, play, out)
}

/// [`run_runner`], the run being `play` and the panics of the process going to `panics`.
fn run_command(
    args: &[String],
    env: &RunnerEnv,
    panics: Option<Arc<PanicReports>>,
    dialogs: &mut Dialogs,
    setup: impl FnOnce(&mut Project),
    play: impl FnOnce(ProjectRun, &RunArgs, &mut dyn FnMut(String)) -> Result<Option<RunReport>>,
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
    // A test gives a `play` that needs no window, so it runs with this feature or without it.
    if !args.headless && !cfg!(any(feature = "window", test)) {
        out(format!(
            "{ERROR_PREFIX}{}",
            AtlasError::InvalidArgument(
                "this runner was built without a window: run it with `--headless`".into(),
            )
        ));
        return 2;
    }
    run_pack(&args, env, panics, dialogs, setup, play, out)
}

/// The run itself, in a window or headless as `args` say.
fn play(run: ProjectRun, args: &RunArgs, out: &mut dyn FnMut(String)) -> Result<Option<RunReport>> {
    run_loaded_reported(run, args, &mut || None, &mut |_| {}, out)
}

/// [`run_runner`] with its arguments read, the run being `play` (a test has no window).
#[cfg(test)]
pub(crate) fn run_parsed(
    args: &RunnerArgs,
    env: &RunnerEnv,
    dialogs: &mut Dialogs,
    setup: impl FnOnce(&mut Project),
    play: impl FnOnce(ProjectRun, &RunArgs, &mut dyn FnMut(String)) -> Result<Option<RunReport>>,
    out: &mut dyn FnMut(String),
) -> u8 {
    run_pack(args, env, None, dialogs, setup, play, out)
}

/// Plays the pack `args` name, and says and shows how it failed.
fn run_pack(
    args: &RunnerArgs,
    env: &RunnerEnv,
    panics: Option<Arc<PanicReports>>,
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
    if let Some(panics) = &panics {
        early_reports(panics, env, &pack);
    }
    let loaded =
        catch_unwind(AssertUnwindSafe(|| start(&pack, env, setup))).unwrap_or_else(|payload| {
            let reason = panic_text(payload.as_ref());
            Err(AtlasError::Internal(format!("the load panicked: {reason}")))
        });
    // An export names the pack by the project: the same name and folder when it is not loaded.
    let (game, folder, reports) = match &loaded {
        Ok(run) => (
            run.name().to_owned(),
            run.data.game.clone(),
            run.report_settings,
        ),
        Err(_) => (
            pack_name(&pack),
            pack_folder(&pack),
            atlas_project::ProjectReports::default(),
        ),
    };
    let tail = Arc::new(match shown_failure::open_log(&env.user_base, &folder) {
        Some(file) => LogTail::with_file(LOG_LINES, file),
        None => LogTail::new(LOG_LINES),
    });
    if args.watched {
        let log = tail.log_path();
        watcher::tell((&game, &folder), reports.keep, log.as_deref());
    }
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
            run.a_persons = args.is_a_persons();
            run.panics.clone_from(&panics);
            if run.a_persons {
                run.keep_player_settings();
            }
            let settings = run.player_settings();
            let played = play(run, &run_args, out);
            if let Some(line) = settings.save() {
                tail.push(LogLine::run_line(now_s(), &line));
                out(line);
            }
            (true, played)
        }
        Err(error) => (false, Err(error)),
    };
    // What the threads of the game left, when one panicked; and whether a person is to know.
    let broken = panics.filter(|panics| panics.any());
    let person = args.is_a_persons();
    let error = match result {
        Ok(report) => {
            if let (true, Some(report)) = (args.result, report) {
                out(format!(
                    "atlas runner: {} ticks, result {}",
                    report.ticks, report.hash
                ));
            }
            if person && broken.is_some() {
                show_end(dialogs, &game, &pack, None, broken.as_deref(), &tail);
            }
            // The log was there for what might have ended the game (`reports.log_every_run`).
            if !reports.log_every_run && broken.is_none() && tail.drop_quiet_file() {
                if let Ok(base) = &env.user_base {
                    // Only an empty folder goes.
                    let _ = std::fs::remove_dir(user_root(base, &folder));
                }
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
    if person {
        let failed = Some((&error, started));
        show_end(dialogs, &game, &pack, failed, broken.as_deref(), &tail);
        if args.watched {
            watcher::tell_shown();
        }
    }
    shown_failure::exit_code(&error, started)
}

/// Where the panics of a game go until its project is loaded: its settings and its log are not
/// known yet.
fn early_reports(panics: &PanicReports, env: &RunnerEnv, pack: &Path) {
    if let Ok(base) = &env.user_base {
        let keep = atlas_project::ProjectReports::default().keep;
        let folder = user_reports(base, &pack_folder(pack));
        let tail = Arc::new(LogTail::new(1));
        panics.write_to(Arc::new(Reports::at(&folder, keep, tail)));
    }
}

/// Tells the person how the game ended: the error that ended it, if one `failed` it (and whether it
/// had started), and the panics of its threads, if it is `broken`. A message that cannot be shown
/// is a line of the log.
fn show_end(
    dialogs: &mut Dialogs,
    game: &str,
    pack: &Path,
    failed: Option<(&AtlasError, bool)>,
    broken: Option<&PanicReports>,
    tail: &LogTail,
) {
    let (report, log) = (broken.and_then(PanicReports::folder), tail.log_path());
    let places = (report.as_deref(), log.as_deref());
    let shown = match failed {
        None => shown_failure::show_crash(dialogs, game, Crash::Part, None, places),
        Some((error, _)) if broken.is_some() && !shown_failure::is_graphics(error) => {
            let code = error.code().to_string();
            shown_failure::show_crash(dialogs, game, Crash::Stopped, Some(&code), places)
        }
        Some(failed) => shown_failure::show(dialogs, game, pack, failed, log.as_deref()),
    };
    if let Err(hidden) = shown {
        let line = format!("{ERROR_PREFIX}{hidden}");
        tail.push(LogLine::run_line(now_s(), &line));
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

/// Prints a line of the run, a failure on standard error. A reader that is gone never ends a game.
fn print(line: String) {
    use std::io::Write as _;
    let line = line + "\n";
    let _ = if line.starts_with(ERROR_PREFIX) {
        std::io::stderr().write_all(line.as_bytes())
    } else {
        std::io::stdout().write_all(line.as_bytes())
    };
}

/// The process side of a runner: the executable, the user's data folder, and the lines printed
/// (failures on standard error).
pub(crate) fn runner_process(args: &[String], setup: impl FnOnce(&mut Project)) -> ExitCode {
    let env = RunnerEnv {
        exe: std::env::current_exe().unwrap_or_default(),
        user_base: process_user_base(),
    };
    if let Ok(parsed) = parse_runner_args(args) {
        if watcher::wanted(&parsed, &pack_path(&parsed, &env.exe)) {
            let game = watcher::game_command(&env.exe, std::env::args_os().skip(1));
            let place = watcher::Place::of(&parsed, &env);
            let ended = watcher::watch(game, &place, &mut process_dialogs(), std::io::stderr());
            // A game that does not start again (a security program refuses it) plays here.
            if let Ok(code) = ended {
                // The whole code of the system: an `ExitCode` has one byte.
                std::process::exit(code);
            }
        } else if parsed.watched {
            watcher::start_beats();
        }
    }
    let code = play_process(args, &env, &mut process_dialogs(), setup, play, &mut print);
    ExitCode::from(code)
}

/// The arguments of this process; one that is not text is kept as near as text gets.
pub(crate) fn process_args() -> Vec<String> {
    let args = std::env::args_os().skip(1);
    args.map(|a| a.to_string_lossy().into_owned()).collect()
}

/// The `main` of the prebuilt runner: [`run_runner`] over the process arguments with the
/// project registering nothing beyond `setup` (a data project: `|_| {}`).
pub fn runner_main(setup: impl FnOnce(&mut Project)) -> ExitCode {
    runner_process(&process_args(), setup)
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

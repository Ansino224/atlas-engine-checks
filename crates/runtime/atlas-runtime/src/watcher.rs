//! The crash watcher (runtime robustness, section 7): the program of a game a person starts is a
//! small process that starts the same program again as the game and waits for it. A game that a
//! panic hook cannot save (a stack overflow, an abort, an access violation in a driver) leaves its
//! end to the watcher, which writes a report in the game's `reports` folder and shows the message.
//! Nothing is sent anywhere.
//!
//! **What passes between them** is the standard error of the game, read by the watcher and passed
//! on to its own. The game adds to it what the watcher takes out again: a zero byte every second
//! ([`start_beats`]), and lines that start with the byte 1 ([`tell`], [`tell_shown`]). The beat is
//! how a game learns that its watcher was ended (the pipe is closed): it ends too, so who stops the
//! program it started stops the game. Standard input is not used for that: a thread that waits for
//! it can hold up the start of a library that looks at it. Standard output and input are the
//! watcher's own, handed down.
//!
//! **What is a crash** is the end code ([`crash_name`]): an error status of Windows or a signal of
//! a fault. The codes 0, 1 and 2 of a runner were said by the game itself, and one ended by the
//! person (the task manager, a closed console) is no crash. The exit code is always passed on.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::io::{Read as _, Seek as _, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use atlas_assets::PackFile;
use atlas_core::LogTail;
use atlas_platform::Dialogs;
use atlas_project::{report_settings_of, Manifest, ProjectReports, MANIFEST_FILE};

use crate::content::{user_logs, user_reports};
use crate::report::{Report, ReportKind, Reports, LOG_LINES};
use crate::runner_main::{pack_folder, pack_name, pack_path, RunnerArgs, RunnerEnv};
use crate::shown_failure::{show_crash, Crash};

/// The option that makes a runner the game of its watcher.
pub(crate) const WATCHED: &str = "--watched"; // fixed: internal, only the watcher gives it
/// The byte of a beat.
const BEAT: u8 = 0; // fixed: never in a text
/// The byte before what a game tells its watcher, to the end of the line.
const TOLD: u8 = 1; // fixed: never in a text
/// The time between two beats.
const BEAT_EVERY: Duration = Duration::from_secs(1); // fixed: a game outlives its watcher by a second at most, for some microseconds of work
/// How long the watcher waits for the last bytes of a game that ended: something it started may
/// hold the same standard error for hours.
const LAST_BYTES: Duration = Duration::from_secs(1); // fixed: they are in the pipe already
/// The most bytes of the end of its standard error a report keeps.
const WORDS: usize = 8 * 1024; // fixed: the last screens of a console
/// The most bytes of one message to the watcher.
const MESSAGE: usize = 4 * 1024; // fixed: a name, a number and a file name
/// The most bytes read of the end of a log.
const LOG_TAIL: u64 = 128 * 1024; // fixed: the lines of a report, however long most of them are
/// The memory of the thread that reads.
const STACK: usize = 128 * 1024; // fixed: a loop over one buffer; the watcher is to be small
/// What the standard library says before it aborts for want of memory.
const NO_MEMORY: &str = "memory allocation of "; // fixed: the words of Rust's `handle_alloc_error`

/// The ends of Windows a person can look up, by status code.
#[cfg(any(not(unix), test))]
pub(crate) const CRASH_CODES: &[(u32, &str)] = &[
    (0x8000_0003, "a breakpoint"),
    (0xC000_0005, "access violation"),
    (0xC000_0006, "a file in use could not be read"),
    (0xC000_0017, "out of memory"),
    (0xC000_001D, "illegal instruction"),
    (0xC000_0094, "integer division by zero"),
    (0xC000_00FD, "stack overflow"),
    (0xC000_0135, "a library is missing"),
    (0xC000_0142, "a library did not start"),
    (0xC000_0374, "heap corruption"),
    (0xC000_0409, "abort"),
    (0xE06D_7363, "a C++ exception"),
]; // fixed: the NTSTATUS values of the system

/// Error statuses of a program that a person or the system ended: Ctrl+C or a closed console, a
/// window that did not respond, and the code most tools end a process with.
#[cfg(any(not(unix), test))]
const ENDED: [u32; 3] = [0xC000_013A, 0xCFFF_FFFF, 0xFFFF_FFFF]; // fixed: the values of the system

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the end code of a game says when it is a crash: its name and the number.
#[cfg(any(not(unix), test))]
pub(crate) fn crash_name(code: i32) -> Option<String> {
    let code = code.cast_unsigned();
    if code < 0x8000_0000 || ENDED.contains(&code) {
        return None;
    }
    let known = CRASH_CODES.iter().find(|(known, _)| *known == code);
    let name = known.map_or("a system error", |(_, name)| name);
    Some(format!("{name} (0x{code:08X})"))
}

/// The exit code of a game and, when it crashed, what its end was.
#[cfg(not(unix))]
fn end_of(status: ExitStatus) -> (i32, Option<String>) {
    let code = status.code().unwrap_or(1);
    (code, crash_name(code))
}

/// The exit code of a game (as a shell gives it: 128 and the signal) and, when it crashed, what
/// its end was. A signal sent from outside is a person or the system.
#[cfg(unix)]
fn end_of(status: ExitStatus) -> (i32, Option<String>) {
    use std::os::unix::process::ExitStatusExt as _;
    let Some(signal) = status.signal() else {
        return (status.code().unwrap_or(1), None);
    };
    let from_outside = [1, 2, 9, 13, 15].contains(&signal);
    let name = (!from_outside).then(|| status.to_string());
    (128 + signal, name)
}

/// Whether the project of `pack` wants the watcher (`runtime.crash_watcher`). Yes when it cannot
/// be read: the game says why.
fn project_wants(pack: &Path) -> bool {
    let read = || -> Option<bool> {
        let mut pack = PackFile::open(pack).ok()?;
        let mut text = |path: &str| String::from_utf8(pack.read(path).ok()??).ok();
        let manifest = Manifest::parse(MANIFEST_FILE, &text(MANIFEST_FILE)?).ok()?;
        let settings = text(&manifest.settings)?;
        let settings = report_settings_of(&manifest.settings, &settings).ok()?;
        Some(settings.crash_watcher)
    };
    read().unwrap_or_else(|| ProjectReports::default().crash_watcher)
}

/// Whether the runner started with `args` is to watch its game: a run of a person is, unless its
/// project or `--no-watch` says no; a run of a tool only with `--watch`.
pub(crate) fn wanted(args: &RunnerArgs, pack: &Path) -> bool {
    if args.watched || args.version {
        return false;
    }
    args.watch
        .unwrap_or_else(|| args.is_a_persons() && project_wants(pack))
}

/// The game of the watcher `exe` that was started with `args`.
pub(crate) fn game_command(exe: &Path, args: impl Iterator<Item = OsString>) -> Command {
    let mut command = atlas_core::process::command(exe);
    command.args(args).arg(WATCHED);
    command
}

/// Where a report goes and who reads the message, until the game says its name.
#[derive(Clone, Debug)]
pub(crate) struct Place {
    /// As [`RunnerEnv::user_base`].
    pub(crate) user_base: Result<PathBuf, String>,
    /// Its name.
    pub(crate) game: String,
    /// The name of its data folder.
    pub(crate) folder: String,
    /// Whether a person started it.
    pub(crate) person: bool,
}

impl Place {
    /// The place of the game of `args`: named by its pack, as an export names it by its project.
    pub(crate) fn of(args: &RunnerArgs, env: &RunnerEnv) -> Self {
        let pack = pack_path(args, &env.exe);
        Self {
            user_base: env.user_base.clone(),
            game: pack_name(&pack),
            folder: pack_folder(&pack),
            person: args.is_a_persons(),
        }
    }
}

/// What a game told its watcher of itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Game {
    /// Its name.
    pub(crate) name: String,
    /// The name of its data folder.
    pub(crate) folder: String,
    /// The reports it keeps (`reports.keep`).
    pub(crate) keep: usize,
    /// The file name of its log.
    pub(crate) log: Option<String>,
}

/// The line that says the game is `name` with its data in `folder`, keeps `keep` reports and writes
/// the log file `log`.
pub(crate) fn told((name, folder): (&str, &str), keep: usize, log: Option<&Path>) -> Vec<u8> {
    let log = log.and_then(Path::file_name).unwrap_or_default();
    let mut line = vec![TOLD];
    let log = log.to_string_lossy();
    line.extend(format!("game\t{keep}\t{log}\t{folder}\t{name}\n").bytes());
    line
}

/// Tells the watcher of this process what [`told`] says. A watcher that is gone is the business of
/// the beats.
pub(crate) fn tell(game: (&str, &str), keep: usize, log: Option<&Path>) {
    let _ = std::io::stderr().write_all(&told(game, keep, log));
}

/// Tells the watcher of this process that the person read how the game failed.
pub(crate) fn tell_shown() {
    let _ = std::io::stderr().write_all(&[&[TOLD], b"shown\n".as_slice()].concat());
}

/// Starts the beats of a watched game: this process ends within a second of its watcher.
pub(crate) fn start_beats() {
    let beats = || loop {
        if std::io::stderr().write_all(&[BEAT]).is_err() {
            std::process::exit(1);
        }
        std::thread::sleep(BEAT_EVERY);
    };
    // Without the thread the game plays all the same; only the end of its watcher is missed.
    let _ = std::thread::Builder::new()
        .name("atlas-watched".to_owned())
        .spawn(beats);
}

/// What the watcher hears of the standard error of its game.
#[derive(Debug, Default)]
pub(crate) struct Ear {
    /// The message being told, after its first byte.
    message: Option<Vec<u8>>,
    game: Option<Game>,
    shown: bool,
    words: VecDeque<u8>,
    /// Whether the start of `words` was dropped.
    cut: bool,
}

impl Ear {
    /// Hears `bytes` and returns those the game said to whoever reads its standard error.
    pub(crate) fn hear(&mut self, bytes: &[u8]) -> Vec<u8> {
        let mut own = Vec::with_capacity(bytes.len());
        for &byte in bytes {
            match (&mut self.message, byte) {
                (_, BEAT) => {}
                (Some(_), b'\n') => self.understand(),
                (Some(message), byte) => {
                    if message.len() <= MESSAGE {
                        message.push(byte);
                    }
                }
                (None, TOLD) => self.message = Some(Vec::new()),
                (None, byte) => own.push(byte),
            }
        }
        self.words.extend(&own);
        let extra = self.words.len().saturating_sub(WORDS);
        self.cut |= extra > 0;
        self.words.drain(..extra);
        own
    }

    fn understand(&mut self) {
        let message = self.message.take().filter(|m| m.len() <= MESSAGE);
        let Some(message) = message.and_then(|m| String::from_utf8(m).ok()) else {
            return;
        };
        let parts: Vec<&str> = message.splitn(5, '\t').collect();
        match parts.as_slice() {
            ["shown", ..] => self.shown = true,
            ["game", keep, log, folder, name] => {
                self.game = keep.parse().ok().map(|keep| Game {
                    name: (*name).to_owned(),
                    folder: (*folder).to_owned(),
                    keep,
                    log: (!log.is_empty()).then(|| (*log).to_owned()),
                });
            }
            _ => {}
        }
    }

    /// What the game told of itself.
    pub(crate) fn game(&self) -> Option<&Game> {
        self.game.as_ref()
    }

    /// Whether the game showed how it failed.
    pub(crate) fn shown(&self) -> bool {
        self.shown
    }

    /// The last lines the game said, whole.
    pub(crate) fn last_words(&self) -> String {
        let bytes: Vec<u8> = self.words.iter().copied().collect();
        let text = String::from_utf8_lossy(&bytes);
        match text.split_once('\n') {
            Some((_, whole)) if self.cut => whole.to_owned(),
            _ => text.into_owned(),
        }
    }
}

/// The last lines of the log `path`.
fn log_tail(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let start = file.metadata()?.len().saturating_sub(LOG_TAIL);
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.take(LOG_TAIL).read_to_end(&mut bytes)?;
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<&str> = text.lines().collect();
    let mut out = String::new();
    for line in &lines[lines.len().saturating_sub(LOG_LINES)..] {
        out.push_str(line);
        out.push('\n');
    }
    Ok(out)
}

/// Writes the report of the game of process `pid` that ended by `end`; none when it has no folder
/// or it cannot be written.
fn report(end: &str, ear: &Ear, place: &Place, pid: u32) -> Option<PathBuf> {
    let game = ear.game();
    let folder = game.map_or(&place.folder, |game| &game.folder);
    let base = place.user_base.as_ref().ok();
    let base = base.filter(|_| !folder.is_empty())?;
    let keep = game.map_or_else(|| ProjectReports::default().keep, |game| game.keep);
    let log = game
        .and_then(|game| game.log.as_ref())
        .and_then(|log| log_tail(&user_logs(base, folder).join(log)).ok())
        .unwrap_or_default();
    let report = Report {
        kind: ReportKind::Crash,
        reason: end,
        place: None,
    };
    // The lines come from the file of the game: this process has no log.
    let none = Arc::new(LogTail::new(1));
    Reports::at(&user_reports(base, folder), keep, none)
        .write_crash(&report, pid, &log, &ear.last_words())
        .ok()
}

/// Starts `game` and waits for its end, passing its standard error on to `errors`; a crash is a
/// report, two lines on `errors` and, when a person plays, a message over `dialogs`. Returns the
/// exit code of the game.
///
/// # Errors
/// The game did not start; nothing was written or shown.
pub(crate) fn watch(
    mut game: Command,
    place: &Place,
    dialogs: &mut Dialogs,
    mut errors: impl Write + Send + 'static,
) -> std::io::Result<i32> {
    let mut child = game.stderr(Stdio::piped()).spawn()?;
    let ear = Arc::new(Mutex::new(Ear::default()));
    let (done, ended) = channel();
    if let Some(mut pipe) = child.stderr.take() {
        let hearing = Arc::clone(&ear);
        let listen = move || {
            let mut bytes = [0_u8; 4096];
            loop {
                match pipe.read(&mut bytes) {
                    Ok(0) => break,
                    Ok(n) => {
                        let own = lock(&hearing).hear(&bytes[..n]);
                        // Nobody may read it.
                        let _ = errors.write_all(&own);
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
            // The watcher may be gone: the process ends then.
            let _ = done.send(errors);
        };
        let listener = std::thread::Builder::new()
            .name("atlas-watcher".to_owned())
            .stack_size(STACK);
        if let Err(error) = listener.spawn(listen) {
            // Its pipe is closed: it would end by itself.
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
    }
    let Ok(status) = child.wait() else {
        return Ok(1);
    };
    let errors = ended.recv_timeout(LAST_BYTES).ok();
    let (code, end) = end_of(status);
    let Some(mut end) = end else {
        return Ok(code);
    };
    let ear = lock(&ear);
    let memory = ear.last_words().contains(NO_MEMORY);
    if memory {
        end = format!("out of memory, {end}");
    }
    let name = ear.game().map_or(&place.game, |game| &game.name);
    let report = report(&end, &ear, place, child.id());
    if let Some(mut errors) = errors {
        let _ = writeln!(errors, "error: the game stopped working: {end}");
        if let Some(report) = &report {
            let _ = writeln!(errors, "atlas runner: report {}", report.display());
        }
    }
    if place.person && !ear.shown() {
        let crash = if memory {
            Crash::Memory
        } else {
            Crash::Stopped
        };
        // Without a message box the report and the lines above say it.
        let _ = show_crash(dialogs, name, crash, Some(&end), (report.as_deref(), None));
    }
    Ok(code)
}

#[cfg(test)]
#[path = "watcher_tests.rs"]
mod tests;

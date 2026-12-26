//! What the person of an exported game sees when it fails: one message with a plain sentence, the
//! code to look up and the log of the run; and that log, `<user>/<id>/logs/<UTC time>-<pid>.log`
//! (bounded, the last few runs kept, and none of a run that ended well unless its project asks). Neither can stop the game.

use std::path::{Path, PathBuf};

use atlas_assets::errors::{NOT_A_PACK, PACK_DAMAGED, PACK_HASH_MISMATCH};
use atlas_assets::PACK_VERSION;
use atlas_core::{AtlasError, LogFile, Result};
use atlas_format::errors::NEWER_VERSION;
use atlas_platform::{DialogKind, DialogRequest, Dialogs};

use crate::content::user_logs;
use crate::report::{folder_name, is_report_name, now_s};
use crate::runner_main::ENGINE_VERSION;

/// The logs a game keeps: the run's and those before it.
pub(crate) const KEEP_LOGS: usize = 5; // fixed: the run that failed is there after a few more tries
/// The most bytes of one run's log (two files, see [`LogFile`]).
pub(crate) const LOG_BYTES: u64 = 1024 * 1024; // fixed: hours of a quiet game, minutes of one that repeats an error each tick

/// The domain of the graphics errors (`atlas-rhi`, which a build without a window has not).
const GRAPHICS: &str = "RHI"; // fixed: the error domain of `atlas-rhi`

/// The graphics errors of a game that could never draw (`runner.failure.graphics`): no adapter, a
/// device below the baseline, a shader, a surface or a pipeline the device refused.
const NO_GRAPHICS: [u16; 5] = [1, 2, 3, 6, 11]; // fixed: the codes of `atlas-rhi`, checked by a test

/// The exit code of a run that ended with `error`: 1 when the game had `started`, 2 when it could
/// not start. The graphics start with the window, after the game is loaded, so an error of
/// theirs is a start that failed.
pub(crate) fn exit_code(error: &AtlasError, started: bool) -> u8 {
    let code = error.code();
    let never_drew = code.domain() == GRAPHICS && NO_GRAPHICS.contains(&code.number());
    if started && !never_drew {
        1
    } else {
        2
    }
}

/// Why a game failed, as far as a person can tell. The one home of the sentences a person reads,
/// where a translation would go (no project says its language yet).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Failure {
    /// There is no pack.
    Missing,
    /// The pack is not whole.
    Damaged,
    /// The pack was made by a newer engine.
    Newer,
    /// No graphics device, or it was lost for good (`runner.failure.graphics`).
    Graphics,
    /// Another reason it did not start.
    Start,
    /// Another reason it ended.
    Run,
}

impl Failure {
    /// The failure `error` is, of the game of `pack`, before or after it `started`.
    fn of(error: &AtlasError, started: bool, pack: &Path) -> Self {
        let code = error.code();
        let is = |info: &atlas_core::ErrorInfo| info.code == code;
        if code.domain() == GRAPHICS {
            Self::Graphics
        } else if started {
            Self::Run
        } else if !pack.exists() {
            Self::Missing
        } else if is(&NEWER_VERSION) {
            Self::Newer
        } else if [&NOT_A_PACK, &PACK_DAMAGED, &PACK_HASH_MISMATCH]
            .into_iter()
            .any(is)
        {
            Self::Damaged
        } else {
            Self::Start
        }
    }

    fn sentence(self) -> &'static str {
        match self {
            Self::Missing => "The game cannot start: its data file is missing.",
            Self::Damaged => "The game cannot start: its data file is damaged.",
            Self::Newer => {
                "The game cannot start: its data file needs a newer version of the game."
            }
            Self::Graphics => "The game cannot use the graphics of this computer.",
            Self::Start => "The game cannot start.",
            Self::Run => "The game stopped because of an error.",
        }
    }
}

/// Shows that the game `game` of `pack` ended with `error`, and waits until the person closes it.
///
/// # Errors
/// `ATL-PLATFORM-0006` when there is no message box.
pub(crate) fn show(
    dialogs: &mut Dialogs,
    game: &str,
    pack: &Path,
    (error, started): (&AtlasError, bool),
    log: Option<&Path>,
) -> Result<()> {
    let sentence = Failure::of(error, started, pack).sentence();
    let mut text = format!("{sentence}\n\nCode: {}", error.code());
    if let Some(log) = log {
        text = format!("{text}\nLog: {}", log.display());
    }
    say(dialogs, game, text)
}

/// Whether `error` is of the graphics, whose sentence says more than that the game broke.
pub(crate) fn is_graphics(error: &AtlasError) -> bool {
    error.code().domain() == GRAPHICS
}

/// What the person of a game that broke reads (RR-3, RR-17): a panic, a native crash, an abort.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Crash {
    /// The game is gone.
    Stopped,
    /// The game is gone: there was no memory left for it.
    Memory,
    /// A thread of it was lost, and the game went on until its end.
    Part,
}

impl Crash {
    fn sentence(self) -> &'static str {
        match self {
            Self::Stopped => "The game stopped working.",
            Self::Memory => "The game ran out of memory.",
            Self::Part => "A part of the game stopped working.",
        }
    }
}

/// Shows that the game `game` broke, with the `code` to look up and where its `report` is (without
/// one, its `log`), and waits until the person closes it.
///
/// # Errors
/// `ATL-PLATFORM-0006` when there is no message box.
pub(crate) fn show_crash(
    dialogs: &mut Dialogs,
    game: &str,
    crash: Crash,
    code: Option<&str>,
    (report, log): (Option<&Path>, Option<&Path>),
) -> Result<()> {
    let saved = report.map_or("", |_| " A report was saved.");
    let code = code.map(|code| format!("Code: {code}"));
    let place = match (report, log) {
        (Some(report), _) => Some(format!("Report: {}", report.display())),
        (None, log) => log.map(|log| format!("Log: {}", log.display())),
    };
    let mut text = format!("{}{saved}", crash.sentence());
    let details: Vec<String> = code.into_iter().chain(place).collect();
    if !details.is_empty() {
        text = format!("{text}\n\n{}", details.join("\n"));
    }
    say(dialogs, game, text)
}

/// Shows the message `text` of `game` and waits until the person closes it.
fn say(dialogs: &mut Dialogs, game: &str, text: String) -> Result<()> {
    let request = DialogRequest {
        kind: DialogKind::Message { text },
        title: game.to_owned(),
        start: None,
        filters: Vec::new(),
    };
    let (closed, wait) = std::sync::mpsc::channel();
    dialogs.open(&request, move || {
        // The receiver waits below.
        let _ = closed.send(());
    })?;
    let _ = wait.recv();
    dialogs.poll().map_or(Ok(()), |answer| answer.map(drop))
}

/// The log file of this run of the game whose data folder is `game`, under the user's data folder `base`; none when there is no
/// folder or it cannot be written. The logs beyond [`KEEP_LOGS`] are removed.
pub(crate) fn open_log(base: &std::result::Result<PathBuf, String>, game: &str) -> Option<LogFile> {
    let base = base.as_ref().ok().filter(|_| !game.is_empty())?;
    let folder = user_logs(base, game);
    let stem = folder_name(now_s(), std::process::id());
    let header = format!("atlas runner {ENGINE_VERSION}, pack version {PACK_VERSION}");
    let log = LogFile::create(&folder, &stem, &header, LOG_BYTES).ok()?;
    // An old log that cannot be removed stays.
    let _ = LogFile::keep_last(&folder, KEEP_LOGS, &is_report_name);
    Some(log)
}

#[cfg(test)]
#[path = "shown_failure_tests.rs"]
mod tests;

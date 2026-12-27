//! Crash and hang reports of a run: on a panic, on an error that ends a loaded run, or when the
//! hang watchdog sees the main loop stop (see [`watchdog`](crate::watchdog)), the runner writes
//! `<project>/.atlas/reports/<UTC time>-<pid>/` with `report.txt` (the kind, the reason, where
//! the main thread was, the engine version and the build features) and `log.txt` (the last
//! lines of the run in the console's plain format). Nothing is sent anywhere. After each new
//! folder the oldest beyond the project's `reports.keep` are removed; a folder whose name is not
//! a report's is never touched.
//!
//! A panic is caught with `std::panic::catch_unwind` around the run. A library entry installs no
//! process-wide panic hook (no global state); the `main` of a game does ([`PanicReports`]), so a
//! panic of any thread is a report, also one that nothing catches.

use std::fmt::Write as _;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use atlas_core::{err, AtlasError, LogTail, Result};
use atlas_project::errors::PROJECT_IO;

/// Where the reports of a project go, under its folder.
pub const REPORTS_FOLDER: &str = ".atlas/reports"; // fixed: the report folder of a project
/// Lines of the log a report keeps.
pub(crate) const LOG_LINES: usize = 200; // fixed: enough to see what led to the failure

/// Reports the panic hook writes in one run. A system that panics is skipped and runs again at the
/// next tick: without a bound it would fill the folder and push out the first one, which tells most.
const HOOK_REPORTS: usize = 3; // fixed: the first panic and what came right after it

/// What a report is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReportKind {
    /// The run panicked.
    Panic,
    /// An error ended the loaded run.
    Fatal,
    /// The main loop stopped beating.
    Hang,
    /// The process ended without a word, told by its watcher (see [`watcher`](crate::watcher)).
    Crash,
}

impl ReportKind {
    fn name(self) -> &'static str {
        match self {
            Self::Panic => "panic",
            Self::Fatal => "fatal",
            Self::Hang => "hang",
            Self::Crash => "crash",
        }
    }
}

/// One report.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Report<'a> {
    /// What it is about.
    pub kind: ReportKind,
    /// The panic message or the error.
    pub reason: &'a str,
    /// Where the main thread was, when known.
    pub place: Option<&'a str>,
}

/// The features this runtime was built with.
pub(crate) fn build_features() -> Vec<&'static str> {
    [
        ("ecs-extract", cfg!(feature = "ecs-extract")),
        ("sim-host", cfg!(feature = "sim-host")),
        ("project", cfg!(feature = "project")),
        ("physics", cfg!(feature = "physics")),
        ("scripts", cfg!(feature = "scripts")),
        ("ats", cfg!(feature = "ats")),
        ("lua", cfg!(feature = "lua")),
        ("audio", cfg!(feature = "audio")),
        ("game-ui", cfg!(feature = "game-ui")),
        ("window", cfg!(feature = "window")),
        ("profile", cfg!(feature = "profile")),
        ("debug-overlay", cfg!(feature = "debug-overlay")),
    ]
    .into_iter()
    .filter_map(|(name, on)| on.then_some(name))
    .collect()
}

/// Year, month and day of a count of days since 1970-01-01 (the proleptic Gregorian calendar).
fn civil(days: u64) -> (u64, u64, u64) {
    // Shift the epoch to 0000-03-01 so that leap days end each 400-year era.
    let z = days + 719_468;
    let era = z / 146_097;
    let day_of_era = z % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    (year, month, day)
}

/// The parts of a UTC time: year, month, day, hour, minute, second.
fn utc_parts(unix_s: u64) -> [u64; 6] {
    let (y, mo, d) = civil(unix_s / 86_400);
    let s = unix_s % 86_400;
    [y, mo, d, s / 3600, s / 60 % 60, s % 60]
}

/// A UTC time as `YYYY-MM-DDTHH:MM:SSZ`.
pub(crate) fn utc_text(unix_s: u64) -> String {
    let [y, mo, d, h, mi, s] = utc_parts(unix_s);
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z")
}

/// The folder name of a report: `YYYYMMDDTHHMMSSZ-<pid>` (names sort by time).
pub(crate) fn folder_name(unix_s: u64, pid: u32) -> String {
    let [y, mo, d, h, mi, s] = utc_parts(unix_s);
    format!("{y:04}{mo:02}{d:02}T{h:02}{mi:02}{s:02}Z-{pid}")
}

/// Whether `name` is the name of a report folder (only these are ever removed).
pub(crate) fn is_report_name(name: &str) -> bool {
    let b = name.as_bytes();
    let digits =
        |r: std::ops::Range<usize>| b.get(r).is_some_and(|s| s.iter().all(u8::is_ascii_digit));
    let rest = name.get(17..).unwrap_or("");
    b.len() > 17
        && digits(0..8)
        && b[8] == b'T'
        && digits(9..15)
        && b[15] == b'Z'
        && b[16] == b'-'
        && !rest.is_empty()
        && rest.bytes().all(|c| c.is_ascii_digit() || c == b'-')
}

/// Seconds since the Unix epoch now (0 if the clock is before it).
pub(crate) fn now_s() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn io(action: &str, path: &Path, error: &std::io::Error) -> AtlasError {
    err!(
        PROJECT_IO,
        action = action,
        path = path.display(),
        reason = error
    )
}

/// The report folder of a project and what a report carries.
#[derive(Debug)]
pub(crate) struct Reports {
    root: PathBuf,
    keep: usize,
    tail: Arc<LogTail>,
}

impl Reports {
    /// The reports of the project in `project`, keeping `keep` folders, with the log `tail`.
    #[cfg(test)]
    pub(crate) fn new(project: &Path, keep: usize, tail: Arc<LogTail>) -> Self {
        Self::at(&project.join(REPORTS_FOLDER), keep, tail)
    }

    /// The reports in the folder `root` (a run's [`DataFolders`](crate::content::DataFolders)).
    pub(crate) fn at(root: &Path, keep: usize, tail: Arc<LogTail>) -> Self {
        Self {
            root: root.to_path_buf(),
            keep: keep.max(1),
            tail,
        }
    }

    /// Writes `report` now, for this process.
    ///
    /// # Errors
    /// `ATL-PROJECT-0005` when the folder or a file cannot be written.
    pub(crate) fn write(&self, report: &Report<'_>) -> Result<PathBuf> {
        self.write_at(report, now_s(), std::process::id())
    }

    /// Writes `report` as made at `unix_s` by process `pid`, then removes the oldest folders
    /// beyond the count kept.
    ///
    /// # Errors
    /// `ATL-PROJECT-0005` when the folder or a file cannot be written or the old ones listed.
    pub(crate) fn write_at(&self, report: &Report<'_>, unix_s: u64, pid: u32) -> Result<PathBuf> {
        let mut log = String::new();
        for line in self.tail.last(LOG_LINES) {
            log.push_str(&line.plain());
            log.push('\n');
        }
        self.write_files(report, (unix_s, pid), &[("log.txt", &log)])
    }

    /// Writes the `report` of the process `pid` that is gone, with its last `log` lines and, as
    /// `errors.txt`, the last it said on standard error.
    ///
    /// # Errors
    /// As [`Reports::write_at`].
    pub(crate) fn write_crash(
        &self,
        report: &Report<'_>,
        pid: u32,
        log: &str,
        errors: &str,
    ) -> Result<PathBuf> {
        let files = [("log.txt", log), ("errors.txt", errors)];
        self.write_files(report, (now_s(), pid), &files)
    }

    fn write_files(
        &self,
        report: &Report<'_>,
        (unix_s, pid): (u64, u32),
        files: &[(&str, &str)],
    ) -> Result<PathBuf> {
        std::fs::create_dir_all(&self.root).map_err(|e| io("create", &self.root, &e))?;
        let base = folder_name(unix_s, pid);
        let mut folder = self.root.join(&base);
        let mut n = 2;
        while folder.exists() {
            folder = self.root.join(format!("{base}-{n:03}"));
            n += 1;
        }
        std::fs::create_dir(&folder).map_err(|e| io("create", &folder, &e))?;
        let mut text = String::new();
        let _ = writeln!(text, "kind: {}", report.kind.name());
        let _ = writeln!(text, "reason: {}", report.reason.replace('\n', " / "));
        if let Some(place) = report.place {
            let _ = writeln!(text, "place: {place}");
        }
        let _ = writeln!(text, "time: {}", utc_text(unix_s));
        let _ = writeln!(text, "pid: {pid}");
        let _ = writeln!(text, "engine: atlas {}", env!("CARGO_PKG_VERSION"));
        let _ = writeln!(text, "features: {}", build_features().join(", "));
        let file = folder.join("report.txt");
        std::fs::write(&file, text).map_err(|e| io("write", &file, &e))?;
        for (name, text) in files {
            let file = folder.join(name);
            std::fs::write(&file, text).map_err(|e| io("write", &file, &e))?;
        }
        self.prune()?;
        Ok(folder)
    }

    /// Removes the oldest report folders beyond the count kept.
    fn prune(&self) -> Result<()> {
        let entries = std::fs::read_dir(&self.root).map_err(|e| io("list", &self.root, &e))?;
        let mut names: Vec<String> = entries
            .filter_map(std::result::Result::ok)
            .filter(|e| e.path().is_dir())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|name| is_report_name(name))
            .collect();
        names.sort();
        let extra = names.len().saturating_sub(self.keep);
        for name in &names[..extra] {
            let path = self.root.join(name);
            std::fs::remove_dir_all(&path).map_err(|e| io("remove", &path, &e))?;
        }
        Ok(())
    }
}

/// The panics of the run of a game, told by the process-wide hook that the `main` of the runner
/// installs. The hook runs on the thread that panics, before anything catches it, so a second
/// panic or an abort on the way out loses nothing.
#[derive(Debug, Default)]
pub(crate) struct PanicReports(Mutex<Panics>);

#[derive(Debug, Default)]
struct Panics {
    reports: Option<Arc<Reports>>,
    seen: usize,
    /// The newest report.
    folder: Option<PathBuf>,
    /// Whether the last panic has one.
    told: bool,
}

impl PanicReports {
    fn lock(&self) -> MutexGuard<'_, Panics> {
        // Plain values: a panic elsewhere cannot leave them half-written.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The next panics are written to `reports`.
    pub(crate) fn write_to(&self, reports: Arc<Reports>) {
        self.lock().reports = Some(reports);
    }

    /// Whether a thread panicked.
    pub(crate) fn any(&self) -> bool {
        self.lock().seen > 0
    }

    /// The newest report of a panic.
    pub(crate) fn folder(&self) -> Option<PathBuf> {
        self.lock().folder.clone()
    }

    /// A panic with the message `reason` at `place`: one of the first [`HOOK_REPORTS`] writes a
    /// report. One that cannot be written is still counted.
    pub(crate) fn note(&self, reason: &str, place: &str) {
        let mut panics = self.lock();
        panics.seen += 1;
        panics.told = false;
        if panics.seen > HOOK_REPORTS {
            return;
        }
        let Some(reports) = panics.reports.clone() else {
            return;
        };
        let report = Report {
            kind: ReportKind::Panic,
            reason,
            place: Some(place),
        };
        if let Ok(folder) = reports.write(&report) {
            panics.folder = Some(folder);
            panics.told = true;
        }
    }

    /// The report of the panic that ended the run: the hook's, else one written now.
    fn ended(&self, write: impl FnOnce() -> Option<PathBuf>) -> Option<PathBuf> {
        let mut panics = self.lock();
        if !panics.told {
            panics.folder = write().or(panics.folder.take());
            panics.told = true;
        }
        panics.folder.clone()
    }

    /// Makes every panic of the process come here, after the hook there was (the one line of the
    /// standard library on standard error). Only the `main` of a game may call it.
    pub(crate) fn install(self: &Arc<Self>) {
        let before = std::panic::take_hook();
        let panics = Arc::clone(self);
        std::panic::set_hook(Box::new(move |info| {
            before(info);
            let thread = std::thread::current();
            let mut place = format!("thread `{}`", thread.name().unwrap_or("without a name"));
            if let Some(at) = info.location() {
                let _ = write!(place, " at {}:{}", at.file(), at.line());
            }
            panics.note(&panic_text(info.payload()), &place);
        }));
    }
}

/// The text of a panic payload.
pub(crate) fn panic_text(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "a panic without a message".to_owned())
}

/// Runs `run`; a panic or an error it returns writes a report. Returns the result (a panic is
/// `Internal` with its message) and the report folder when one was written. A report that
/// cannot be written leaves the result as it is and no folder. With `panics`, a panic the hook
/// reported already is not written again.
pub(crate) fn guarded<T>(
    reports: &Reports,
    panics: Option<&PanicReports>,
    run: impl FnOnce() -> Result<T>,
) -> (Result<T>, Option<PathBuf>) {
    let (error, kind, reason) = match catch_unwind(AssertUnwindSafe(run)) {
        Ok(Ok(value)) => return (Ok(value), None),
        Ok(Err(error)) => {
            let reason = error.to_string();
            (error, ReportKind::Fatal, reason)
        }
        Err(payload) => {
            let reason = panic_text(payload.as_ref());
            let error = AtlasError::Internal(format!("the run panicked: {reason}"));
            (error, ReportKind::Panic, reason)
        }
    };
    let report = Report {
        kind,
        reason: &reason,
        place: None,
    };
    let write = || reports.write(&report).ok();
    let folder = match panics {
        Some(panics) if kind == ReportKind::Panic => panics.ended(write),
        _ => write(),
    };
    (Err(error), folder)
}

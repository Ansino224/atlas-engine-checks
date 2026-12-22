//! The log tail: the last lines of a run in one plain format, shared by every reader. The
//! Studio console copies lines as `time level code message source`; [`LogLine::plain`] is that
//! format, so the in-game console, a crash report and the Studio say the same thing the same
//! way. [`LogTail`] keeps the newest lines in a bounded ring that any thread may push to and
//! read.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::{LogFile, Severity};

/// One line of a run's log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogLine {
    /// The host clock when it was recorded, seconds since the Unix epoch.
    pub time_s: u64,
    /// How bad it is.
    pub level: Severity,
    /// Its log category (`project`, `render`, `game.ai`), or empty.
    pub category: String,
    /// The error code it names (`ATL-RUN-0004`), or empty.
    pub code: String,
    /// The text.
    pub message: String,
    /// Where it came from: an entity, `run`, `console`.
    pub source: String,
}

/// The level of a run line and the category its prefix names, if any, with whether a level
/// word was found: `error` or `warning` at its start, or right after the `atlas run: ` prefix
/// (as before LOG-3), or `trace`, `debug`, `info`, `warning` or `error` followed by `:` or by a
/// category in brackets (`debug[game.ai]: ...`). Anything else is information without a word.
fn run_prefix(line: &str) -> (Severity, Option<&str>, bool) {
    let text = line.strip_prefix("atlas run: ").unwrap_or(line);
    for level in [
        Severity::Error,
        Severity::Warning,
        Severity::Info,
        Severity::Debug,
        Severity::Trace,
    ] {
        let Some(rest) = text.strip_prefix(level.name()) else {
            continue;
        };
        let bracket = rest
            .strip_prefix('[')
            .and_then(|r| r.split_once("]:"))
            .map(|(category, _)| category)
            .filter(|category| crate::is_category_name(category));
        if bracket.is_some() || rest.starts_with(':') || level >= Severity::Warning {
            return (level, bracket, true);
        }
    }
    (Severity::Info, None, false)
}

impl LogLine {
    /// A line of a run's output (`atlas run: ...`, `error: ...`) from `run`, keeping the first
    /// code it names. Its category is the one its prefix names (`warning[project]: ...`), else
    /// its code's ([`crate::ErrorCode::category`]), else `run` for a line with a level word.
    /// A line with no level word is a log line only as a coded tick line (`atlas run: tick 3
    /// ATL-SIM-0002 ...`); any other (the run's protocol, `paused on error <code> ...`) has no
    /// category.
    #[must_use]
    pub fn run_line(time_s: u64, line: &str) -> Self {
        let (level, named, worded) = run_prefix(line);
        let code = line_code(line).unwrap_or_default();
        let tick_line = line.strip_prefix("atlas run: tick ").is_some();
        let category = match (named, crate::ErrorCode::parse(&code)) {
            (Some(category), _) => category.to_owned(),
            (None, Ok(code)) if worded || tick_line => code.category(),
            (None, _) if worded => "run".to_owned(),
            (None, _) => String::new(),
        };
        Self {
            time_s,
            level,
            category,
            code,
            message: line.to_owned(),
            source: "run".to_owned(),
        }
    }

    /// The line as plain text, `time level category code message source`: the time is
    /// `HH:MM:SS` of the host clock (UTC); an empty part is left out.
    #[must_use]
    pub fn plain(&self) -> String {
        let s = self.time_s % 86_400;
        let time = format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60);
        [
            time.as_str(),
            self.level.name(),
            &self.category,
            &self.code,
            &self.message,
            &self.source,
        ]
        .iter()
        .filter(|p| !p.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(" ")
    }
}

/// The first whole `ATL-DOMAIN-NNNN` code in a line.
#[must_use]
pub fn line_code(line: &str) -> Option<String> {
    let start = line.find("ATL-")?;
    let rest = &line[start..];
    let end = rest
        .find(|c: char| !(c.is_ascii_uppercase() || c.is_ascii_digit() || c == '-'))
        .unwrap_or(rest.len());
    let code = rest[..end].trim_end_matches('-');
    let digits = code.rsplit('-').next().unwrap_or("");
    (digits.len() == 4 && digits.chars().all(|c| c.is_ascii_digit())).then(|| code.to_owned())
}

/// The newest lines of a log, oldest first, bounded; shared between threads.
#[derive(Debug)]
pub struct LogTail {
    capacity: usize,
    lines: Mutex<VecDeque<LogLine>>,
    /// Where every line also goes; `None` without a file, or when it was dropped.
    file: Mutex<Option<LogFile>>,
    /// Whether a line was an error.
    failed: AtomicBool,
    pushed: AtomicU64,
}

impl LogTail {
    /// A tail that keeps at most `capacity` lines (at least one).
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            lines: Mutex::new(VecDeque::new()),
            file: Mutex::new(None),
            failed: AtomicBool::new(false),
            pushed: AtomicU64::new(0),
        }
    }

    /// [`LogTail::new`], and every line pushed is written to `file` as its plain line.
    #[must_use]
    pub fn with_file(capacity: usize, file: LogFile) -> Self {
        Self {
            file: Mutex::new(Some(file)),
            ..Self::new(capacity)
        }
    }

    /// The file the lines are written to, when there is one.
    #[must_use]
    pub fn log_path(&self) -> Option<PathBuf> {
        self.file().as_ref().map(|file| file.path().to_owned())
    }

    /// Removes the file of a run that ended well (and its folder, when it is left empty): the lines
    /// stay in the ring. Whether there was one; a file that holds an error stays.
    #[must_use]
    pub fn drop_quiet_file(&self) -> bool {
        if self.failed.load(Ordering::Relaxed) {
            return false;
        }
        let file = self.file().take();
        file.map(LogFile::remove).is_some()
    }

    fn file(&self) -> MutexGuard<'_, Option<LogFile>> {
        // A panic elsewhere cannot leave the file worse than a line short.
        self.file.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn lock(&self) -> MutexGuard<'_, VecDeque<LogLine>> {
        // The ring holds plain values: a panic elsewhere cannot leave it half-written.
        self.lines.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The most lines kept.
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Adds a line, dropping the oldest when full.
    pub fn push(&self, line: LogLine) {
        if line.level >= Severity::Error {
            self.failed.store(true, Ordering::Relaxed);
        }
        if let Some(file) = self.file().as_mut() {
            file.line(&line.plain());
        }
        let mut lines = self.lock();
        if lines.len() >= self.capacity {
            lines.pop_front();
        }
        lines.push_back(line);
        self.pushed.fetch_add(1, Ordering::Relaxed);
    }

    /// Every kept line, oldest first.
    #[must_use]
    pub fn lines(&self) -> Vec<LogLine> {
        self.lock().iter().cloned().collect()
    }

    /// The newest `n` lines, oldest first.
    #[must_use]
    pub fn last(&self, n: usize) -> Vec<LogLine> {
        let lines = self.lock();
        lines
            .iter()
            .skip(lines.len().saturating_sub(n))
            .cloned()
            .collect()
    }

    /// Lines kept.
    #[must_use]
    pub fn len(&self) -> usize {
        self.lock().len()
    }

    /// Whether no line is kept.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.lock().is_empty()
    }

    /// Lines pushed since the tail was made (a reader sees whether something new came).
    #[must_use]
    pub fn pushed(&self) -> u64 {
        self.pushed.load(Ordering::Relaxed)
    }
}

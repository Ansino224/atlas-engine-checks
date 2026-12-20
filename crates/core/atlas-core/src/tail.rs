//! The log tail: the last lines of a run in one plain format, shared by every reader. The
//! Studio console copies lines as `time level code message source`; [`LogLine::plain`] is that
//! format, so the in-game console, a crash report and the Studio say the same thing the same
//! way. [`LogTail`] keeps the newest lines in a bounded ring that any thread may push to and
//! read.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::{LogFile, Severity};

/// One line of a run's log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogLine {
    /// The host clock when it was recorded, seconds since the Unix epoch.
    pub time_s: u64,
    /// How bad it is.
    pub level: Severity,
    /// The error code it names (`ATL-RUN-0004`), or empty.
    pub code: String,
    /// The text.
    pub message: String,
    /// Where it came from: an entity, `run`, `console`.
    pub source: String,
}

/// The name of a level in a plain line.
fn level_name(level: Severity) -> &'static str {
    match level {
        Severity::Info => "info",
        Severity::Warning => "warning",
        Severity::Error => "error",
        Severity::Fatal => "fatal",
    }
}

/// The level of a run line: `error` or `warning` at its start, or right after the `atlas run: `
/// prefix; anything else is information.
fn run_level(line: &str) -> Severity {
    let text = line.strip_prefix("atlas run: ").unwrap_or(line);
    if text.starts_with("error") {
        Severity::Error
    } else if text.starts_with("warning") {
        Severity::Warning
    } else {
        Severity::Info
    }
}

impl LogLine {
    /// A line of a run's output (`atlas run: ...`, `error: ...`) from `run`, keeping the first
    /// code it names.
    #[must_use]
    pub fn run_line(time_s: u64, line: &str) -> Self {
        Self {
            time_s,
            level: run_level(line),
            code: line_code(line).unwrap_or_default(),
            message: line.to_owned(),
            source: "run".to_owned(),
        }
    }

    /// The line as plain text, `time level code message source`: the time is `HH:MM:SS` of the
    /// host clock (UTC); an empty part is left out.
    #[must_use]
    pub fn plain(&self) -> String {
        let s = self.time_s % 86_400;
        let time = format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60);
        [
            time.as_str(),
            level_name(self.level),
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
    /// Where every line also goes.
    file: Option<Mutex<LogFile>>,
    pushed: AtomicU64,
}

impl LogTail {
    /// A tail that keeps at most `capacity` lines (at least one).
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            lines: Mutex::new(VecDeque::new()),
            file: None,
            pushed: AtomicU64::new(0),
        }
    }

    /// [`LogTail::new`], and every line pushed is written to `file` as its plain line.
    #[must_use]
    pub fn with_file(capacity: usize, file: LogFile) -> Self {
        Self {
            file: Some(Mutex::new(file)),
            ..Self::new(capacity)
        }
    }

    /// The file the lines are written to, when there is one.
    #[must_use]
    pub fn log_path(&self) -> Option<PathBuf> {
        let file = self.file.as_ref()?;
        let file = file.lock().unwrap_or_else(PoisonError::into_inner);
        Some(file.path().to_owned())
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
        if let Some(file) = &self.file {
            file.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .line(&line.plain());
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

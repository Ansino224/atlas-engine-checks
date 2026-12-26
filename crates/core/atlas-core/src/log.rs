//! The engine's own log: a [`Logger`] that a binary owns, its [`LogFilter`] behind one atomic
//! floor, a [`LogSink`] that hears each kept line, and the macros [`crate::log!`],
//! [`crate::trace!`], [`crate::debug!`], [`crate::info!`], [`crate::warning!`] and
//! [`crate::error!`], which format their text only after the filter keeps the line.
//!
//! There is no process-wide logger: the value is owned and passed (no global state). Nothing
//! is read from the environment; `--log` on the command line is the run's level.

use std::fmt;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, PoisonError, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::{Diagnostic, ErrorCode, LogFilter, LogLine, Route, Severity};

/// Where kept log lines go: the log file and tail, the Studio's output, standard error.
pub trait LogSink: Send + Sync {
    /// Hears one line that the filter kept, with its route ([`Route::Keep`] or
    /// [`Route::KeepHidden`]). Must not block for long or fail.
    fn write(&self, line: &LogLine, route: Route);
}

/// The log of one process or run: the filter, the floor and the sink.
pub struct Logger {
    /// The filter's floor as `Severity as u8`: one load refuses a line below it.
    floor: AtomicU8,
    filter: RwLock<Arc<LogFilter>>,
    source: String,
    sink: Box<dyn LogSink>,
}

impl fmt::Debug for Logger {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Logger")
            .field("filter", &self.filter())
            .field("source", &self.source)
            .finish_non_exhaustive()
    }
}

/// The host clock, seconds since the Unix epoch (0 if the clock is before it).
fn now_s() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl Logger {
    /// A log deciding with `filter`, whose own lines carry `source` (`run`, `studio`), and
    /// whose kept lines go to `sink`.
    pub fn new(filter: LogFilter, source: &str, sink: impl LogSink + 'static) -> Self {
        Self {
            floor: AtomicU8::new(filter.floor() as u8),
            filter: RwLock::new(Arc::new(filter)),
            source: source.to_owned(),
            sink: Box::new(sink),
        }
    }

    /// Swaps the filter; the next line is routed by the new one.
    pub fn set_filter(&self, filter: LogFilter) {
        let floor = filter.floor() as u8;
        *self.filter.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(filter);
        self.floor.store(floor, Ordering::Release);
    }

    /// The filter in use.
    #[must_use]
    pub fn filter(&self) -> Arc<LogFilter> {
        Arc::clone(&self.filter.read().unwrap_or_else(PoisonError::into_inner))
    }

    /// The source of the logger's own lines.
    #[must_use]
    pub fn source(&self) -> &str {
        &self.source
    }

    /// Whether a line of `level` passes the floor (one atomic load and one compare); a line
    /// that does not is dropped whatever its category.
    #[inline]
    #[must_use]
    pub fn above_floor(&self, level: Severity) -> bool {
        level.filtered() as u8 >= self.floor.load(Ordering::Acquire)
    }

    /// Where a line goes: [`Route::Drop`] below the floor, else the filter's route.
    #[must_use]
    pub fn route(&self, level: Severity, category: &str, code: Option<ErrorCode>) -> Route {
        if !self.above_floor(level) {
            return Route::Drop;
        }
        self.filter
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .route(level, category, code)
    }

    /// Hands an already routed line to the sink, made at the host clock.
    pub fn write(
        &self,
        level: Severity,
        category: &str,
        code: Option<ErrorCode>,
        message: String,
        source: &str,
        route: Route,
    ) {
        if route == Route::Drop {
            return;
        }
        let line = LogLine {
            time_s: now_s(),
            level,
            category: category.to_owned(),
            code: code.map(|c| c.to_string()).unwrap_or_default(),
            message,
            source: source.to_owned(),
        };
        self.sink.write(&line, route);
    }

    /// Routes an uncoded line of `category` and formats `args` only when it is kept (the
    /// body of the log macros).
    pub fn emit(&self, level: Severity, category: &str, args: fmt::Arguments<'_>) {
        let route = self.route(level, category, None);
        if route != Route::Drop {
            let message = args.to_string();
            self.write(level, category, None, message, &self.source, route);
        }
    }

    /// Routes a coded diagnostic in its code's category and writes `code: message` when kept.
    pub fn report(&self, diagnostic: &Diagnostic) {
        let category = diagnostic.code.category();
        let route = self.route(diagnostic.severity, &category, Some(diagnostic.code));
        if route != Route::Drop {
            let message = diagnostic.message.clone();
            self.write(
                diagnostic.severity,
                &category,
                Some(diagnostic.code),
                message,
                &self.source,
                route,
            );
        }
    }
}

/// Logs a line of a given level in a category: `log!(logger, Severity::Info, "render", "...")`.
/// The text is formatted only when the logger's filter keeps the line.
#[macro_export]
macro_rules! log {
    ($logger:expr, $level:expr, $category:expr, $($arg:tt)+) => {
        $crate::Logger::emit(&$logger, $level, $category, ::std::format_args!($($arg)+))
    };
}

/// Logs a `trace` line: `trace!(logger, "category", "text {}", value)`.
#[macro_export]
macro_rules! trace {
    ($logger:expr, $category:expr, $($arg:tt)+) => {
        $crate::log!($logger, $crate::Severity::Trace, $category, $($arg)+)
    };
}

/// Logs a `debug` line: `debug!(logger, "category", "text {}", value)`.
#[macro_export]
macro_rules! debug {
    ($logger:expr, $category:expr, $($arg:tt)+) => {
        $crate::log!($logger, $crate::Severity::Debug, $category, $($arg)+)
    };
}

/// Logs an `info` line: `info!(logger, "category", "text {}", value)`.
#[macro_export]
macro_rules! info {
    ($logger:expr, $category:expr, $($arg:tt)+) => {
        $crate::log!($logger, $crate::Severity::Info, $category, $($arg)+)
    };
}

/// Logs a `warning` line: `warning!(logger, "category", "text {}", value)`.
#[macro_export]
macro_rules! warning {
    ($logger:expr, $category:expr, $($arg:tt)+) => {
        $crate::log!($logger, $crate::Severity::Warning, $category, $($arg)+)
    };
}

/// Logs an `error` line: `error!(logger, "category", "text {}", value)`. An error is never
/// dropped: a filter can only hide it from the views.
#[macro_export]
macro_rules! error {
    ($logger:expr, $category:expr, $($arg:tt)+) => {
        $crate::log!($logger, $crate::Severity::Error, $category, $($arg)+)
    };
}

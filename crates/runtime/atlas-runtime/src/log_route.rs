//! The run's log route ([log levels](../../../../docs/design/foundations/log-levels.md),
//! sections 3 and 6): every line a run writes passes the run's [`LogFilter`], built from the
//! project's `log` settings with `--log` over its level. A dropped line reaches nothing; a
//! hidden error (muted, or under its category's level) reaches the log tail, its file and the
//! crash report, never the run's output; a kept line reaches both.
//!
//! The lines a run speaks to its caller with (`atlas run: started`, `tick N result H`, the
//! report line) carry no level and no code: they are not log lines and always pass, so a quiet
//! level never breaks the Studio or a script that reads a run.

use std::sync::{Arc, PoisonError, RwLock};

use atlas_core::{LogFilter, LogLine, LogTail, Result, Route, Severity};
use atlas_project::{log_settings_of, LogSettings};

use crate::report::now_s;

/// The file a live change names in its refusal.
const LIVE: &str = "(live set)"; // fixed: no file holds a live change

/// The filter of a run: the project's log settings, with `flag` (`--log`) as the level when
/// given; the categories and the mute list stay.
#[must_use]
pub fn run_filter(settings: &LogSettings, flag: Option<Severity>) -> LogFilter {
    let flagged = LogSettings {
        level: flag.or(settings.level),
        ..settings.clone()
    };
    flagged.filter()
}

/// Where one line of a run goes under `filter`: a line with no level word and no code (a line
/// of the run's protocol) is always kept.
#[must_use]
pub fn route_line(filter: &LogFilter, line: &LogLine) -> Route {
    if line.category.is_empty() {
        return Route::Keep;
    }
    let code = atlas_core::ErrorCode::parse(&line.code).ok();
    filter.route(line.level, &line.category, code)
}

/// A filter shared by the run's route and its scripts' log (LOG-6), so a live change reaches
/// both.
pub type SharedFilter = Arc<RwLock<Arc<LogFilter>>>;

/// The run's lines through its filter into the tail and the output; the filter can be swapped
/// while the run goes (a live `set log.level`).
#[derive(Debug)]
pub struct LogRoute {
    filter: SharedFilter,
    tail: Arc<LogTail>,
}

impl LogRoute {
    /// A route deciding with `filter` and keeping lines in `tail`.
    #[must_use]
    pub fn new(filter: LogFilter, tail: Arc<LogTail>) -> Self {
        Self {
            filter: Arc::new(RwLock::new(Arc::new(filter))),
            tail,
        }
    }

    /// The filter in use, shared: a swap of the route's filter is seen through it.
    #[must_use]
    pub fn shared(&self) -> SharedFilter {
        Arc::clone(&self.filter)
    }

    /// The filter in use.
    #[must_use]
    pub fn filter(&self) -> Arc<LogFilter> {
        Arc::clone(&self.filter.read().unwrap_or_else(PoisonError::into_inner))
    }

    /// Swaps the filter; the next line is routed by the new one.
    pub fn set_filter(&self, filter: LogFilter) {
        *self.filter.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(filter);
    }

    /// Routes `line`: the tail keeps it unless dropped, `out` hears it only when kept.
    /// Returns the route taken.
    pub fn line(&self, line: String, out: &mut dyn FnMut(String)) -> Route {
        let logged = LogLine::run_line(now_s(), &line);
        let route = route_line(&self.filter(), &logged);
        match route {
            Route::Drop => {}
            Route::KeepHidden => self.tail.push(logged),
            Route::Keep => {
                self.tail.push(logged);
                out(line);
            }
        }
        route
    }

    /// A live change of one log key (`log.level`, `log.categories` or `log.mute`) with its value
    /// written as in the settings document (`"debug"`, `["phys=warning"]`): the key replaces its
    /// part of the filter in use and the next line is routed by the result. Nothing of the
    /// simulation changes (the log never reaches it).
    ///
    /// # Errors
    /// `ATL-PROJECT-0049` naming the key for a value its reader refuses or a key that is not one
    /// of the three; a value that does not parse is `ATL-FORMAT-0001`.
    pub fn apply_live(&self, key: &str, value: &str) -> Result<()> {
        let field = key.strip_prefix("log.").unwrap_or(key);
        let text = format!("//! atlas settings 1\n{{ log: {{ {field}: {value} }} }}\n");
        let layer = log_settings_of(LIVE, &text)?;
        let now = self.filter();
        let base = LogSettings {
            level: Some(now.level()),
            categories: Some(now.categories().to_vec()),
            mute: Some(now.mute().to_vec()),
        };
        self.set_filter(layer.over(&base).filter());
        Ok(())
    }
}

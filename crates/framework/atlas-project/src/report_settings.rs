//! The crash and hang report settings of a project: how many report folders a run keeps under
//! `.atlas/reports/` (`reports.keep`, default 20) and how long the main loop may stop beating
//! before the hang watchdog writes a report (`watchdog.seconds`, default 5; 0 turns the
//! watchdog off). Each project sets its own; nothing here changes the engine or another project.
//!
//! ```text
//! //! atlas settings 1
//! { reports: { keep: 50 }, watchdog: { seconds: 10 } }
//! ```

use std::path::Path;
use std::time::Duration;

use atlas_core::{err, AtlasError, Result};
use atlas_reflect::Value;

use crate::errors::BAD_REPORT_SETTING;
use crate::manifest::Manifest;
use crate::settings::{parse_settings, read_settings};

/// The section of the settings that holds the report count.
const REPORTS: &str = "reports"; // fixed: the settings key prefix of the reports
/// The key of the report count, under [`REPORTS`].
const KEEP: &str = "keep"; // fixed: the settings key of the reports kept
/// The section of the settings that holds the watchdog.
const WATCHDOG: &str = "watchdog"; // fixed: the settings key prefix of the hang watchdog
/// The key of the watchdog time, under [`WATCHDOG`].
const SECONDS: &str = "seconds"; // fixed: the settings key of the watchdog time
/// The most report folders a project may keep.
const MAX_KEEP: u64 = 1000; // fixed: a bound on the disk a crash loop can fill
/// The shortest watchdog time (a shorter one would report ordinary slow frames).
const MIN_SECONDS: f64 = 0.1; // fixed: far above one frame
/// The longest watchdog time.
const MAX_SECONDS: f64 = 3600.0; // fixed: one hour; longer is the same as off

/// The report settings of a project.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProjectReports {
    /// Report folders kept; the oldest beyond this count are removed after a new one.
    pub keep: usize,
    /// Seconds without a heartbeat of the main loop before a hang report; 0 is off.
    pub watchdog_seconds: f64,
}

impl Default for ProjectReports {
    /// Twenty reports, and a hang after five seconds.
    fn default() -> Self {
        Self {
            keep: 20,
            watchdog_seconds: 5.0,
        }
    }
}

impl ProjectReports {
    /// The watchdog time, `None` when it is off.
    #[must_use]
    pub fn watchdog(&self) -> Option<Duration> {
        (self.watchdog_seconds > 0.0)
            .then(|| Duration::try_from_secs_f64(self.watchdog_seconds).ok())
            .flatten()
    }
}

/// The section `name` of the settings: `None` when absent, an error when it is not a struct.
fn section<'a>(
    value: &'a Value,
    name: &str,
    bad: &dyn Fn(&str, &str) -> AtlasError,
) -> Result<Option<&'a Value>> {
    match value.field(name) {
        None => Ok(None),
        Some(s @ Value::Struct(_)) => Ok(Some(s)),
        Some(_) => Err(bad(name, "it must be a struct of settings")),
    }
}

/// The report settings of the settings text `text` (read from `file`): the defaults
/// ([`ProjectReports::default`]) with `reports.keep` and `watchdog.seconds` where they are set.
///
/// # Errors
/// The parse error of the settings document; `ATL-PROJECT-0027` naming the key when `reports`
/// or `watchdog` is not a struct, `reports.keep` is not a whole number from 1 to 1000, or
/// `watchdog.seconds` is not 0 or a number from 0.1 to 3600.
pub fn report_settings_of(file: &str, text: &str) -> Result<ProjectReports> {
    let bad = |key: &str, reason: &str| -> AtlasError {
        err!(BAD_REPORT_SETTING, key = key, file = file, reason = reason)
    };
    let mut out = ProjectReports::default();
    let document = parse_settings(file, text)?;
    if let Some(keep) = section(&document.value, REPORTS, &bad)?.and_then(|s| s.field(KEEP)) {
        // A negative whole number is an `Int`: it is refused like text.
        let n = if let Value::UInt(n) = keep {
            Some(*n)
        } else {
            None
        };
        out.keep = n
            .filter(|n| (1..=MAX_KEEP).contains(n))
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(|| {
                bad(
                    &format!("{REPORTS}.{KEEP}"),
                    "it must be a whole number from 1 to 1000",
                )
            })?;
    }
    if let Some(seconds) = section(&document.value, WATCHDOG, &bad)?.and_then(|s| s.field(SECONDS))
    {
        let s = match seconds {
            Value::Float(x) => Some(*x),
            Value::UInt(n) => Some(*n as f64),
            // A negative whole number (an `Int`) is refused like text.
            _ => None,
        };
        out.watchdog_seconds = s
            .filter(|s| *s == 0.0 || (MIN_SECONDS..=MAX_SECONDS).contains(s))
            .ok_or_else(|| {
                bad(
                    &format!("{WATCHDOG}.{SECONDS}"),
                    "it must be 0 (off) or a number of seconds from 0.1 to 3600",
                )
            })?;
    }
    Ok(out)
}

/// The report settings of the project in `dir`: [`report_settings_of`] over its settings
/// document, or the defaults when the project has no settings file.
///
/// # Errors
/// `ATL-PROJECT-0005` when the settings file exists but cannot be read; the errors of
/// [`report_settings_of`].
pub fn report_settings(dir: &Path, manifest: &Manifest) -> Result<ProjectReports> {
    match read_settings(dir, manifest)? {
        Some(text) => report_settings_of(&manifest.settings, &text),
        None => Ok(ProjectReports::default()),
    }
}

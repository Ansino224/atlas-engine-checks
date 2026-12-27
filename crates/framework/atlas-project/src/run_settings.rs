//! The run values of a project (RN-1): the simulation ticks a second (`boot.rate_hz`, default
//! 60), the seed (`boot.seed`, default 1) and the worker threads (`boot.threads`, default 0:
//! the machine's threads less the main and render threads, 1 to 16). Every kind of run of the project reads them
//! here: a window, a headless run, `atlas test`, Play in the Studio and an export.
//!
//! ```text
//! //! atlas settings 1
//! { boot: { rate_hz: 30, seed: 7, threads: 4 } }
//! ```

use std::path::Path;

use atlas_config::{Apply, Scope, Spec};
use atlas_core::{err, AtlasError, Result};
use atlas_reflect::Value;

use crate::errors::BAD_RUN_SETTING;
use crate::manifest::Manifest;
use crate::settings::{parse_settings, read_settings};

/// The ticks a second of a project that does not set `boot.rate_hz`.
pub const DEFAULT_RATE_HZ: u32 = 60; // fixed: boot-and-profiles section 10; part of every result hash of a project without the key
/// The seed of a project that does not set `boot.seed`.
pub const DEFAULT_SEED: u64 = 1; // fixed: boot-and-profiles section 10; part of every result hash of a project without the key
/// The most ticks a second of a run.
pub const MAX_RATE_HZ: u32 = 480; // fixed: 8 ticks (the most a frame runs, `FixedTime`) at 60 frames a second, so a window keeps up with the clock
/// The most worker threads of a run.
pub const MAX_THREADS: usize = 256; // fixed: the threads of the largest machines; a typo is refused instead of starting thousands

/// The section of the settings that holds the run values.
const BOOT: &str = "boot"; // fixed: the settings key prefix of the run values
/// The keys of the run values, under [`BOOT`].
const KEYS: [&str; 3] = ["rate_hz", "seed", "threads"]; // fixed: the settings keys of the run values
/// What `boot.rate_hz` may be.
const RATE_REASON: &str = "it must be a whole number of ticks a second from 1 to 480"; // fixed: MAX_RATE_HZ, held equal by a test

/// The rate, the seed and the worker threads of a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RunValues {
    /// Simulation ticks per second, 1 to [`MAX_RATE_HZ`].
    pub rate_hz: u32,
    /// The seed of the simulation.
    pub seed: u64,
    /// Worker threads, 0 for the automatic count (the machine's threads less two, 1 to 16);
    /// they never change a result.
    pub threads: usize,
}

impl Default for RunValues {
    /// 60 ticks a second, seed 1, the automatic count of threads: a result is the same with any
    /// number, and one thread leaves most of the machine unused.
    fn default() -> Self {
        Self {
            rate_hz: DEFAULT_RATE_HZ,
            seed: DEFAULT_SEED,
            threads: 0,
        }
    }
}

impl RunValues {
    /// The worker threads to start: `threads`, or for 0 the automatic count, which leaves the
    /// main and render threads free (`atlas_jobs::workers_for`).
    #[must_use]
    pub fn worker_threads(&self) -> usize {
        if self.threads > 0 {
            return self.threads;
        }
        atlas_jobs::auto_workers()
    }

    /// Refuses a rate no run has; `file` names where it was asked for.
    ///
    /// # Errors
    /// `ATL-PROJECT-0048` for a rate that is not 1 to [`MAX_RATE_HZ`].
    pub fn check(&self, file: &str) -> Result<()> {
        if (1..=MAX_RATE_HZ).contains(&self.rate_hz) {
            return Ok(());
        }
        Err(bad(file, KEYS[0], RATE_REASON))
    }
}

fn bad(file: &str, key: &str, reason: &str) -> AtlasError {
    let key = if key.is_empty() {
        BOOT.to_owned()
    } else {
        format!("{BOOT}.{key}")
    };
    err!(BAD_RUN_SETTING, key = key, file = file, reason = reason)
}

/// A whole number of the settings that is not negative: the reader gives those as `UInt` and
/// only a negative one as `Int`.
fn whole(value: &Value) -> Option<u64> {
    match value {
        Value::UInt(n) => Some(*n),
        _ => None,
    }
}

/// A seed of the settings: any whole number of 64 bits with a sign, stored bit for bit (the
/// range `settings.set` takes).
fn seed(value: &Value) -> Option<u64> {
    let signed = match value {
        Value::UInt(n) => i64::try_from(*n).ok()?,
        Value::Int(n) => *n,
        _ => return None,
    };
    Some(u64::from_ne_bytes(signed.to_ne_bytes()))
}

/// The run values of the settings text `text` (read from `file`): the defaults
/// ([`RunValues::default`]) with `boot.rate_hz`, `boot.seed` and `boot.threads` where they are
/// set.
///
/// # Errors
/// The parse error of the settings document; `ATL-PROJECT-0048` naming the key when `boot` is
/// not a struct, the rate is not a whole number from 1 to [`MAX_RATE_HZ`], the seed is not a
/// whole number of 64 bits, or the threads are not a whole number from 0 to [`MAX_THREADS`].
pub fn run_values_of(file: &str, text: &str) -> Result<RunValues> {
    let mut out = RunValues::default();
    let document = parse_settings(file, text)?;
    let Some(section) = document.value.field(BOOT) else {
        return Ok(out);
    };
    if !matches!(section, Value::Struct(_)) {
        return Err(bad(file, "", "it must be a struct of settings"));
    }
    let [rate_key, seed_key, threads_key] = KEYS;
    if let Some(rate) = section.field(rate_key) {
        out.rate_hz = whole(rate)
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| bad(file, rate_key, RATE_REASON))?;
        out.check(file)?;
    }
    if let Some(value) = section.field(seed_key) {
        out.seed = seed(value).ok_or_else(|| {
            bad(
                file,
                seed_key,
                "it must be a whole number from -9223372036854775808 to 9223372036854775807",
            )
        })?;
    }
    if let Some(threads) = section.field(threads_key) {
        out.threads = whole(threads)
            .and_then(|n| usize::try_from(n).ok())
            .filter(|n| *n <= MAX_THREADS)
            .ok_or_else(|| {
                bad(
                    file,
                    threads_key,
                    "it must be a whole number from 0 (the automatic count) to 256",
                )
            })?;
    }
    Ok(out)
}

/// The run values of the project in `dir`: [`run_values_of`] over its settings document, or the
/// defaults when the project has no settings file.
///
/// # Errors
/// `ATL-PROJECT-0005` when the settings file exists but cannot be read; the errors of
/// [`run_values_of`].
pub fn run_values(dir: &Path, manifest: &Manifest) -> Result<RunValues> {
    match read_settings(dir, manifest)? {
        Some(text) => run_values_of(&manifest.settings, &text),
        None => Ok(RunValues::default()),
    }
}

/// The declarations of the run values of a project, which take the place of those of
/// `atlas_config::boot_specs` (the defaults of a program that embeds the core) in the catalogue.
pub(crate) fn run_specs() -> Vec<Spec> {
    let d = RunValues::default();
    let [rate, seed, threads] = KEYS.map(|key| format!("{BOOT}.{key}"));
    let whole = |n: u64| i64::try_from(n).unwrap_or(i64::MAX);
    vec![
        Spec::new(rate, i64::from(d.rate_hz))
            .range(1.0, f64::from(MAX_RATE_HZ))
            .unit("Hz")
            .scope(Scope::Simulation)
            .apply(Apply::Restart)
            .doc("Simulation ticks per second of every run of the project; scripts read the step as `dt()`. At most 480: a frame runs at most 8 ticks, so a window at 60 frames a second still keeps up with the clock"),
        Spec::new(seed, whole(d.seed))
            .scope(Scope::Simulation)
            .apply(Apply::Restart)
            .doc("Simulation seed (a 64-bit value stored bit for bit)"),
        Spec::new(threads, whole(d.threads as u64))
            .range(0.0, MAX_THREADS as f64)
            .scope(Scope::Engine)
            .apply(Apply::Restart)
            .doc("Worker threads of a run; 0 is the machine's threads less two for the main and render threads, 1 to 16; they never change a result"),
    ]
}

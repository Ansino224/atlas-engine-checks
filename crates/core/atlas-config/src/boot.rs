// fixed-constants: largest integer a float parses exactly
//! Engine boot parameters: the `boot.*` keys that make up an [`atlas_core::BootConfig`].
//!
//! `atlas-core` parses the command line and the environment into a `BootConfig`; this module maps
//! it to and from layered parameters, so boot options can come from a project file, a platform
//! preset, the user, the environment or the command line with a known origin, and so the
//! simulation-affecting ones (`rate_hz`, `seed`) enter the configuration hash.

use atlas_core::{BootConfig, ClockMode, Profile, Result};

use crate::spec::{Apply, Scope, Spec};
use crate::{Config, Layer, Value};

/// Largest integer parameter value (kept well inside `i64` so ranges stay exact in `f64`).
const MAX_COUNT: f64 = 9.0e15;

/// Declarations of the boot parameters, with the defaults of [`BootConfig::default`].
#[must_use]
pub fn boot_specs() -> Vec<Spec> {
    let defaults = BootConfig::default();
    let profiles: Vec<String> = Profile::ALL.iter().map(ToString::to_string).collect();
    let profile_names: Vec<&str> = profiles.iter().map(String::as_str).collect();
    vec![
        Spec::new("boot.profile", defaults.profile.to_string())
            .choices(&profile_names)
            .scope(Scope::Engine)
            .apply(Apply::Restart)
            .doc("Which parts of the engine start"),
        Spec::new("boot.clock", "real")
            .choices(&["real", "simulated"])
            .scope(Scope::Engine)
            .apply(Apply::Restart)
            .doc("Where simulation time comes from"),
        Spec::new("boot.rate_hz", i64::from(defaults.rate_hz))
            .range(1.0, 1_000_000.0)
            .unit("Hz")
            .scope(Scope::Simulation)
            .apply(Apply::Restart)
            .doc("Simulation ticks per second"),
        Spec::new("boot.seed", 0_i64)
            .scope(Scope::Simulation)
            .apply(Apply::Restart)
            .doc("Simulation seed (a 64-bit value stored bit for bit)"),
        Spec::new("boot.max_ticks", 0_i64)
            .range(0.0, MAX_COUNT)
            .scope(Scope::Engine)
            .apply(Apply::Restart)
            .doc("Tick limit of a headless run; 0 means unlimited"),
        Spec::new("boot.threads", 0_i64)
            .range(0.0, 4096.0)
            .scope(Scope::Engine)
            .apply(Apply::Restart)
            .doc("Worker threads; 0 means as many as the machine has"),
        Spec::new("boot.log_filter", defaults.log_filter)
            .scope(Scope::Engine)
            .apply(Apply::Restart)
            .doc("Log filter"),
    ]
}

/// Reads the effective boot parameters. `rest` (arguments left for the game) is not a parameter
/// and comes back empty.
#[must_use]
pub fn boot_config(config: &Config) -> BootConfig {
    let defaults = BootConfig::default();
    let profile = config
        .get_text("boot.profile")
        .and_then(Profile::parse)
        .unwrap_or(defaults.profile);
    let clock = match config.get_text("boot.clock") {
        Some("simulated") => ClockMode::Simulated,
        Some(_) => ClockMode::Real,
        None => defaults.clock,
    };
    let count = |key: &str| config.get_int(key).and_then(|v| u64::try_from(v).ok());
    BootConfig {
        profile,
        clock,
        rate_hz: count("boot.rate_hz")
            .and_then(|v| u32::try_from(v).ok())
            .unwrap_or(defaults.rate_hz),
        seed: config
            .get_int("boot.seed")
            .map_or(defaults.seed, |v| u64::from_ne_bytes(v.to_ne_bytes())),
        max_ticks: count("boot.max_ticks").filter(|v| *v > 0),
        threads: count("boot.threads")
            .filter(|v| *v > 0)
            .and_then(|v| usize::try_from(v).ok()),
        log_filter: config
            .get_text("boot.log_filter")
            .map_or(defaults.log_filter, str::to_owned),
        rest: Vec::new(),
    }
}

/// Stores a boot configuration (for example the result of parsing the command line) in a layer.
///
/// # Errors
/// The parameter error of the first value that does not fit its declaration (nothing is changed
/// before every value has been checked only per key; keys are written in order).
pub fn apply_boot(boot: &BootConfig, config: &mut Config, layer: Layer) -> Result<()> {
    let int = |v: u64| Value::Int(i64::from_ne_bytes(v.to_ne_bytes()));
    let clock = match boot.clock {
        ClockMode::Real => "real",
        ClockMode::Simulated => "simulated",
    };
    config.set(layer, "boot.profile", boot.profile.to_string().into())?;
    config.set(layer, "boot.clock", clock.into())?;
    config.set(layer, "boot.rate_hz", i64::from(boot.rate_hz).into())?;
    config.set(layer, "boot.seed", int(boot.seed))?;
    let ticks = i64::try_from(boot.max_ticks.unwrap_or(0)).unwrap_or(i64::MAX);
    config.set(layer, "boot.max_ticks", ticks.into())?;
    let threads = i64::try_from(boot.threads.unwrap_or(0)).unwrap_or(i64::MAX);
    config.set(layer, "boot.threads", threads.into())?;
    config.set(layer, "boot.log_filter", boot.log_filter.clone().into())?;
    Ok(())
}

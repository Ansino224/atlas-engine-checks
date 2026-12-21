//! Engine boot: profiles, clock and configuration from arguments and environment.

use std::fmt;

use crate::errors::INVALID_BOOT_OPTION;
use crate::{err, AtlasError, Result};

/// Boot profile: which parts of the engine are started.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Profile {
    /// A regular game: window, render, audio and input.
    Full,
    /// Simulation only, with no window, render, audio or input (tests, training, CI).
    Headless,
    /// Only the bare core (single-module tests).
    Minimal,
    /// The editor: everything in `Full` plus the tools.
    Editor,
    /// Dedicated server: simulation and networking, no graphics.
    Server,
}

impl Profile {
    /// All profiles.
    pub const ALL: [Self; 5] = [
        Self::Full,
        Self::Headless,
        Self::Minimal,
        Self::Editor,
        Self::Server,
    ];

    /// Parses a profile by name, ignoring case.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|p| p.to_string().eq_ignore_ascii_case(name))
    }

    /// Returns the clock the profile uses unless another one is requested.
    #[must_use]
    pub fn default_clock(self) -> ClockMode {
        match self {
            Self::Headless | Self::Minimal => ClockMode::Simulated,
            Self::Full | Self::Editor | Self::Server => ClockMode::Real,
        }
    }
}

impl fmt::Display for Profile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Full => "full",
            Self::Headless => "headless",
            Self::Minimal => "minimal",
            Self::Editor => "editor",
            Self::Server => "server",
        })
    }
}

/// Where simulation time comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClockMode {
    /// Real time: `run_frame` and `run_server` advance with the system clock.
    Real,
    /// No clock: advances only when ticks are requested (`run_ticks`, `run_headless`);
    /// reproducible.
    Simulated,
}

/// Boot configuration, read from defaults, environment and arguments (in that order; the
/// last one wins).
#[derive(Clone, Debug, PartialEq)]
pub struct BootConfig {
    /// Boot profile.
    pub profile: Profile,
    /// Simulation clock.
    pub clock: ClockMode,
    /// Ticks per second.
    pub rate_hz: u32,
    /// Simulation seed.
    pub seed: u64,
    /// Tick limit of a headless run (`None` = unlimited).
    pub max_ticks: Option<u64>,
    /// Worker threads (`None` = as many as the machine has).
    pub threads: Option<usize>,
    /// The run's log level (`--log=<level>`, read by [`crate::LogFilter::from_boot`]).
    pub log_filter: String,
    /// Arguments the engine does not recognize, in order, left for the game.
    pub rest: Vec<String>,
}

impl Default for BootConfig {
    fn default() -> Self {
        Self {
            profile: Profile::Full,
            clock: ClockMode::Real,
            rate_hz: 64,
            seed: 0,
            max_ticks: None,
            threads: None,
            log_filter: "info".to_owned(),
            rest: Vec::new(),
        }
    }
}

fn bad(option: &str, value: &str, reason: &str) -> AtlasError {
    err!(
        INVALID_BOOT_OPTION,
        option = option,
        value = value,
        reason = reason
    )
}

fn number<T: std::str::FromStr>(option: &str, value: &str) -> Result<T> {
    value
        .parse()
        .map_err(|_| bad(option, value, "expected a non-negative whole number"))
}

fn positive<T: std::str::FromStr + PartialEq + Default>(option: &str, value: &str) -> Result<T> {
    let parsed: T = number(option, value)?;
    if parsed == T::default() {
        return Err(bad(option, value, "must be greater than zero"));
    }
    Ok(parsed)
}

impl BootConfig {
    /// Reads the configuration from the arguments only.
    ///
    /// # Errors
    /// `ATL-CORE-0010` if an option has an invalid value or is missing one.
    pub fn from_args<I: IntoIterator<Item = String>>(args: I) -> Result<Self> {
        Self::from_env_and_args(|_| None, args)
    }

    /// Reads the configuration from the environment (`ATLAS_PROFILE`, `ATLAS_CLOCK`,
    /// `ATLAS_RATE`, `ATLAS_SEED`, `ATLAS_LOG`) and then from the arguments, which take
    /// priority.
    ///
    /// Options: `--headless`, `--server`, `--minimal`, `--editor`, `--profile=<name>`,
    /// `--clock=real|simulated`, `--rate=<hz>`, `--seed=<n>`, `--ticks=<n>`, `--threads=<n>`,
    /// `--log=<filter>`. Anything unrecognized goes to `rest`; `--` ends the engine options.
    /// An explicitly requested clock wins over the profile's clock, in any order.
    ///
    /// # Errors
    /// `ATL-CORE-0010` if an option has an invalid value or is missing one.
    pub fn from_env_and_args<E, I>(env: E, args: I) -> Result<Self>
    where
        E: Fn(&str) -> Option<String>,
        I: IntoIterator<Item = String>,
    {
        let mut config = Self::default();
        let mut explicit_clock = None;
        if let Some(value) = env("ATLAS_PROFILE") {
            config.set_profile("ATLAS_PROFILE", &value)?;
        }
        if let Some(value) = env("ATLAS_CLOCK") {
            explicit_clock = Some(parse_clock("ATLAS_CLOCK", &value)?);
        }
        if let Some(value) = env("ATLAS_RATE") {
            config.rate_hz = positive("ATLAS_RATE", &value)?;
        }
        if let Some(value) = env("ATLAS_SEED") {
            config.seed = number("ATLAS_SEED", &value)?;
        }
        if let Some(value) = env("ATLAS_LOG") {
            config.log_filter = value;
        }

        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            if arg == "--" {
                config.rest.extend(args);
                break;
            }
            let (key, value) = match arg.split_once('=') {
                Some((key, value)) => (key.to_owned(), Some(value.to_owned())),
                None => (arg.clone(), None),
            };
            let required = |option: &str| {
                value
                    .clone()
                    .ok_or_else(|| bad(option, "", "a value is required (`--option=value`)"))
            };
            match key.as_str() {
                "--headless" | "--server" | "--minimal" | "--editor" => {
                    if let Some(value) = &value {
                        return Err(bad(&key, value, "this flag takes no value"));
                    }
                    config.set_profile(&key, &key[2..])?;
                }
                "--profile" => config.set_profile(&key, &required(&key)?)?,
                "--clock" => explicit_clock = Some(parse_clock(&key, &required(&key)?)?),
                "--rate" => config.rate_hz = positive(&key, &required(&key)?)?,
                "--seed" => config.seed = number(&key, &required(&key)?)?,
                "--ticks" => config.max_ticks = Some(number(&key, &required(&key)?)?),
                "--threads" => config.threads = Some(positive(&key, &required(&key)?)?),
                "--log" => config.log_filter = required(&key)?,
                _ => config.rest.push(arg),
            }
        }
        if let Some(clock) = explicit_clock {
            config.clock = clock;
        }
        Ok(config)
    }

    fn set_profile(&mut self, option: &str, name: &str) -> Result<()> {
        let profile = Profile::parse(name).ok_or_else(|| {
            bad(
                option,
                name,
                "unknown profile (full, headless, minimal, editor, server)",
            )
        })?;
        self.profile = profile;
        self.clock = profile.default_clock();
        Ok(())
    }
}

fn parse_clock(option: &str, value: &str) -> Result<ClockMode> {
    match value.to_ascii_lowercase().as_str() {
        "real" => Ok(ClockMode::Real),
        "simulated" => Ok(ClockMode::Simulated),
        _ => Err(bad(option, value, "expected `real` or `simulated`")),
    }
}

#[cfg(test)]
#[path = "boot_tests.rs"]
mod tests;

//! Application: assembles modules, starts them according to the profile and advances them.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::errors::{
    INCOMPATIBLE_MODULES, MODULE_NOT_READY, MODULE_SKIPPED, REAL_CLOCK_REQUIRED, UNBOUNDED_RUN,
};
use crate::module::{providers_of, resolve_order};
use crate::{
    err, BootConfig, ClockMode, Context, Diagnostic, Diagnostics, FixedTime, Module, Profile,
    Resources, Result,
};

/// Why a run ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExitReason {
    /// The tick limit was reached.
    MaxTicks,
    /// A module requested termination (`Context::request_exit`).
    Requested,
    /// The stop signal was set (`run_server`).
    Stopped,
}

/// Result of a complete run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExitStatus {
    /// Process exit code (0 if it ended without requesting another).
    pub code: i32,
    /// Ticks simulated during the run.
    pub ticks: u64,
    /// Reason the run ended.
    pub reason: ExitReason,
}

/// What started, what was skipped, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BootReport {
    /// Profile the app was started with.
    pub profile: Profile,
    /// Modules started, in startup order.
    pub started: Vec<&'static str>,
    /// Modules skipped, with the reason.
    pub skipped: Vec<(&'static str, String)>,
}

/// Builds an [`App`] from modules.
#[derive(Default)]
pub struct AppBuilder {
    modules: Vec<Box<dyn Module>>,
    config: BootConfig,
    ready_timeout: Option<Duration>,
}

/// The modules that run, in startup order, and the ones skipped with the reason.
type Selection = (Vec<usize>, Vec<(&'static str, String)>);

/// How long start-up waits for modules that are not ready (see [`Module::ready`]).
const READY_TIMEOUT: Duration = Duration::from_secs(30);

impl AppBuilder {
    /// Creates a builder with the `Full` profile and 64 steps per second.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Uses a full boot configuration (profile, clock, rate, seed, ...).
    #[must_use]
    pub fn config(mut self, config: BootConfig) -> Self {
        self.config = config;
        self
    }

    /// Sets the boot profile and its matching clock.
    #[must_use]
    pub fn profile(mut self, profile: Profile) -> Self {
        self.config.profile = profile;
        self.config.clock = profile.default_clock();
        self
    }

    /// Sets the fixed-step rate.
    #[must_use]
    pub fn fixed_rate(mut self, rate_hz: u32) -> Self {
        self.config.rate_hz = rate_hz;
        self
    }

    /// Sets how long start-up waits for modules that are not [ready](Module::ready); 30 seconds
    /// by default.
    #[must_use]
    pub fn ready_timeout(mut self, wait: Duration) -> Self {
        self.ready_timeout = Some(wait);
        self
    }

    /// Registers a module.
    #[must_use]
    pub fn add_module(mut self, module: impl Module + 'static) -> Self {
        self.modules.push(Box::new(module));
        self
    }

    /// Which of the modules, in startup order, run in `profile`, and which are skipped and why:
    /// a module is skipped when it does not support the profile, when a module it depends on was
    /// skipped, or when every other module that provides a service it requires was skipped.
    ///
    /// # Errors
    /// `ATL-CORE-0017` if two active modules exclude each other.
    fn select(&self, order: &[usize], profile: Profile) -> Result<Selection> {
        let mut active = Vec::with_capacity(order.len());
        let mut skipped: Vec<(&'static str, String)> = Vec::new();
        for &i in order {
            let module = &self.modules[i];
            let reason = if module.profiles().contains(&profile) {
                module
                    .dependencies()
                    .iter()
                    .find(|dependency| skipped.iter().any(|(name, _)| name == *dependency))
                    .map(|dependency| format!("it depends on the skipped module `{dependency}`"))
                    .or_else(|| {
                        module
                            .requires()
                            .iter()
                            .find(|service| self.all_providers_skipped(service, &skipped))
                            .map(|service| {
                                format!(
                                    "every module that provides the service `{service}` was skipped"
                                )
                            })
                    })
            } else {
                Some("it does not support this profile".to_owned())
            };
            match reason {
                Some(reason) => skipped.push((module.name(), reason)),
                None => active.push(i),
            }
        }
        for &i in &active {
            for &service in self.modules[i].incompatible() {
                let clash = active
                    .iter()
                    .find(|&&j| j != i && self.modules[j].provides().contains(&service));
                if let Some(&j) = clash {
                    return Err(err!(
                        INCOMPATIBLE_MODULES,
                        module = self.modules[i].name(),
                        other = self.modules[j].name(),
                        service = service
                    ));
                }
            }
        }
        Ok((active, skipped))
    }

    /// Whether every provider of `service` was skipped.
    fn all_providers_skipped(&self, service: &str, skipped: &[(&'static str, String)]) -> bool {
        // `resolve_order` made sure the service has a provider. A module that provides it itself
        // is never in `skipped` yet, so it satisfies its own requirement.
        providers_of(&self.modules, service).iter().all(|&j| {
            skipped
                .iter()
                .any(|(name, _)| *name == self.modules[j].name())
        })
    }

    /// Resolves the order, skips modules that do not support the profile (and those that
    /// depend on them) and starts the rest. The configuration is stored as a resource
    /// (`BootConfig`).
    ///
    /// # Errors
    /// Dependency errors, an invalid rate, or an `init` failure (modules already started are
    /// shut down in reverse order).
    pub fn build(self) -> Result<App> {
        let order = resolve_order(&self.modules)?;
        let config = self.config.clone();
        let ready_timeout = self.ready_timeout;
        let (active, skipped) = self.select(&order, config.profile)?;
        let diagnostics = Diagnostics::default();
        for (name, reason) in &skipped {
            diagnostics.report(
                Diagnostic::new(
                    &MODULE_SKIPPED,
                    &[
                        ("module", (*name).to_owned()),
                        ("profile", config.profile.to_string()),
                        ("reason", reason.clone()),
                    ],
                )
                .with_subject(format!("module:{name}")),
            );
        }
        let mut resources = Resources::default();
        resources.insert(diagnostics);
        resources.insert(config.clone());
        let report = BootReport {
            profile: config.profile,
            started: active.iter().map(|&i| self.modules[i].name()).collect(),
            skipped,
        };
        let mut app = App {
            modules: self.modules,
            order: active,
            ctx: Context {
                time: FixedTime::new(config.rate_hz)?,
                resources,
                exit: None,
            },
            started: 0,
            config,
            report,
        };
        for pos in 0..app.order.len() {
            let i = app.order[pos];
            if let Err(e) = app.modules[i].init(&mut app.ctx) {
                app.shutdown();
                return Err(e);
            }
            app.started = pos + 1;
        }
        if let Err(e) = app.finish_startup(ready_timeout.unwrap_or(READY_TIMEOUT)) {
            app.shutdown();
            return Err(e);
        }
        Ok(app)
    }
}

/// Running application: started modules and their context.
pub struct App {
    modules: Vec<Box<dyn Module>>,
    order: Vec<usize>,
    ctx: Context,
    started: usize,
    config: BootConfig,
    report: BootReport,
}

impl App {
    /// Polls `ready` until every started module says so, then calls `finish` and `cleanup` on
    /// all of them, each in startup order.
    fn finish_startup(&mut self, wait: Duration) -> Result<()> {
        let deadline = Instant::now() + wait;
        let mut pending: Vec<usize> = self.order.clone();
        loop {
            let mut still = Vec::new();
            for &i in &pending {
                if !self.modules[i].ready(&mut self.ctx)? {
                    still.push(i);
                }
            }
            pending = still;
            if pending.is_empty() {
                break;
            }
            if Instant::now() >= deadline {
                let names: Vec<&str> = pending.iter().map(|&i| self.modules[i].name()).collect();
                return Err(err!(
                    MODULE_NOT_READY,
                    millis = wait.as_millis(),
                    modules = names.join(", ")
                ));
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        for pos in 0..self.order.len() {
            let i = self.order[pos];
            self.modules[i].finish(&mut self.ctx)?;
        }
        for pos in 0..self.order.len() {
            let i = self.order[pos];
            self.modules[i].cleanup(&mut self.ctx);
        }
        Ok(())
    }

    /// Returns the shared context (clock and resources).
    #[must_use]
    pub fn context(&self) -> &Context {
        &self.ctx
    }

    /// Returns the configuration the app was started with.
    #[must_use]
    pub fn config(&self) -> &BootConfig {
        &self.config
    }

    /// Returns which modules started and which were skipped.
    #[must_use]
    pub fn boot_report(&self) -> &BootReport {
        &self.report
    }

    /// Runs one fixed step of all modules.
    ///
    /// # Errors
    /// Returns the first module error.
    pub fn tick(&mut self) -> Result<()> {
        for pos in 0..self.started {
            let i = self.order[pos];
            self.modules[i].update(&mut self.ctx)?;
        }
        self.ctx.time.mark_tick();
        Ok(())
    }

    /// Runs exactly `n` fixed steps without consulting any clock (works in any mode).
    ///
    /// # Errors
    /// Returns the first module error.
    pub fn run_ticks(&mut self, n: u64) -> Result<()> {
        for _ in 0..n {
            self.tick()?;
        }
        Ok(())
    }

    fn require_real_clock(&self, operation: &str) -> Result<()> {
        if self.config.clock == ClockMode::Real {
            Ok(())
        } else {
            Err(err!(REAL_CLOCK_REQUIRED, operation = operation))
        }
    }

    /// Adds real time and runs the fixed steps that are due; returns how many.
    ///
    /// # Errors
    /// `ATL-CORE-0011` with a simulated clock; the first module error.
    pub fn run_frame(&mut self, real_dt: f64) -> Result<u32> {
        self.require_real_clock("run_frame")?;
        let steps = self.ctx.time.advance(real_dt);
        for _ in 0..steps {
            self.tick()?;
        }
        Ok(steps)
    }

    /// Runs headless until the configured tick limit or until a module requests exit,
    /// whichever comes first.
    ///
    /// # Errors
    /// `ATL-CORE-0013` if there is no tick limit; the first module error.
    pub fn run_headless(&mut self) -> Result<ExitStatus> {
        let Some(max_ticks) = self.config.max_ticks else {
            return Err(err!(UNBOUNDED_RUN));
        };
        let mut ticks = 0;
        while ticks < max_ticks {
            self.tick()?;
            ticks += 1;
            if let Some(code) = self.ctx.exit {
                return Ok(ExitStatus {
                    code,
                    ticks,
                    reason: ExitReason::Requested,
                });
            }
        }
        Ok(ExitStatus {
            code: 0,
            ticks,
            reason: ExitReason::MaxTicks,
        })
    }

    /// Loop for a server or a game without a UI: advances with the real clock until `stop`
    /// is set or a module requests exit.
    ///
    /// # Errors
    /// `ATL-CORE-0011` with a simulated clock; the first module error.
    pub fn run_server(&mut self, stop: &AtomicBool) -> Result<ExitStatus> {
        self.require_real_clock("run_server")?;
        let mut ticks = 0_u64;
        let mut last = Instant::now();
        loop {
            if stop.load(Ordering::Relaxed) {
                return Ok(ExitStatus {
                    code: 0,
                    ticks,
                    reason: ExitReason::Stopped,
                });
            }
            let now = Instant::now();
            let steps = self.run_frame(now.duration_since(last).as_secs_f64())?;
            last = now;
            ticks += u64::from(steps);
            if let Some(code) = self.ctx.exit {
                return Ok(ExitStatus {
                    code,
                    ticks,
                    reason: ExitReason::Requested,
                });
            }
            std::thread::sleep(Duration::from_secs_f64(self.ctx.time.dt() / 2.0));
        }
    }

    /// Shuts down the started modules in reverse order. Idempotent.
    pub fn shutdown(&mut self) {
        while self.started > 0 {
            self.started -= 1;
            let i = self.order[self.started];
            self.modules[i].shutdown(&mut self.ctx);
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
#[path = "app_tests.rs"]
mod tests;

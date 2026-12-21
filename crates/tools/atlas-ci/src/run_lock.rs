//! The machine lock of `atlas-ci run` and the load of its steps (moved out of `run.rs`, which
//! neared the size limit).
//!
//! The lock is taken once, before the first step that may compile. The load of each step comes
//! from a [`StepWatch`] that lives for the whole run ([`crate::step_load`]).

use std::io::Write;
use std::time::Instant;

use crate::console::say;
use crate::run_report::StepRecord;
use crate::step_load::{judge, others_between, own_share, Held, Span, StepLoad, StepWatch};

/// Waits shorter than this many seconds are not worth a line.
const LOCK_WAIT_SHOWN: f64 = 0.5; // fixed: a free lock takes microseconds

/// The machine lock of the run: taken once, before the first step that may compile.
#[derive(Default)]
pub(crate) struct LockState {
    guard: Option<crate::lock::Guard>,
    tried: bool,
    /// Seconds spent waiting for the lock.
    pub(crate) waited: f64,
    /// Another holder of the lock was seen at a step boundary or while a step worked
    /// ([`crate::step_budget`]).
    pub(crate) shared: bool,
    /// The tier of the run: a T2 or T3 asks for the lock before every queued T1.
    pub(crate) tier: Option<crate::tier::Tier>,
}

impl LockState {
    /// Prints the lock wait when it was long enough to matter.
    pub(crate) fn show_wait(&self, out: &mut dyn Write) {
        if self.waited >= LOCK_WAIT_SHOWN {
            let waited = self.waited;
            say(
                out,
                &format!("lock wait: {waited:.1} s (not part of the step times)"),
            );
        }
    }

    /// The token of this run's permit: its own, or the one a parent holder handed down.
    pub(crate) fn mine(&self) -> Option<u128> {
        self.guard.as_ref().map(|g| g.owner().token).or_else(|| {
            std::env::var("ATLAS_LOCK_TOKEN")
                .ok()
                .and_then(|t| t.parse().ok())
        })
    }

    /// Looks once whether a build other than this run holds a permit of the lock.
    pub(crate) fn look(&mut self) {
        let Ok(config) = crate::lock::Config::from_process_env() else {
            return;
        };
        let base = crate::lock_permits::base_of(&config.path);
        let slots = crate::lock_permits::permits(&base);
        self.shared |= crate::lock_permits::others_holding(&slots, self.mine()) > 0;
    }

    /// Takes the lock unless it was tried before or a parent holds it.
    pub(crate) fn ensure(&mut self) -> Result<(), String> {
        if self.tried {
            return Ok(());
        }
        self.tried = true;
        if crate::lock::held_by_parent() {
            return Ok(());
        }
        let clock = Instant::now();
        let config = crate::lock::Config::from_process_env()?;
        let tier = self.tier.unwrap_or(crate::tier::Tier::T2);
        let asked = std::env::var("ATLAS_LOCK_PRIORITY").ok();
        let owner = crate::lock::Owner {
            pid: std::process::id(),
            started: crate::lock::now_secs(),
            token: crate::lock::now_nanos(),
            command: format!("atlas-ci run --tier {tier}"),
        };
        let guard = crate::lock::acquire_as(
            &config,
            &crate::lock::process_alive,
            owner,
            crate::lock_queue::Priority::for_run(tier, asked.as_deref()),
            &mut std::io::stderr(),
        );
        self.waited = clock.elapsed().as_secs_f64();
        self.guard = Some(guard?);
        Ok(())
    }
}

/// The lock of a run and the watch of its steps (two fields, so the step closures can borrow
/// them apart).
pub(crate) struct RunState {
    /// The machine lock.
    pub(crate) lock: LockState,
    /// The load of the steps.
    pub(crate) watch: StepWatch,
}

impl RunState {
    /// No lock yet for a run of `tier`, and the watch started.
    pub(crate) fn start(tier: crate::tier::Tier) -> Self {
        Self {
            lock: LockState {
                tier: Some(tier),
                ..LockState::default()
            },
            watch: watch(),
        }
    }
}

/// The watch of a real run: the lock of the environment and the CPU reader.
fn watch() -> StepWatch {
    let path = crate::lock::Config::from_process_env().map_or_else(
        |_| std::env::temp_dir().join(crate::lock::FILE_NAME),
        |config| config.path,
    );
    let base = crate::lock_permits::base_of(&path);
    StepWatch::start(base, crate::step_load::LOOK_EVERY, true)
}

/// The share of the machine this run's build may use (1 when the machine cannot be read).
pub(crate) fn share() -> f64 {
    crate::machine_room::Machine::from_env(&|name| std::env::var(name).ok())
        .map_or(1.0, |m| own_share(m.jobs, m.threads))
}

/// Gives each record the load of the span its step ran in (matched by name); returns true when
/// another holder was seen in any of them.
pub(crate) fn attach_loads(
    records: &mut [StepRecord],
    spans: &[(String, Span)],
    looks: &[Held],
    mine: Option<u128>,
    share: f64,
) -> bool {
    let mut seen = false;
    for record in records.iter_mut() {
        let Some((_, span)) = spans.iter().find(|(name, _)| *name == record.name) else {
            continue;
        };
        let others = others_between(looks, span.start, span.end, mine);
        seen |= others > 0;
        record.load = Some(StepLoad {
            busy: span.busy,
            others,
            loaded: judge(span.busy, others, share),
        });
    }
    seen
}

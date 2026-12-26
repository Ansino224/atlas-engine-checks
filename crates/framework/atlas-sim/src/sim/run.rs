//! Running one system inside the failure boundary: the setup of a run, the panic and error
//! containment, and the failure policies (retry, degrade, quarantine). A child of the `sim`
//! module; `Simulation` drives it from `execute` and `run_batch`.

use std::any::Any;
use std::panic::{catch_unwind, AssertUnwindSafe};

use atlas_core::{AtlasError, Diagnostic, Diagnostics, Resources, Result};
use atlas_ecs::{Access, Commands, PartRoom, World, WorldPart};
use atlas_jobs::JobSystem;
use atlas_math::{fnv1a64, Seed};

use crate::errors::{
    SYSTEM_DEGRADED, SYSTEM_FAILED, SYSTEM_PANICKED, SYSTEM_QUARANTINED, SYSTEM_RETRIED,
};
use crate::system::{Body, ParFn, SystemFn};
use crate::{Event, FailurePolicy, ParContext, SimContext, System};

/// One system of a batch with its part of the world and the result of its first attempt.
pub(super) struct Task<'a> {
    pub(super) body: &'a mut Body,
    pub(super) access: &'a Access,
    pub(super) room: &'a mut PartRoom,
    pub(super) part: Option<WorldPart<'a>>,
    pub(super) setup: Option<Setup>,
    pub(super) outcome: Option<Outcome>,
}

/// What went wrong in a run of a system.
pub(super) enum Failure {
    Error(AtlasError),
    Panic(String),
}

/// What `handle_failure` asks to do next.
pub(super) enum Next {
    Done,
    RunFallback,
}

/// Parts of the simulation needed by one run of a system.
pub(super) struct Env<'a> {
    pub(super) world: &'a mut World,
    pub(super) resources: &'a mut Resources,
    pub(super) jobs: &'a JobSystem,
    pub(super) diagnostics: &'a Diagnostics,
    pub(super) seed: Seed,
    pub(super) tick: u64,
    pub(super) base_dt: f64,
    /// The events due this tick, in dispatch order.
    pub(super) events: &'a [Event],
}

fn panic_message(payload: &(dyn Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "non-string panic payload".to_owned())
}

/// What a run of a system needs besides the world.
pub(super) struct Setup {
    pub(super) dt: f64,
    pub(super) slice_index: u32,
    pub(super) slice_count: u32,
    pub(super) rng: atlas_math::Pcg32,
    pub(super) tick: u64,
}

pub(super) fn setup_of(system: &System, seed: Seed, tick: u64, base_dt: f64) -> Setup {
    // The time since the last run, so a run that was deferred makes up the ticks it waited;
    // the first run sees one period.
    let ticks = system
        .last_run
        .map_or(u64::from(system.period), |last| tick.saturating_sub(last));
    Setup {
        dt: base_dt * ticks as f64,
        slice_index: u32::try_from(system.runs % u64::from(system.slices)).unwrap_or(0),
        slice_count: system.slices,
        rng: seed
            .derive(fnv1a64(system.name.as_bytes()))
            .derive(tick)
            .rng(),
        tick,
    }
}

/// What a successful run leaves to apply: its commands and the events it scheduled.
pub(super) struct Effects {
    pub(super) commands: Commands,
    pub(super) events: Vec<(u64, Event)>,
}

pub(super) type Outcome = std::result::Result<Effects, Failure>;

fn outcome_of(
    result: std::thread::Result<Result<()>>,
    commands: Commands,
    events: Vec<(u64, Event)>,
) -> Outcome {
    match result {
        Ok(Ok(())) => Ok(Effects { commands, events }),
        Ok(Err(error)) => Err(Failure::Error(error)),
        Err(payload) => Err(Failure::Panic(panic_message(&*payload))),
    }
}

/// The access a system declared, in the form the ECS splits the world by.
pub(super) fn ecs_access(system: &System) -> Access {
    let mut access = Access::new();
    for read in &system.reads {
        access = access.read_id(read.id, read.name);
    }
    for write in &system.writes {
        access = access.write_id(write.id, write.name);
    }
    access
}

fn run_exclusive(run: &mut SystemFn, env: &mut Env<'_>, setup: Setup) -> Outcome {
    let mut commands = Commands::new();
    let mut scheduled = Vec::new();
    let result = {
        let mut ctx = SimContext {
            world: &mut *env.world,
            resources: &mut *env.resources,
            commands: &mut commands,
            jobs: env.jobs,
            diagnostics: env.diagnostics,
            tick: setup.tick,
            dt: setup.dt,
            rng: setup.rng,
            slice_index: setup.slice_index,
            slice_count: setup.slice_count,
            events: env.events,
            scheduled: &mut scheduled,
        };
        catch_unwind(AssertUnwindSafe(|| run(&mut ctx)))
    };
    outcome_of(result, commands, scheduled)
}

/// Runs a parallel system on its part of the world, and gives back the lists of the part.
pub(super) fn run_in_part(
    run: &mut ParFn,
    part: WorldPart<'_>,
    jobs: &JobSystem,
    diagnostics: &Diagnostics,
    events: &[Event],
    setup: Setup,
) -> (Outcome, PartRoom) {
    let mut commands = Commands::new();
    let mut scheduled = Vec::new();
    let (result, room) = {
        let mut ctx = ParContext {
            world: part,
            commands: &mut commands,
            jobs,
            diagnostics,
            tick: setup.tick,
            dt: setup.dt,
            rng: setup.rng,
            slice_index: setup.slice_index,
            slice_count: setup.slice_count,
            events,
            scheduled: &mut scheduled,
        };
        let result = catch_unwind(AssertUnwindSafe(|| run(&mut ctx)));
        (result, ctx.world.into_room())
    };
    (outcome_of(result, commands, scheduled), room)
}

/// Runs the system once (or its fallback if it already degraded), contained within the
/// failure boundary. A parallel system run this way gets its part of the world alone.
pub(super) fn run_attempt(system: &mut System, env: &mut Env<'_>) -> Outcome {
    let setup = setup_of(system, env.seed, env.tick, env.base_dt);
    match (&mut system.body, system.degraded, system.fallback.as_mut()) {
        (_, true, Some(fallback)) => run_exclusive(fallback, env, setup),
        (Body::Exclusive(run), _, _) => run_exclusive(run, env, setup),
        (Body::Parallel(run), _, _) => match env.world.split([&system.access]) {
            Ok(mut parts) if parts.len() == 1 => {
                let part = parts.remove(0);
                run_in_part(run, part, env.jobs, env.diagnostics, env.events, setup).0
            }
            Ok(_) => Err(Failure::Panic("the world was not split in one".into())),
            Err(error) => Err(Failure::Error(error)),
        },
    }
}

/// Reports that a system needed more than one attempt to succeed.
pub(super) fn report_retry(system: &System, attempts: u32, diagnostics: &Diagnostics) {
    diagnostics.report(
        Diagnostic::new(
            &SYSTEM_RETRIED,
            &[
                ("system", system.name.to_string()),
                ("attempts", attempts.to_string()),
            ],
        )
        .with_subject(subject(system)),
    );
}

fn subject(system: &System) -> String {
    format!("system:{}", system.name)
}

/// Records the failure and applies the policy; returns an error only with `FailFast`.
pub(super) fn handle_failure(
    system: &mut System,
    failure: Failure,
    policy: FailurePolicy,
    tick: u64,
    diagnostics: &Diagnostics,
) -> Result<Next> {
    let name = system.name.to_string();
    let (diagnostic, original) = match failure {
        Failure::Error(error) => (
            Diagnostic::new(
                &SYSTEM_FAILED,
                &[("system", name.clone()), ("error", error.to_string())],
            )
            .with_cause(error.to_string()),
            Some(error),
        ),
        Failure::Panic(message) => (
            Diagnostic::new(
                &SYSTEM_PANICKED,
                &[("system", name.clone()), ("message", message)],
            ),
            None,
        ),
    };
    let diagnostic = diagnostic
        .with_subject(subject(system))
        .with_context("tick", tick.to_string());
    diagnostics.report(diagnostic.clone());

    system.failures.push_back(tick);
    if let Some((_, window)) = system.breaker {
        while system.failures.front().is_some_and(|f| tick - f >= window) {
            system.failures.pop_front();
        }
    }

    let mut next = Next::Done;
    match policy {
        FailurePolicy::FailFast => {
            return Err(original.unwrap_or_else(|| AtlasError::coded(diagnostic)));
        }
        FailurePolicy::Quarantine => quarantine(system, tick, diagnostics),
        FailurePolicy::Degrade if system.fallback.is_some() && !system.degraded => {
            system.degraded = true;
            diagnostics.report(
                Diagnostic::new(&SYSTEM_DEGRADED, &[("system", name)])
                    .with_subject(subject(system)),
            );
            next = Next::RunFallback;
        }
        FailurePolicy::Skip | FailurePolicy::Retry { .. } | FailurePolicy::Degrade => {}
    }
    if let Some((errors, _)) = system.breaker {
        if !system.quarantined && system.failures.len() >= errors as usize {
            quarantine(system, tick, diagnostics);
        }
    }
    Ok(next)
}

fn quarantine(system: &mut System, tick: u64, diagnostics: &Diagnostics) {
    if system.quarantined {
        return;
    }
    system.quarantined = true;
    let window = system.breaker.map_or(0, |(_, w)| w);
    diagnostics.report(
        Diagnostic::new(
            &SYSTEM_QUARANTINED,
            &[
                ("system", system.name.to_string()),
                ("failures", system.failures.len().to_string()),
                ("window", window.to_string()),
            ],
        )
        .with_subject(subject(system))
        .with_context("tick", tick.to_string()),
    );
}

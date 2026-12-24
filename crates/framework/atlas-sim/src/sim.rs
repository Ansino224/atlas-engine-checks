//! Simulation: world, resources and system scheduler.

use atlas_core::{err, AtlasError, Diagnostic, Diagnostics, FixedTime, Resources, Result};
use atlas_ecs::{Access, World};
use atlas_jobs::JobSystem;
use atlas_math::Seed;

use crate::agenda::Agenda;
use crate::errors::{
    DUPLICATE_GROUP, EVENT_IN_THE_PAST, SCHEDULE_AMBIGUOUS, SCHEDULE_AMBIGUOUS_STRICT,
    UNKNOWN_GROUP,
};
use crate::schedule::{self, GroupNode, Node, Schedule};
use crate::system::{static_name, Body, Name};
use crate::{Clock, Event, FailurePolicy, System, SystemClock, SystemGroup};

mod events;
mod run;
use run::{ecs_access, handle_failure, report_retry, run_attempt, run_in_part, setup_of};
use run::{Env, Failure, Next, Outcome, Task};

/// Configuration of a simulation.
#[derive(Clone, Copy, Debug)]
pub struct SimConfig {
    /// Seed of the whole simulation.
    pub seed: Seed,
    /// Ticks per simulated second.
    pub rate_hz: u32,
    /// Worker threads (the default leaves the main and render threads free:
    /// `atlas_jobs::auto_workers`).
    pub threads: usize,
}

impl Default for SimConfig {
    fn default() -> Self {
        Self {
            seed: Seed::new(0),
            rate_hz: 64,
            threads: atlas_jobs::auto_workers(),
        }
    }
}

/// World, resources and systems that advance together tick by tick, deterministically.
pub struct Simulation {
    /// Entities and components.
    pub world: World,
    /// Global resources.
    pub resources: Resources,
    /// Simulation diagnostics.
    pub diagnostics: Diagnostics,
    systems: Vec<System>,
    groups: Vec<SystemGroup>,
    jobs: JobSystem,
    time: FixedTime,
    seed: Seed,
    tick: u64,
    budget: Option<u32>,
    stats: SimStats,
    default_policy: FailurePolicy,
    schedule: Option<Schedule>,
    strict_schedule: bool,
    paused: bool,
    time_scale: f64,
    /// Events waiting for their tick (the discrete-event mode, `sim/events.rs`).
    agenda: Agenda,
    /// The events due on the tick being run, in dispatch order.
    due_events: Vec<Event>,
}

/// Simulation counters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SimStats {
    /// Number of times a system was deferred for lack of budget.
    pub deferred: u64,
    /// Total cost of the systems run in the last tick.
    pub last_cost: u32,
}

impl Simulation {
    /// Creates an empty simulation.
    ///
    /// # Errors
    /// If the rate or the thread count is 0.
    pub fn new(config: SimConfig) -> Result<Self> {
        Ok(Self {
            world: World::new(),
            resources: Resources::default(),
            diagnostics: Diagnostics::default(),
            systems: Vec::new(),
            groups: Vec::new(),
            jobs: JobSystem::new(config.threads)?,
            time: FixedTime::new(config.rate_hz)?,
            seed: config.seed,
            tick: 0,
            budget: None,
            stats: SimStats::default(),
            default_policy: FailurePolicy::Skip,
            schedule: None,
            strict_schedule: false,
            paused: false,
            time_scale: 1.0,
            agenda: Agenda::default(),
            due_events: Vec::new(),
        })
    }

    /// Registers a system.
    pub fn add(&mut self, system: System) {
        self.systems.push(system);
        self.schedule = None;
    }

    /// Registers a system group. Names are unique.
    ///
    /// # Errors
    /// `ATL-SIM-0012` if a group with the same name is already registered.
    pub fn add_group(&mut self, group: SystemGroup) -> Result<()> {
        if self.groups.iter().any(|g| g.name == group.name) {
            return Err(err!(DUPLICATE_GROUP, group = group.name));
        }
        self.groups.push(group);
        self.schedule = None;
        Ok(())
    }

    /// Enables or disables the group called `name`: while disabled, its systems do not run (their
    /// place in the order is kept, so the others run as they would without them). Returns `false`
    /// if there is no such group.
    pub fn set_group_enabled(&mut self, name: &str, enabled: bool) -> bool {
        let Some(group) = self.groups.iter_mut().find(|g| g.name == name) else {
            return false;
        };
        group.enabled = enabled;
        true
    }

    /// In strict mode an unordered conflict between systems makes the schedule an error
    /// instead of a warning (the default).
    pub fn set_strict_schedule(&mut self, strict: bool) {
        self.strict_schedule = strict;
        self.schedule = None;
    }

    /// Returns the fixed order of the systems, resolving it on first use and after any change
    /// to the set of systems. Conflicts that nothing orders are reported to the diagnostics
    /// hub (once per resolution).
    ///
    /// # Errors
    /// `ATL-SIM-0007` for a constraint naming an unknown system, `ATL-SIM-0008` for a cycle,
    /// `ATL-SIM-0010` for an unordered conflict in strict mode.
    pub fn schedule(&mut self) -> Result<&Schedule> {
        if self.schedule.is_none() {
            let (built, memberships) = self.resolve()?;
            for ambiguity in built.ambiguities() {
                let arguments = [
                    ("first", ambiguity.first.to_string()),
                    ("second", ambiguity.second.to_string()),
                    ("data", ambiguity.data.join(", ")),
                ];
                if self.strict_schedule {
                    return Err(AtlasError::Coded(Box::new(Diagnostic::new(
                        &SCHEDULE_AMBIGUOUS_STRICT,
                        &arguments,
                    ))));
                }
                self.diagnostics
                    .report(Diagnostic::new(&SCHEDULE_AMBIGUOUS, &arguments));
            }
            let groups = &self.groups;
            for (system, group) in self.systems.iter_mut().zip(memberships) {
                let cadence = group.map_or(1, |g| groups[g].every);
                system.group = group;
                system.period = system.every.saturating_mul(cadence);
            }
            self.schedule = Some(built);
        }
        self.schedule
            .as_ref()
            .ok_or_else(|| AtlasError::Internal("the schedule was not stored".into()))
    }

    /// Resolves the group names of the systems and of the group constraints, and builds the order.
    /// Returns the order and the index of the group of each system.
    ///
    /// # Errors
    /// `ATL-SIM-0011` for a name that is not a registered group, and the errors of
    /// [`schedule::build`].
    fn resolve(&self) -> Result<(Schedule, Vec<Option<usize>>)> {
        let index_of = |name: &str| self.groups.iter().position(|g| g.name == name);
        let mut memberships = Vec::with_capacity(self.systems.len());
        for system in &self.systems {
            let group = match &system.group_name {
                None => None,
                Some(name) => Some(
                    index_of(name.as_ref())
                        .ok_or_else(|| err!(UNKNOWN_GROUP, from = system.name, group = name))?,
                ),
            };
            memberships.push(group);
        }
        let mut group_nodes = Vec::with_capacity(self.groups.len());
        for group in &self.groups {
            let resolve_all = |names: &[Name]| -> Result<Vec<usize>> {
                names
                    .iter()
                    .map(|name| {
                        index_of(name.as_ref())
                            .ok_or_else(|| err!(UNKNOWN_GROUP, from = group.name, group = name))
                    })
                    .collect()
            };
            group_nodes.push(GroupNode {
                name: group.name.as_ref(),
                before: resolve_all(&group.before)?,
                after: resolve_all(&group.after)?,
            });
        }
        let nodes: Vec<Node<'_>> = self
            .systems
            .iter()
            .zip(&memberships)
            .map(|(s, &group)| Node {
                name: &s.name,
                priority: s.priority,
                before: &s.before,
                after: &s.after,
                before_weak: &s.before_weak,
                after_weak: &s.after_weak,
                reads: &s.reads,
                writes: &s.writes,
                placed: s.place == crate::system::Place::Kept,
                group,
            })
            .collect();
        let built = schedule::build(&nodes, &group_nodes)?;
        Ok((built, memberships))
    }

    /// Sets the work budget per tick (`None` = unlimited). Systems that do not fit are deferred
    /// to the next tick, where they go first; the first system of a tick always runs.
    pub fn set_budget(&mut self, units: Option<u32>) {
        self.budget = units;
    }

    /// Returns the simulation counters.
    #[must_use]
    pub fn stats(&self) -> SimStats {
        self.stats
    }

    /// Pauses or resumes the clock: while paused, [`Simulation::run_frame`] runs no tick.
    /// [`Simulation::step`] still runs one, to step a paused simulation by hand.
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    /// Whether the clock is paused.
    #[must_use]
    pub fn is_paused(&self) -> bool {
        self.paused
    }

    /// Sets how many simulated seconds pass per real second in [`Simulation::run_frame`] (1 is
    /// real time, 0.5 slow motion, 0 stops the clock). The step stays the same, so the result of
    /// each tick does not change; only how many ticks a frame makes due.
    ///
    /// # Errors
    /// `InvalidArgument` if `scale` is negative or not finite; the scale is then unchanged.
    pub fn set_time_scale(&mut self, scale: f64) -> Result<()> {
        if !scale.is_finite() || scale < 0.0 {
            return Err(AtlasError::InvalidArgument(format!(
                "the time scale must be finite and not negative, not {scale}"
            )));
        }
        self.time_scale = scale;
        Ok(())
    }

    /// The time scale (see [`Simulation::set_time_scale`]).
    #[must_use]
    pub fn time_scale(&self) -> f64 {
        self.time_scale
    }

    /// The simulated seconds of one tick (one over the rate).
    #[must_use]
    pub fn step_seconds(&self) -> f64 {
        self.time.dt()
    }

    /// The part of the next tick that has already passed, in `[0, 1]`: the weight a renderer
    /// gives the newer of the two latest states to draw between ticks.
    #[must_use]
    pub fn alpha(&self) -> f64 {
        self.time.alpha().clamp(0.0, 1.0)
    }

    /// Sets the failure policy of systems that do not declare their own (defaults to `Skip`,
    /// the same in development and production so that replays match).
    pub fn set_default_policy(&mut self, policy: FailurePolicy) {
        self.default_policy = policy;
    }

    /// Returns the names of the suspended systems.
    #[must_use]
    pub fn quarantined(&self) -> Vec<&str> {
        self.systems
            .iter()
            .filter(|s| s.quarantined)
            .map(|s| s.name.as_ref())
            .collect()
    }

    /// Reactivates a suspended or degraded system; returns `false` if it does not exist. Its next
    /// run sees one period as `dt`, not the time it was suspended.
    pub fn reset_system(&mut self, name: &str) -> bool {
        let Some(system) = self.systems.iter_mut().find(|s| s.name == name) else {
            return false;
        };
        system.quarantined = false;
        system.degraded = false;
        system.failures.clear();
        system.last_run = None;
        true
    }

    /// Returns the current tick (the number of ticks already simulated).
    #[must_use]
    pub fn tick(&self) -> u64 {
        self.tick
    }

    /// The clock as a save keeps it: the tick, the waiting events and where each system stands.
    #[must_use]
    pub fn clock(&self) -> Clock {
        Clock {
            tick: self.tick,
            events: self.agenda.waiting(),
            systems: self
                .systems
                .iter()
                .map(|s| SystemClock {
                    name: s.name.to_string(),
                    runs: s.runs,
                    last_run: s.last_run,
                    deferred_since: s.deferred_since,
                })
                .collect(),
        }
    }

    /// Puts `clock` in place between ticks, as at the tick it was taken: the tick (which the
    /// generators of the systems and `SimContext::tick` come from), the waiting events, and the
    /// place of each system, found by name (the n-th of a name for the n-th system of that
    /// name). A system the clock does not name starts as at the start of a run; a name the
    /// simulation does not have is dropped. The events of a step that failed are forgotten.
    ///
    /// # Errors
    /// `ATL-SIM-0014` for an event before the tick of the clock, and `InvalidArgument` for a
    /// system that ran or waits at or after it: such a clock never was. Nothing changes then.
    pub fn restore_clock(&mut self, clock: &Clock) -> Result<()> {
        let tick = clock.tick;
        if let Some((at, _)) = clock.events.iter().find(|(at, _)| *at < tick) {
            return Err(err!(EVENT_IN_THE_PAST, at = at, tick = tick));
        }
        if let Some(late) = clock.systems.iter().find(|s| {
            s.last_run.is_some_and(|t| t >= tick) || s.deferred_since.is_some_and(|t| t >= tick)
        }) {
            return Err(AtlasError::InvalidArgument(format!(
                "the system `{}` of the clock ran or waits at or after its tick {tick}",
                late.name
            )));
        }
        let mut saved: Vec<Option<&SystemClock>> = clock.systems.iter().map(Some).collect();
        for system in &mut self.systems {
            let found = saved
                .iter_mut()
                .find(|s| s.is_some_and(|s| system.name == s.name.as_str()))
                .and_then(Option::take);
            system.runs = found.map_or(0, |s| s.runs);
            system.last_run = found.and_then(|s| s.last_run);
            system.deferred_since = found.and_then(|s| s.deferred_since);
        }
        self.tick = tick;
        self.agenda = Agenda::default();
        self.agenda.extend(clock.events.clone());
        self.due_events.clear();
        Ok(())
    }

    /// Returns the simulation's thread pool.
    #[must_use]
    pub fn jobs(&self) -> &JobSystem {
        &self.jobs
    }

    /// Replaces the thread pool by one with the same thread count whose scheduling is made
    /// deliberately awkward ([`Perturbation`](atlas_jobs::Perturbation)), to shake out systems
    /// that only work in the order the scheduler usually picks. The determinism harness uses it.
    ///
    /// # Errors
    /// If the threads cannot be created.
    pub fn perturb(&mut self, perturbation: atlas_jobs::Perturbation) -> Result<()> {
        self.jobs = JobSystem::with_perturbation(self.jobs.threads(), perturbation)?;
        Ok(())
    }

    /// Simulates one tick: runs the systems that are due in order, then the world's observers
    /// (`World::run_observers`, once, with their commands applied), and advances the world clock.
    ///
    /// # Errors
    /// The first error returned by a system, else the first error of an observer (the other
    /// observers still ran; the clock does not advance, as after a system's error).
    pub fn step(&mut self) -> Result<()> {
        self.step_with(&mut |_, _| {})
    }

    /// Like [`Simulation::step`], and calls `observer` with the name of each system and the
    /// world right after that system ran and its commands were applied. Systems that were
    /// skipped, deferred or quarantined are not reported. The observer sees the world
    /// read-only, so observing never changes the result (the determinism harness uses it to
    /// hash the state after every system). A system named at run time is reported as
    /// [`RUN_TIME_NAME`](crate::RUN_TIME_NAME); [`Simulation::step_observed_named`] gives every
    /// name.
    ///
    /// # Errors
    /// The first error returned by a system.
    pub fn step_observed(&mut self, observer: &mut dyn FnMut(&'static str, &World)) -> Result<()> {
        self.step_with(&mut |name, world| observer(static_name(name), world))
    }

    /// Like [`Simulation::step_observed`], with the name of every system as it was given, made at
    /// run time or not.
    ///
    /// # Errors
    /// The first error returned by a system.
    pub fn step_observed_named(&mut self, observer: &mut dyn FnMut(&str, &World)) -> Result<()> {
        self.step_with(&mut |name, world| observer(name, world))
    }

    /// Whether the system runs in a batch with the others of its stage: it is a parallel system
    /// that has not degraded to its (exclusive) fallback.
    fn runs_in_parallel(&self, index: usize) -> bool {
        let system = &self.systems[index];
        matches!(system.body, Body::Parallel(_)) && !system.degraded
    }

    /// Runs one system start to finish: attempts (the first may already have been made),
    /// retries, failure policy, its commands, the observer and the accounting.
    #[expect(
        clippy::too_many_arguments,
        reason = "the state of the tick is passed as it is"
    )]
    fn execute(
        &mut self,
        index: usize,
        mut first: Option<Outcome>,
        tick: u64,
        base_dt: f64,
        spent: &mut u32,
        ran_any: &mut bool,
        observer: &mut dyn FnMut(&Name, &World),
    ) -> Result<()> {
        let system = &mut self.systems[index];
        atlas_profile::zone!(static_name(&system.name));
        let policy = system.policy.unwrap_or(self.default_policy);
        let attempts_allowed = match policy {
            FailurePolicy::Retry { max } => 1 + max,
            _ => 1,
        };
        let mut env = Env {
            world: &mut self.world,
            resources: &mut self.resources,
            jobs: &self.jobs,
            diagnostics: &self.diagnostics,
            seed: self.seed,
            tick,
            base_dt,
            events: &self.due_events,
        };
        let mut attempts = 0;
        let mut outcome = Err(Failure::Panic(String::new()));
        while attempts < attempts_allowed {
            attempts += 1;
            outcome = first
                .take()
                .unwrap_or_else(|| run_attempt(system, &mut env));
            if outcome.is_ok() {
                break;
            }
        }
        match outcome {
            Ok(effects) => {
                effects.commands.apply(env.world);
                self.agenda.extend(effects.events);
                if attempts > 1 {
                    report_retry(system, attempts, env.diagnostics);
                }
            }
            Err(failure) => {
                if let Next::RunFallback =
                    handle_failure(system, failure, policy, tick, env.diagnostics)?
                {
                    match run_attempt(system, &mut env) {
                        Ok(effects) => {
                            effects.commands.apply(env.world);
                            self.agenda.extend(effects.events);
                        }
                        Err(failure) => {
                            handle_failure(
                                system,
                                failure,
                                FailurePolicy::Skip,
                                tick,
                                env.diagnostics,
                            )?;
                        }
                    }
                }
            }
        }
        observer(&system.name, &*env.world);
        system.runs += 1;
        system.last_run = Some(tick);
        *spent = spent.saturating_add(system.cost);
        *ran_any = true;
        Ok(())
    }

    /// Runs the parallel systems `candidates` (consecutive, in the same stage) at the same time.
    /// Admission against the budget is decided one by one in order, exactly as for sequential
    /// systems; the admitted ones get a part of the world each (the split also refuses a pair
    /// whose access conflicts) and make their first attempt concurrently; then, in order, each
    /// has its commands applied and its failures handled as usual (a retry runs alone).
    fn run_batch(
        &mut self,
        candidates: &[usize],
        tick: u64,
        base_dt: f64,
        spent: &mut u32,
        ran_any: &mut bool,
        observer: &mut dyn FnMut(&Name, &World),
    ) -> Result<()> {
        let mut admitted: Vec<usize> = Vec::new();
        let mut projected = *spent;
        for &i in candidates {
            let system = &mut self.systems[i];
            if let Some(budget) = self.budget.filter(|_| !system.on_events) {
                if (*ran_any || !admitted.is_empty())
                    && projected.saturating_add(system.cost) > budget
                {
                    system.deferred_since.get_or_insert(tick);
                    self.stats.deferred += 1;
                    continue;
                }
            }
            system.deferred_since = None;
            projected = projected.saturating_add(system.cost);
            admitted.push(i);
        }
        if admitted.is_empty() {
            return Ok(());
        }
        let accesses: Vec<Access> = admitted
            .iter()
            .map(|&i| ecs_access(&self.systems[i]))
            .collect();
        let outcomes: Vec<Outcome> = {
            let mut slots: Vec<Option<&mut System>> = self.systems.iter_mut().map(Some).collect();
            let parts = self.world.split(&accesses)?;
            let mut tasks: Vec<Task<'_>> = admitted
                .iter()
                .zip(parts)
                .filter_map(|(&i, part)| {
                    let system = slots[i].take()?;
                    let setup = setup_of(system, self.seed, tick, base_dt);
                    Some(Task {
                        system,
                        part: Some(part),
                        setup: Some(setup),
                        outcome: None,
                    })
                })
                .collect();
            let (jobs, diagnostics, events) = (&self.jobs, &self.diagnostics, &self.due_events);
            self.jobs.parallel_for_each_mut(&mut tasks, |task| {
                let outcome = match (task.part.take(), task.setup.take(), &mut task.system.body) {
                    (Some(part), Some(setup), Body::Parallel(run)) => {
                        run_in_part(run, part, jobs, diagnostics, events, setup)
                    }
                    _ => Err(Failure::Panic("a batch system is not parallel".into())),
                };
                task.outcome = Some(outcome);
            });
            tasks
                .into_iter()
                .map(|task| {
                    task.outcome
                        .unwrap_or_else(|| Err(Failure::Panic("the system did not run".into())))
                })
                .collect()
        };
        for (&i, outcome) in admitted.iter().zip(outcomes) {
            self.execute(i, Some(outcome), tick, base_dt, spent, ran_any, observer)?;
        }
        Ok(())
    }

    fn step_with(&mut self, observer: &mut dyn FnMut(&Name, &World)) -> Result<()> {
        atlas_profile::zone!("sim.tick");
        self.schedule()?;
        let tick = self.tick;
        // Events left by a step that failed at this tick are still due; the clock did not move.
        let due_now = self.agenda.take_due(tick);
        if self.due_events.is_empty() {
            self.due_events = due_now;
        } else {
            self.due_events.extend(due_now);
            self.due_events.sort();
        }
        let has_events = !self.due_events.is_empty();
        // A disabled group's systems forget any deferral, so they do not keep a place in the queue,
        // and their last run, so the time they were off is not owed to them.
        for system in &mut self.systems {
            if system.group.is_some_and(|g| !self.groups[g].enabled) {
                system.deferred_since = None;
                system.last_run = None;
            }
        }
        let groups = &self.groups;
        let systems = &self.systems;
        let schedule = self.schedule.as_ref();
        let mut due: Vec<usize> = (0..systems.len())
            .filter(|&i| {
                let s = &systems[i];
                !s.quarantined
                    && s.group.is_none_or(|g| groups[g].enabled)
                    && if s.on_events {
                        has_events
                    } else {
                        s.deferred_since.is_some()
                            || (tick + u64::from(s.phase)).is_multiple_of(u64::from(s.period))
                    }
            })
            .collect();
        due.sort_by_key(|&i| {
            let s = &systems[i];
            (
                s.deferred_since.is_none(),
                s.deferred_since.unwrap_or(0),
                schedule.map_or(i, |schedule| schedule.rank(i)),
            )
        });
        let base_dt = self.time.dt();
        let stage_of: Vec<usize> = (0..self.systems.len())
            .map(|i| self.schedule.as_ref().map_or(usize::MAX, |s| s.stage_of(i)))
            .collect();
        let mut spent = 0_u32;
        let mut ran_any = false;
        let mut cursor = 0;
        while cursor < due.len() {
            let i = due[cursor];
            if self.runs_in_parallel(i) {
                // The due systems that follow and are parallel in the same stage run together.
                let mut end = cursor + 1;
                while end < due.len()
                    && self.runs_in_parallel(due[end])
                    && stage_of[due[end]] == stage_of[i]
                {
                    end += 1;
                }
                self.run_batch(
                    &due[cursor..end],
                    tick,
                    base_dt,
                    &mut spent,
                    &mut ran_any,
                    observer,
                )?;
                cursor = end;
                continue;
            }
            cursor += 1;
            let system = &mut self.systems[i];
            if let Some(budget) = self.budget.filter(|_| !system.on_events) {
                if ran_any && spent.saturating_add(system.cost) > budget {
                    system.deferred_since.get_or_insert(tick);
                    self.stats.deferred += 1;
                    continue;
                }
            }
            system.deferred_since = None;
            self.execute(i, None, tick, base_dt, &mut spent, &mut ran_any, observer)?;
        }
        self.stats.last_cost = spent;
        // The observers run once per tick, after the last system's commands, alone and in
        // registration order (L-ecs-06); their commands are applied before the tick ends.
        self.world.run_observers()?;
        atlas_profile::counter!("entities", self.world.len());
        atlas_profile::frame_mark!();
        self.world.advance_tick();
        self.tick += 1;
        self.due_events.clear();
        Ok(())
    }

    /// Accumulates real time, times the time scale, and simulates the ticks that are due (at most
    /// 8: the rest of a long stall is dropped); returns how many. While paused it runs nothing and
    /// the time is not owed later.
    ///
    /// # Errors
    /// The first error returned by a system.
    pub fn run_frame(&mut self, real_dt: f64) -> Result<u32> {
        if self.paused {
            return Ok(0);
        }
        let steps = self.time.advance(real_dt * self.time_scale);
        for _ in 0..steps {
            self.step()?;
        }
        Ok(steps)
    }
}

#[cfg(test)]
#[path = "sim_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "sim_schedule_tests.rs"]
mod schedule_tests;

#[cfg(test)]
#[path = "sim_failure_tests.rs"]
mod failure_tests;

//! System description.

use std::borrow::Cow;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};

use atlas_core::Result;
use atlas_ecs::PartRoom;

use crate::schedule::Access;
use crate::{ParContext, SimContext};

/// Function of a system that takes the whole simulation.
pub(crate) type SystemFn = Box<dyn FnMut(&mut SimContext<'_>) -> Result<()> + Send>;

/// Function of a parallel system.
pub(crate) type ParFn = Box<dyn FnMut(&mut ParContext<'_>) -> Result<()> + Send>;

/// What a system runs.
pub(crate) enum Body {
    /// Takes the whole world and the resources: runs alone.
    Exclusive(SystemFn),
    /// Takes only its part of the world: may run at the same time as others.
    Parallel(ParFn),
}

/// The functions of a system that several simulations have ([`System::share`]).
pub(crate) struct Shared {
    body: SharedBody,
    fallback: Option<Arc<Mutex<SystemFn>>>,
}

enum SharedBody {
    Exclusive(Arc<Mutex<SystemFn>>),
    Parallel(Arc<Mutex<ParFn>>),
}

impl Shared {
    /// What each of the systems runs. No two of them run at once, so a lock is never waited for;
    /// one that panicked goes on, as a system that keeps its own function does.
    fn body(&self) -> Body {
        match &self.body {
            SharedBody::Exclusive(run) => Body::Exclusive(calls(run)),
            SharedBody::Parallel(run) => {
                let run = Arc::clone(run);
                Body::Parallel(Box::new(move |ctx| {
                    (run.lock().unwrap_or_else(PoisonError::into_inner))(ctx)
                }))
            }
        }
    }
}

fn calls(run: &Arc<Mutex<SystemFn>>) -> SystemFn {
    let run = Arc::clone(run);
    Box::new(move |ctx| (run.lock().unwrap_or_else(PoisonError::into_inner))(ctx))
}

/// What the simulation does when a system fails (returns an error or panics).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailurePolicy {
    /// Discards this run (and its commands) and continues.
    Skip,
    /// Retries up to `max` more times in the same tick; if it keeps failing, it is discarded.
    Retry {
        /// Additional retries.
        max: u32,
    },
    /// Suspends the system until it is reset with `Simulation::reset_system`.
    Quarantine,
    /// Switches to its fallback (`System::fallback`) from that same tick; without a fallback,
    /// behaves like `Skip`.
    Degrade,
    /// Stops the simulation and `step` returns the error (tests, deterministic training).
    FailFast,
}

/// The name of a system or a group: a literal, or a string made at run time (by data or a
/// script) without leaking it.
pub type Name = Cow<'static, str>;

/// What [`Simulation::step_observed`](crate::Simulation::step_observed) and the profiler see in
/// place of a name made at run time, where only a `'static` name fits.
// fixed: a label, not a setting
pub const RUN_TIME_NAME: &str = "<run-time name>";

/// The name itself when it is a literal, [`RUN_TIME_NAME`] when it was made at run time.
pub(crate) fn static_name(name: &Name) -> &'static str {
    match name {
        Cow::Borrowed(literal) => literal,
        Cow::Owned(_) => RUN_TIME_NAME,
    }
}

/// How the schedule takes the place of a system among those it conflicts with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    /// An order that nothing declares is an ambiguity.
    Judged,
    /// The order it was added in is meant (`System::keeps_its_place`).
    Kept,
}

/// A system with its frequency, priority and phase offset.
pub struct System {
    pub(crate) name: Name,
    pub(crate) body: Body,
    pub(crate) before: Vec<Name>,
    pub(crate) after: Vec<Name>,
    pub(crate) before_weak: Vec<Name>,
    pub(crate) after_weak: Vec<Name>,
    pub(crate) reads: Vec<Access>,
    pub(crate) writes: Vec<Access>,
    /// `reads` and `writes` as the ECS splits the world by them: set by the schedule when it is
    /// resolved.
    pub(crate) access: atlas_ecs::Access,
    /// The lists of its last part of the world, empty between two runs.
    pub(crate) room: PartRoom,
    pub(crate) place: Place,
    pub(crate) every: u32,
    /// The group the system was put in by name (`System::in_group`).
    pub(crate) group_name: Option<Name>,
    /// The group index, its cadence applied: set by the schedule when it is resolved.
    pub(crate) group: Option<usize>,
    /// Ticks between two runs: `every` times the cadence of its group. Set by the schedule.
    pub(crate) period: u32,
    pub(crate) phase: u32,
    pub(crate) priority: i32,
    pub(crate) cost: u32,
    pub(crate) slices: u32,
    pub(crate) runs: u64,
    /// The tick of the last run, so `dt` is the time since then even after a deferral.
    pub(crate) last_run: Option<u64>,
    pub(crate) deferred_since: Option<u64>,
    pub(crate) policy: Option<FailurePolicy>,
    pub(crate) fallback: Option<SystemFn>,
    pub(crate) breaker: Option<(u32, u64)>,
    pub(crate) failures: VecDeque<u64>,
    pub(crate) quarantined: bool,
    pub(crate) degraded: bool,
    /// Runs only on ticks with due events (`System::on_events`).
    pub(crate) on_events: bool,
    pub(crate) shared: Option<Shared>,
}

impl System {
    /// Creates a system that runs every tick. The name is a literal or a `String` made at run
    /// time.
    pub fn new(
        name: impl Into<Name>,
        run: impl FnMut(&mut SimContext<'_>) -> Result<()> + Send + 'static,
    ) -> Self {
        Self {
            name: name.into(),
            body: Body::Exclusive(Box::new(run)),
            before: Vec::new(),
            after: Vec::new(),
            before_weak: Vec::new(),
            after_weak: Vec::new(),
            reads: Vec::new(),
            writes: Vec::new(),
            access: atlas_ecs::Access::new(),
            room: PartRoom::default(),
            place: Place::Judged,
            every: 1,
            group_name: None,
            group: None,
            period: 1,
            phase: 0,
            priority: 0,
            cost: 0,
            slices: 1,
            runs: 0,
            last_run: None,
            deferred_since: None,
            policy: None,
            fallback: None,
            breaker: Some((8, 64)),
            failures: VecDeque::new(),
            quarantined: false,
            degraded: false,
            on_events: false,
            shared: None,
        }
    }

    /// Another system with the same function, for a simulation that takes the place of the one
    /// this system is for: what the function captured goes on from one to the other, and the two
    /// are never to run at the same time (the second would wait). Its name, order, declarations
    /// and policy are those of this one; its counters start again.
    #[must_use]
    pub fn share(&mut self) -> Self {
        let mut other = Self::new(self.name.clone(), |_| Ok(()));
        let shared = self.shared.take().unwrap_or_else(|| {
            let body =
                match std::mem::replace(&mut self.body, Body::Exclusive(Box::new(|_| Ok(())))) {
                    Body::Exclusive(run) => SharedBody::Exclusive(Arc::new(Mutex::new(run))),
                    Body::Parallel(run) => SharedBody::Parallel(Arc::new(Mutex::new(run))),
                };
            let fallback = self.fallback.take().map(|run| Arc::new(Mutex::new(run)));
            Shared { body, fallback }
        });
        for system in [&mut *self, &mut other] {
            system.body = shared.body();
            system.fallback = shared.fallback.as_ref().map(calls);
        }
        self.shared = Some(shared);
        Self {
            before: self.before.clone(),
            after: self.after.clone(),
            before_weak: self.before_weak.clone(),
            after_weak: self.after_weak.clone(),
            reads: self.reads.clone(),
            writes: self.writes.clone(),
            place: self.place,
            every: self.every,
            group_name: self.group_name.clone(),
            phase: self.phase,
            priority: self.priority,
            cost: self.cost,
            slices: self.slices,
            policy: self.policy,
            breaker: self.breaker,
            on_events: self.on_events,
            ..other
        }
    }

    /// Creates a system that runs **at the same time** as the others of its stage. It receives
    /// only the part of the world its declaration allows ([`System::reads`], [`System::writes`]
    /// name the components; a query of anything else is an error, so the declaration is
    /// verified), no global resources, and its commands are applied after the whole stage, so it
    /// does not see what the systems of its own stage spawn or change through commands (it sees
    /// everything earlier stages did). Systems whose access conflicts are put in different
    /// stages by the schedule, and the stages are the same on every machine and thread count, so
    /// the result does not depend on how many threads run them.
    pub fn parallel(
        name: impl Into<Name>,
        run: impl FnMut(&mut ParContext<'_>) -> Result<()> + Send + 'static,
    ) -> Self {
        let mut system = Self::new(name, |_| Ok(()));
        system.body = Body::Parallel(Box::new(run));
        system
    }

    /// Runs once every `ticks` ticks (0 is treated as 1).
    #[must_use]
    pub fn every(mut self, ticks: u32) -> Self {
        self.every = ticks.max(1);
        self
    }

    /// Runs the system only on ticks with at least one due event (see
    /// [`Simulation::schedule_event`](crate::Simulation::schedule_event)); its `every` and
    /// `phase` are ignored. The budget never defers it, so no event is missed.
    #[must_use]
    pub fn on_events(mut self) -> Self {
        self.on_events = true;
        self
    }

    /// Puts the system in the group called `name` (see [`SystemGroup`](crate::SystemGroup)).
    /// An unknown name is an error when the schedule is built.
    #[must_use]
    pub fn in_group(mut self, name: impl Into<Name>) -> Self {
        self.group_name = Some(name.into());
        self
    }

    /// Offsets the ticks on which it runs to spread the load across systems.
    #[must_use]
    pub fn phase(mut self, ticks: u32) -> Self {
        self.phase = ticks;
        self
    }

    /// Runs before every system called `name` (all systems with that name, in the same
    /// tick). Constraints beat priority; an unknown name is an error when the schedule is
    /// built.
    #[must_use]
    pub fn before(mut self, name: impl Into<Name>) -> Self {
        self.before.push(name.into());
        self
    }

    /// Runs after every system called `name` (see [`System::before`]).
    #[must_use]
    pub fn after(mut self, name: impl Into<Name>) -> Self {
        self.after.push(name.into());
        self
    }

    /// Like [`System::before`], but only when a system called `name` is registered: if there is
    /// none the constraint is ignored instead of being an error. Use it to order against a
    /// system of an optional module. A typo is not caught for the same reason, so prefer
    /// [`System::before`] for systems that must exist.
    #[must_use]
    pub fn before_weak(mut self, name: impl Into<Name>) -> Self {
        self.before_weak.push(name.into());
        self
    }

    /// Like [`System::after`], but ignored when no system is called `name` (see
    /// [`System::before_weak`]).
    #[must_use]
    pub fn after_weak(mut self, name: impl Into<Name>) -> Self {
        self.after_weak.push(name.into());
        self
    }

    /// Declares that the system reads data of type `T` (a component or a resource). The
    /// declaration feeds conflict detection; it is not checked against what the system does.
    #[must_use]
    pub fn reads<T: 'static>(mut self) -> Self {
        self.reads.push(Access {
            id: std::any::TypeId::of::<T>(),
            name: std::any::type_name::<T>(),
        });
        self
    }

    /// Declares that the system writes data of type `T` (see [`System::reads`]).
    #[must_use]
    pub fn writes<T: 'static>(mut self) -> Self {
        self.writes.push(Access {
            id: std::any::TypeId::of::<T>(),
            name: std::any::type_name::<T>(),
        });
        self
    }

    /// [`System::reads`] for a type known only by its identifier (a component a script names).
    #[must_use]
    pub fn reads_id(mut self, id: std::any::TypeId, name: &'static str) -> Self {
        self.reads.push(Access { id, name });
        self
    }

    /// [`System::writes`] for a type known only by its identifier.
    #[must_use]
    pub fn writes_id(mut self, id: std::any::TypeId, name: &'static str) -> Self {
        self.writes.push(Access { id, name });
        self
    }

    /// Says that the place of this system among those it conflicts with, by priority and then
    /// registration, is meant: such a pair is not an [`Ambiguity`](crate::Ambiguity). For systems
    /// a file list puts in order, where nobody writes `before` and `after`.
    #[must_use]
    pub fn keeps_its_place(mut self) -> Self {
        self.place = Place::Kept;
        self
    }

    /// Sets the order within the tick: among systems that are ready (their `before` and
    /// `after` constraints are met), highest priority first; ties keep registration order.
    #[must_use]
    pub fn priority(mut self, priority: i32) -> Self {
        self.priority = priority;
        self
    }

    /// Sets the cost of one run in work units, for the per-tick budget.
    #[must_use]
    pub fn cost(mut self, units: u32) -> Self {
        self.cost = units;
        self
    }

    /// Splits the work into `slices` parts: each run processes one (`ctx.slice(len)`) and
    /// everything is covered once every `slices` runs (0 is treated as 1).
    #[must_use]
    pub fn sliced(mut self, slices: u32) -> Self {
        self.slices = slices.max(1);
        self
    }

    /// Sets this system's failure policy (defaults to the simulation's).
    #[must_use]
    pub fn policy(mut self, policy: FailurePolicy) -> Self {
        self.policy = Some(policy);
        self
    }

    /// Sets the fallback used when the policy is [`FailurePolicy::Degrade`].
    #[must_use]
    pub fn fallback(
        mut self,
        run: impl FnMut(&mut SimContext<'_>) -> Result<()> + Send + 'static,
    ) -> Self {
        self.fallback = Some(Box::new(run));
        self
    }

    /// Sets the circuit breaker: if the system fails `errors` times or more within `window`
    /// ticks, it is suspended. Defaults to 8 failures in 64 ticks.
    #[must_use]
    pub fn breaker(mut self, errors: u32, window: u64) -> Self {
        self.breaker = Some((errors.max(1), window.max(1)));
        self
    }

    /// Removes the circuit breaker.
    #[must_use]
    pub fn no_breaker(mut self) -> Self {
        self.breaker = None;
        self
    }
}

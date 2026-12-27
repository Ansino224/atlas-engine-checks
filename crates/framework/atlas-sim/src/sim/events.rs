//! The discrete-event mode of the simulation: the host schedules events, the clock jumps to the
//! next tick that has work, and event systems run only on ticks with due events. A child of the
//! `sim` module (design: simulation-and-procedural-performance.md section 5.1).

use atlas_core::{err, Result};

use super::Simulation;
use crate::errors::EVENT_IN_THE_PAST;
use crate::Event;

impl Simulation {
    /// Schedules `event` for tick `at` (the current tick included: it is dispatched by the next
    /// step). Events the host schedules from outside are input: record them with the tick input
    /// so a replay schedules them again.
    ///
    /// # Errors
    /// `ATL-SIM-0014` if `at` is before the current tick; the event is not kept.
    pub fn schedule_event(&mut self, at: u64, event: Event) -> Result<()> {
        if at < self.tick {
            return Err(err!(EVENT_IN_THE_PAST, at = at, tick = self.tick));
        }
        self.agenda.schedule(at, event);
        Ok(())
    }

    /// The first tick with a scheduled event.
    #[must_use]
    pub fn next_event(&self) -> Option<u64> {
        self.agenda.next()
    }

    /// The hash of the waiting events in dispatch order (for tests and the determinism harness;
    /// the agenda lives outside the world).
    #[must_use]
    pub fn agenda_hash(&self) -> u64 {
        self.agenda.hash()
    }

    /// The next tick with work: the earliest of the next event and the next tick on which an
    /// enabled periodic system is due (a deferred one is due now). `None` when there is neither.
    ///
    /// # Errors
    /// The errors of [`Simulation::schedule`].
    fn next_target(&mut self) -> Result<Option<u64>> {
        self.schedule()?;
        let tick = self.tick;
        let groups = &self.groups;
        let periodic = self
            .systems
            .iter()
            .filter(|s| !s.on_events && !s.quarantined && s.group.is_none_or(|g| groups[g].enabled))
            .map(|s| {
                if s.deferred_since.is_some() {
                    return tick;
                }
                let period = u64::from(s.period.max(1));
                let behind = tick.saturating_add(u64::from(s.phase)) % period;
                tick.saturating_add((period - behind) % period)
            })
            .min();
        let event = self.agenda.next().map(|at| at.max(tick));
        Ok(match (periodic, event) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        })
    }

    /// Jumps the clock to the next tick with work (see [`Simulation::next_event`] and the
    /// systems' periods) and runs one step there. Returns the tick that ran, or `None` when there
    /// is no event and no periodic system: then nothing runs. Systems see the jumped time in
    /// `dt`; the world clock moves by one per step, not per jumped tick.
    ///
    /// # Errors
    /// The errors of [`Simulation::step`].
    pub fn step_to_next_event(&mut self) -> Result<Option<u64>> {
        let Some(target) = self.next_target()? else {
            return Ok(None);
        };
        self.tick = target;
        self.step()?;
        Ok(Some(target))
    }

    /// Repeats [`Simulation::step_to_next_event`] while the next tick with work is at most
    /// `last`; returns the steps run.
    ///
    /// # Errors
    /// The first error of a step; the steps before it stay done.
    pub fn run_until(&mut self, last: u64) -> Result<u32> {
        let mut steps = 0_u32;
        while self.next_target()?.is_some_and(|target| target <= last) {
            self.step_to_next_event()?;
            steps = steps.saturating_add(1);
        }
        Ok(steps)
    }
}

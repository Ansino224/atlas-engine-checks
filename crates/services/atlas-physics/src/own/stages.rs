//! The step in named stages. Between two of them other solvers (water, cloth, sand) may read
//! the contacts and push the bodies, each when its caller says, so the order is one.

use std::time::{Duration, Instant};

use atlas_core::Result;
use atlas_jobs::JobSystem;

use super::solid::Solid;
use super::space::Space;
use super::{hash, OwnBackend};
use crate::{BodyId, BodyLoad, PhysicsBackend, StepReport};

/// A stage of a step, in the order they run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// The targets of the kinematic bodies become velocities.
    Begin,
    /// The contacts of the bodies where they are.
    Contacts,
    /// The dynamic bodies move, as the loads push them and the contacts let them.
    Solve,
    /// The kinematic bodies are at their targets, what rests falls asleep, and the tick is over.
    End,
}

impl Stage {
    /// Every stage, in order.
    pub const ALL: [Self; 4] = [Self::Begin, Self::Contacts, Self::Solve, Self::End]; // fixed: the order of a step
}

/// A step that runs one stage at a time ([`OwnBackend::stages`]). It holds the world, so nobody
/// adds, moves or removes a body half way. One that is dropped runs the stages that are left.
pub struct Stages<'a, S: Space = Solid> {
    world: &'a mut OwnBackend<S>,
    /// The pool lent for the step.
    jobs: Option<&'a JobSystem>,
    done: usize,
    report: StepReport,
}

impl<'a, S: Space> Stages<'a, S> {
    pub(super) fn new(world: &'a mut OwnBackend<S>, jobs: Option<&'a JobSystem>) -> Self {
        Self {
            world,
            jobs,
            done: 0,
            report: StepReport::default(),
        }
    }

    /// Runs the next stage and names it; `None` when all have run.
    ///
    /// # Errors
    /// A failure to find the contacts; the stage has then not run.
    pub fn run(&mut self) -> Result<Option<Stage>> {
        let Some(&stage) = Stage::ALL.get(self.done) else {
            return Ok(None);
        };
        let from = Instant::now();
        let world = &mut *self.world;
        match stage {
            Stage::Begin => world.bodies.aim(world.settings.dt),
            Stage::Contacts => world.contacts_for(self.jobs)?,
            Stage::Solve => {
                if world.wake_loaded()? {
                    world.contacts_for(self.jobs)?;
                }
                world.solve(self.jobs);
            }
            Stage::End => self.report = world.end(self.jobs)?,
        }
        world.times[stage as usize] = from.elapsed();
        self.done += 1;
        Ok(Some(stage))
    }

    /// The world as the last stage left it. Its contacts are those of the step before until
    /// [`Stage::Contacts`] has run.
    #[must_use]
    pub fn world(&self) -> &OwnBackend<S> {
        self.world
    }

    /// The hash of all that the next stages start from: the state of the bodies, their loads and
    /// the contacts with what they carry. Two runs that differ do so first in the stage, or the
    /// push after it, where this does. A step works out no such hash by itself.
    #[must_use]
    pub fn hash(&self) -> u64 {
        let world = &*self.world;
        hash::of_stage(&world.bodies, world.every_contact(), world.tick)
    }

    /// Runs the stages that are left.
    ///
    /// # Errors
    /// As [`Self::run`].
    pub fn finish(mut self) -> Result<StepReport> {
        while self.run()?.is_some() {}
        Ok(self.report)
    }
}

impl Stages<'_> {
    /// As [`PhysicsBackend::add_loads`]. The next [`Stage::Solve`] feels them: that of this step
    /// until it has run, then that of the next.
    ///
    /// # Errors
    /// Those of [`PhysicsBackend::add_loads`]; then none of the call counts.
    pub fn add_loads(&mut self, loads: &[(BodyId, BodyLoad)]) -> Result<()> {
        let world = &mut *self.world;
        world.add_loads(loads)?;
        // A body that cannot be calculated with touches nothing, also when its contacts are
        // found already.
        for (body, _) in loads {
            if !world.bodies.finite(world.bodies.place(*body)?) {
                world.contacts.forget(super::slot_of(*body));
            }
        }
        Ok(())
    }
}

impl<S: Space> Drop for Stages<'_, S> {
    fn drop(&mut self) {
        while let Ok(Some(_)) = self.run() {}
    }
}

impl<S: Space> OwnBackend<S> {
    /// Starts a step that runs stage by stage; the result is that of [`PhysicsBackend::step`].
    pub fn stages(&mut self) -> Stages<'_, S> {
        Stages::new(self, None)
    }

    /// [`Self::stages`] of a step that uses the threads of `jobs`, as [`PhysicsBackend::step_on`].
    pub fn stages_on<'a>(&'a mut self, jobs: &'a JobSystem) -> Stages<'a, S> {
        Stages::new(self, Some(jobs))
    }

    /// How long a stage of the last step took; zero before the first step.
    #[must_use]
    pub fn stage_time(&self, stage: Stage) -> Duration {
        self.times[stage as usize]
    }
}

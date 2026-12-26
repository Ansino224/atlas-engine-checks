//! What is read of the whole world after a step: the touching pairs (the samples of the bodies
//! that asked) and how many there are. Nothing of it changes in a step that finds and leaves
//! every body asleep after another such one, so it is kept then: a world at rest costs no pass
//! over its colliders and pairs (MV-5).

use super::RapierBackend;
use crate::StepReport;

/// How the last steps went.
#[derive(Default)]
pub(super) struct Calm {
    /// The last step had nothing to move.
    last: bool,
    /// The pairs that touched after it.
    pairs: usize,
}

impl RapierBackend {
    /// Reads the step just taken; `stirred` when a body was awake, added, changed or removed in
    /// it or since the one before.
    pub(super) fn report(&mut self, stirred: bool) -> StepReport {
        if stirred || !self.calm.last {
            self.samples
                .collect(&self.world, &self.settings.response, self.sensing);
            let pairs = self.world.narrow_phase.contact_pairs();
            self.calm.pairs = pairs.filter(|pair| pair.has_any_active_contact()).count();
        }
        self.calm.last = !stirred;
        let (bodies, contact_pairs) = (self.world.bodies.len(), self.calm.pairs);
        let limits = self.settings.limits;
        StepReport {
            tick: self.tick,
            bodies,
            contact_pairs,
            overflow: bodies > limits.max_bodies || contact_pairs > limits.max_contact_pairs,
        }
    }
}

#[cfg(test)]
mod tests {
    use atlas_math::Vec3;

    use super::RapierBackend;
    use crate::{BodyDesc, BodyKind, PhysicsBackend, PhysicsSettings, Shape};

    /// Reading a world at rest again gives the same report: a wrong count put in what is kept
    /// tells which steps read it.
    #[test]
    fn only_a_step_after_a_step_at_rest_reads_nothing() {
        let mut world = RapierBackend::new(PhysicsSettings::default()).unwrap();
        let ball = Shape::Sphere { radius: 1.0 };
        let ball = BodyDesc::new(BodyKind::Static, ball, Vec3::ZERO);
        let body = world.add_body(&ball).unwrap();
        let read = |world: &mut RapierBackend| {
            world.calm.pairs = 77;
            world.step().unwrap().contact_pairs == 0
        };
        assert!(read(&mut world), "a body came");
        assert!(read(&mut world), "the step before was not at rest");
        assert!(!read(&mut world) && !read(&mut world));
        world.remove_body(body).unwrap();
        assert!(read(&mut world) && read(&mut world), "a body left");
        assert!(!read(&mut world));
    }
}

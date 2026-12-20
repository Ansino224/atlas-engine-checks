//! The event handler of a step: it keeps Rapier's contact force events and collision (start
//! and stop) events in buffers the backend owns, so a step makes no channel and, once a buffer
//! has grown to the busiest step, allocates nothing for events.
//!
//! The handler only records: no project code runs inside the step (Sable's server hangs came
//! from callbacks into game code there). The backend reads the buffers after the step.

use std::sync::{Mutex, MutexGuard, PoisonError};

use super::rp;
use rp::dynamics::{RigidBodySet, SoftBodySet, SoftBodyTearEvent};
use rp::geometry::{ColliderSet, CollisionEvent, ContactForceEvent, ContactPair};
use rp::math::Real;
use rp::pipeline::EventHandler;

/// The events of one kind of the step being run. Rapier calls a handler through `&self` and
/// needs it `Sync`, hence the lock; the step is one thread, so it is never contended.
pub(super) struct Buffer<T>(Mutex<Vec<T>>);

impl<T> Default for Buffer<T> {
    fn default() -> Self {
        Self(Mutex::new(Vec::new()))
    }
}

impl<T> Buffer<T> {
    /// The buffer; a lock poisoned by a panic elsewhere still holds plain data.
    pub(super) fn buffer(&self) -> MutexGuard<'_, Vec<T>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The capacity and address of the buffer (tests read them).
    #[cfg(test)]
    pub(super) fn held(&self) -> (usize, usize) {
        let buffer = self.buffer();
        (buffer.capacity(), buffer.as_ptr() as usize)
    }

    /// Events not yet drained (tests read it).
    #[cfg(test)]
    pub(super) fn pending(&self) -> usize {
        self.buffer().len()
    }
}

/// Rapier's contact force events of a step, drained into the impulse events.
pub(super) type ForceEvents = Buffer<ContactForceEvent>;

/// Rapier's collision events of a step, drained into the contact events.
pub(super) type CollisionEvents = Buffer<CollisionEvent>;

/// The handler a step is given: it fills the backend's two buffers.
pub(super) struct StepEvents<'a> {
    pub(super) forces: &'a ForceEvents,
    pub(super) collisions: &'a CollisionEvents,
}

impl EventHandler for StepEvents<'_> {
    fn handle_collision_event(
        &self,
        _bodies: &RigidBodySet,
        _colliders: &ColliderSet,
        event: CollisionEvent,
        _contact_pair: Option<&ContactPair>,
    ) {
        self.collisions.buffer().push(event);
    }

    fn handle_contact_force_event(
        &self,
        dt: Real,
        _bodies: &RigidBodySet,
        _colliders: &ColliderSet,
        contact_pair: &ContactPair,
        total_force_magnitude: Real,
    ) {
        let event = ContactForceEvent::from_contact_pair(dt, contact_pair, total_force_magnitude);
        self.forces.buffer().push(event);
    }

    fn handle_soft_body_tear_event(&self, _soft_bodies: &SoftBodySet, _event: &SoftBodyTearEvent) {}
}

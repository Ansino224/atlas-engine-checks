//! The event handler of a step: it keeps Rapier's contact force events and collision (start
//! and stop) events in buffers the backend owns, so a step makes no channel and, once a buffer
//! has grown to the busiest step, allocates nothing for events.
//!
//! The handler only records: no project code runs inside the step (Sable's server hangs came
//! from callbacks into game code there). The backend reads the buffers after the step.

use std::cmp::Ordering;
use std::sync::{Mutex, MutexGuard, PoisonError};

use atlas_collision::ResponseMatrix;
use atlas_math::Vec3;

use super::convert::{body_id, vec3};
use super::layers::{self, Tag};
use super::rp;
use crate::{BodyId, ContactSample};
use rp::dynamics::{RigidBodySet, SoftBodySet, SoftBodyTearEvent};
use rp::geometry::{ColliderHandle, ColliderSet, CollisionEvent, ContactForceEvent, ContactPair};
use rp::math::Real;
use rp::pipeline::{EventHandler, PhysicsWorld};

/// The contact samples of the last step (GS-3a): every pair of bodies that touches or overlaps,
/// for the bodies that asked and for sensors, read from the narrow phase after the step.
///
/// Only the pairs of watched colliders are read (their body asked, a sensor, or every collider
/// when the response matrix senses some pair of layers): a world with no flagged body pays one
/// pass over its colliders' tags and nothing else. The colliders are read in the order of the
/// collider set, which a restore gives back, and the parts of a pair are merged in an order of
/// their own, so the samples do not depend on how the pairs were visited.
#[derive(Default)]
pub(super) struct Samples {
    /// One part per pair of colliders, merged per pair of bodies (kept to reuse its memory).
    parts: Vec<Part>,
    /// The samples, sorted by pair.
    sorted: Vec<ContactSample>,
}

/// What one pair of colliders gives its pair of bodies.
#[derive(Clone, Copy)]
struct Part {
    /// The lower body, the higher body, and whether the pair only senses.
    key: (BodyId, BodyId, bool),
    /// Sum of the normal impulses of the points.
    impulse: Real,
    /// The impulse of the chosen point.
    strongest: Real,
    /// The distance of the chosen point (negative when it penetrates).
    depth: Real,
    /// World position of the chosen point.
    point: Vec3,
    /// The chosen point's manifold normal, from the lower body towards the higher.
    normal: Vec3,
}

impl Part {
    /// A pair that only senses: zeros.
    fn sensed(a: BodyId, b: BodyId) -> Self {
        Self {
            key: (a.min(b), a.max(b), true),
            impulse: 0.0,
            strongest: 0.0,
            depth: 0.0,
            point: Vec3::ZERO,
            normal: Vec3::ZERO,
        }
    }

    /// The order of chosen points, best first: the larger impulse, then the deeper.
    fn rank(&self, other: &Self) -> Ordering {
        other
            .strongest
            .total_cmp(&self.strongest)
            .then(self.depth.total_cmp(&other.depth))
    }

    /// The touching contact pair of colliders of bodies `a` and `b` (`a` owns collider 1).
    fn touching(pair: &ContactPair, colliders: &ColliderSet, a: BodyId, b: BodyId) -> Self {
        let pose = colliders.get(pair.collider1).map(|c| *c.position());
        let mut best = Self {
            key: (a.min(b), a.max(b), false),
            impulse: 0.0,
            strongest: Real::NEG_INFINITY,
            depth: Real::INFINITY,
            point: Vec3::ZERO,
            normal: Vec3::ZERO,
        };
        let flip = a > b;
        for manifold in pair.solver_manifolds() {
            let normal = vec3(manifold.data.normal);
            for point in &manifold.points {
                best.impulse += point.data.impulse;
                let local = manifold
                    .subshape_pos1()
                    .map_or(point.local_p1, |sub| *sub * point.local_p1);
                let candidate = Self {
                    strongest: point.data.impulse,
                    depth: point.dist,
                    point: vec3(pose.map_or(local, |pose| pose * local)),
                    normal: if flip { -normal } else { normal },
                    ..best
                };
                if candidate.rank(&best).is_lt() {
                    best = candidate;
                }
            }
        }
        best
    }
}

impl Samples {
    /// The samples of the last step.
    pub(super) fn samples(&self) -> &[ContactSample] {
        &self.sorted
    }

    /// Empties the samples (a restore).
    pub(super) fn clear(&mut self) {
        self.sorted.clear();
    }

    /// Reads the samples of the step just taken. A pair of colliders is read once: from its
    /// first collider, or from the watched one when the other is not watched.
    pub(super) fn collect(&mut self, world: &PhysicsWorld, matrix: &ResponseMatrix, sensing: bool) {
        self.sorted.clear();
        let mut parts = std::mem::take(&mut self.parts);
        let colliders = &world.colliders;
        let watches = |tag: Tag| tag.asks || tag.sensor || sensing;
        let owner = |handle| {
            let collider = colliders.get(handle)?;
            Some((body_id(collider.parent()?), Tag::of(collider)))
        };
        // Read from `own` unless the other collider is watched too and is the pair's first.
        let reads = |own: ColliderHandle, first: ColliderHandle, other: Tag| {
            own == first || !watches(other)
        };
        for (own, _) in colliders.iter().filter(|(_, c)| watches(Tag::of(c))) {
            for pair in world.narrow_phase.contact_pairs_with(own) {
                let (Some((a, ta)), Some((b, tb))) = (owner(pair.collider1), owner(pair.collider2))
                else {
                    continue;
                };
                let other = if pair.collider1 == own { tb } else { ta };
                if !pair.has_any_active_contact() || !reads(own, pair.collider1, other) {
                    continue;
                }
                if layers::sensed(matrix, ta, tb) {
                    parts.push(Part::sensed(a, b));
                } else if ta.asks || tb.asks {
                    parts.push(Part::touching(pair, colliders, a, b));
                }
            }
            for (c1, c2, intersecting) in world.narrow_phase.intersection_pairs_with(own) {
                let (Some((a, ta)), Some((b, tb))) = (owner(c1), owner(c2)) else {
                    continue;
                };
                let other = if c1 == own { tb } else { ta };
                if intersecting && reads(own, c1, other) {
                    parts.push(Part::sensed(a, b));
                }
            }
        }
        // By pair, the best point first: the group's first part gives the point and normal.
        parts.sort_by(|x, y| x.key.cmp(&y.key).then(x.rank(y)));
        for group in parts.chunk_by(|x, y| x.key == y.key) {
            let Some(best) = group.first() else {
                continue;
            };
            let (body_a, body_b, sensor) = best.key;
            self.sorted.push(ContactSample {
                body_a,
                body_b,
                sensor,
                point: best.point,
                normal: best.normal,
                impulse: group.iter().map(|part| part.impulse).sum(),
            });
        }
        parts.clear();
        self.parts = parts;
    }
}

/// The events of one kind of the step being run. Rapier calls a handler through `&self` and
/// needs it `Sync`, hence the lock. With `rapier-parallel` (Rapier 0.36.1, read in source)
/// force events still come from one loop in pair order; collision events may come from
/// workers in any order, which the drain makes moot (summed per pair of bodies, then sorted).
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

//! The loads of the next step on Rapier ([`BodyLoad`]).
//!
//! Rapier divides by a damping once, after all its substeps, so a great drag given to it as a
//! damping and a force would throw the body far within the step. Here the drag is solved for the
//! whole step before it, with the gravity and every other load, and Rapier gets the one force and
//! the one torque that take the body there, held over its substeps.
//!
//! A body may fall asleep under a load that stays the same. Rapier skips it, and its force and
//! torque stay in it: the next step compares them with those of its new load and wakes the body
//! when they differ. They are part of Rapier's state, so a saved world knows them too.

use atlas_math::{Mat3, Real, Vec3};

use super::convert::{vec3, vector};
use super::moved::Moved;
use super::rp;
use crate::types::{turning_left, LoadSum};
use crate::BodyLoad;
use rp::dynamics::{RigidBody, RigidBodyHandle, RigidBodySet};

/// The loads given since the last step, and who still holds those of the step before.
#[derive(Default)]
pub(super) struct Loads {
    /// Each loaded body once.
    next: Vec<(RigidBodyHandle, LoadSum)>,
    /// By the place of a body in Rapier's set, where it is in `next` if it is there.
    at: Vec<u32>,
    /// The bodies asleep under a load.
    held: Vec<RigidBodyHandle>,
}

/// The force and the torque that take a body through a step of `dt` under a load.
fn answer(body: &RigidBody, load: &LoadSum, gravity: Vec3, dt: Real) -> (Vec3, Vec3) {
    // Rapier brings these up to date only in its step: the body may have come or turned since.
    let mut props = body.mass_properties().clone();
    props.update_world_mass_properties(body.body_type(), body.position());
    let given = load.force + body.mass() * load.acceleration;
    let falling = vec3(body.linvel()) + dt * body.gravity_scale() * gravity;
    let force = (given + load.drag_push - load.drag * falling)
        / (Vec3::ONE + dt * load.drag * vec3(props.effective_inv_mass));
    let inverse = props.effective_world_inv_inertia;
    let inverse = Mat3::from_cols(
        Vec3::new(inverse.m11, inverse.m12, inverse.m13),
        Vec3::new(inverse.m12, inverse.m22, inverse.m23),
        Vec3::new(inverse.m13, inverse.m23, inverse.m33),
    );
    let turning = load.torque + load.angular_push - load.angular_drag * vec3(body.angvel());
    let torque = turning_left(dt * load.angular_drag, inverse) * turning;
    (force, torque)
}

fn carried(body: &RigidBody) -> (Vec3, Vec3) {
    (vec3(body.user_force()), vec3(body.user_torque()))
}

fn carry(body: &mut RigidBody, (force, torque): (Vec3, Vec3)) {
    body.reset_forces(false);
    body.reset_torques(false);
    body.add_force(vector(force), false);
    body.add_torque(vector(torque), false);
}

const NOTHING: (Vec3, Vec3) = (Vec3::ZERO, Vec3::ZERO); // fixed: neither force nor torque

impl Loads {
    fn index(&self, body: RigidBodyHandle) -> Option<usize> {
        let index = *self.at.get(body.into_raw_parts().0 as usize)? as usize;
        (self.next.get(index)?.0 == body).then_some(index)
    }

    /// Adds a load to a body.
    pub(super) fn add(&mut self, body: RigidBodyHandle, load: &BodyLoad) {
        let index = self.index(body).unwrap_or_else(|| {
            let slot = body.into_raw_parts().0 as usize;
            if slot >= self.at.len() {
                self.at.resize(slot + 1, 0);
            }
            self.at[slot] = self.next.len() as u32;
            self.next.push((body, LoadSum::default()));
            self.next.len() - 1
        });
        self.next[index].1.add(load);
    }

    /// Before a step: gives the bodies their forces and wakes those whose load changed.
    pub(super) fn begin(
        &mut self,
        bodies: &mut RigidBodySet,
        moved: &mut Moved,
        gravity: Vec3,
        dt: Real,
    ) {
        // In the order a restored world finds them: bodies that wake make islands in it.
        let mut held = std::mem::take(&mut self.held);
        held.sort_unstable_by_key(|body| body.into_raw_parts());
        let ended = held.iter().filter(|body| self.index(**body).is_none());
        let ended = ended.map(|body| (*body, None));
        let loaded = self.next.iter().map(|(body, load)| (*body, Some(load)));
        for (handle, load) in ended.chain(loaded) {
            let Some(body) = bodies.get(handle) else {
                continue;
            };
            let wanted = load.map_or(NOTHING, |load| answer(body, load, gravity, dt));
            // The body rests as it was; asking for it to change would cost Rapier a pass.
            if wanted == carried(body) {
                continue;
            }
            if let Some(body) = bodies.get_mut(handle) {
                carry(body, wanted);
                if body.is_sleeping() {
                    body.wake_up(true);
                    moved.mark(handle);
                }
            }
        }
        held.clear();
        self.held = held;
    }

    /// After a step: the loads are spent. A body asleep keeps what its load asks of it at rest.
    pub(super) fn end(&mut self, bodies: &mut RigidBodySet, gravity: Vec3, dt: Real) {
        for (handle, load) in self.next.drain(..) {
            let Some(body) = bodies.get(handle) else {
                continue;
            };
            let kept = if body.is_sleeping() {
                answer(body, &load, gravity, dt)
            } else {
                NOTHING
            };
            if kept != NOTHING {
                self.held.push(handle);
            }
            if kept != carried(body) {
                if let Some(body) = bodies.get_mut(handle) {
                    carry(body, kept);
                }
            }
        }
    }

    /// Takes the bodies of a restored world, which had no load given since its last step.
    pub(super) fn restore(&mut self, bodies: &RigidBodySet) {
        self.next.clear();
        self.held.clear();
        let holding = bodies.iter().filter(|(_, body)| carried(body) != NOTHING);
        self.held.extend(holding.map(|(handle, _)| handle));
    }
}

//! The blows joints take between two steps (PH-13). An impulse or a velocity given to a body is
//! taken up by its joints in the first substep of the next step, and Rapier keeps the impulses
//! of the last one only. So the blow is read before the step, from the speed the two anchors
//! part with where the joint does not let them.

use std::collections::BTreeMap;

use atlas_math::{Real, Vec3};
use rp::dynamics::{GenericJoint, JointAxesMask, RigidBody};
use rp::math::Vector;

use super::convert::{joint_id, vec3, vector, JointHandle};
use super::rp;
use crate::JointId;
use rp::pipeline::PhysicsWorld;

/// The joints struck before the step, with the impulse (N s) each takes up in it.
#[derive(Default)]
pub(super) struct Knocks(BTreeMap<JointId, Real>);

impl Knocks {
    pub(super) fn clear(&mut self) {
        self.0.clear();
    }

    /// Reads the blows of the step about to be taken.
    pub(super) fn collect(&mut self, world: &PhysicsWorld) {
        self.0.clear();
        for (handle, joint) in world.impulse_joints.iter() {
            let bodies = (
                world.bodies.get(joint.body1()),
                world.bodies.get(joint.body2()),
            );
            if let (Some(a), Some(b)) = bodies {
                let blow = blow(a, b, &joint.data);
                if blow > 0.0 {
                    self.0.insert(joint_id(JointHandle::Impulse(handle)), blow);
                }
            }
        }
    }

    /// The blow `joint` took up in the last step.
    pub(super) fn of(&self, joint: JointId) -> Real {
        self.0.get(&joint).copied().unwrap_or_default()
    }
}

/// The impulse that stops the anchors of two bodies from parting where `joint` holds them.
fn blow(a: &RigidBody, b: &RigidBody, joint: &GenericJoint) -> Real {
    let frame = *a.position() * joint.local_frame1;
    let anchor_a = frame.translation;
    let anchor_b = (*b.position() * joint.local_frame2).translation;
    let parting = vec3(b.velocity_at_point(anchor_b) - a.velocity_at_point(anchor_a));
    let apart = vec3(anchor_b - anchor_a);
    let coupled = joint.coupled_axes & joint.limit_axes & JointAxesMask::LIN_AXES;
    let held = if coupled.is_empty() {
        let axes = [
            (JointAxesMask::LIN_X, Vec3::X),
            (JointAxesMask::LIN_Y, Vec3::Y),
            (JointAxesMask::LIN_Z, Vec3::Z),
        ];
        let mut held = Vec3::ZERO;
        for (at, (axis, unit)) in axes.into_iter().enumerate() {
            let way = vec3(frame.rotation * vector(unit));
            let speed = parting.dot(way);
            let stopped = joint.limit_axes.contains(axis) && {
                let place = apart.dot(way);
                let limit = &joint.limits[at];
                (place >= limit.max && speed > 0.0) || (place <= limit.min && speed < 0.0)
            };
            if joint.locked_axes.contains(axis) || stopped {
                held += way * speed;
            }
        }
        held
    } else {
        // A rope holds along itself once it is taut.
        let way = apart.normalize_or_zero();
        let speed = parting.dot(way);
        if apart.length() >= joint.limits[0].max && speed > 0.0 {
            way * speed
        } else {
            Vec3::ZERO
        }
    };
    let speed = held.length();
    if speed <= 0.0 {
        return 0.0;
    }
    let way = vector(held / speed);
    let yields = give(a, anchor_a, way) + give(b, anchor_b, way);
    if yields > 0.0 {
        speed / yields
    } else {
        0.0
    }
}

/// How fast the point of `body` goes along `way` for one N s of push along it.
fn give(body: &RigidBody, point: Vector, way: Vector) -> Real {
    let mass = body.mass_properties();
    let arm = point - mass.world_com;
    let turn = (mass.effective_world_inv_inertia * arm.cross(way)).cross(arm);
    (mass.effective_inv_mass * way + turn).dot(way)
}

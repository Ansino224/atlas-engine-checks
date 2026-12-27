//! Joints and motors on Rapier's generic joint.

use atlas_core::{err, Result};
use atlas_math::{Real, Vec3};

use super::convert::{body_handle, body_id, joint_handle, joint_id, rotation, vector, JointHandle};
use super::knocks::Knocks;
use super::rp;
use crate::errors::{INVALID_VALUE, UNKNOWN_JOINT};
use crate::{BodyId, JointDesc, JointId, JointImpulse, JointKind, Motor};
use rp::dynamics::{
    FixedJointBuilder, GenericJoint, ImpulseJoint, JointAxesMask, JointAxis, MotorModel,
    PrismaticJointBuilder, RevoluteJointBuilder, RopeJointBuilder, SphericalJointBuilder,
    SpringJointBuilder,
};
use rp::pipeline::PhysicsWorld;

fn check_motor(motor: &Motor) -> Result<()> {
    let finite = motor.target_position.is_finite() && motor.target_velocity.is_finite();
    let gains = [motor.stiffness, motor.damping, motor.max_force];
    if finite && gains.iter().all(|g| g.is_finite() && *g >= 0.0) {
        Ok(())
    } else {
        Err(err!(INVALID_VALUE, what = "joint motor"))
    }
}

fn unit_axis(axis: Vec3) -> Result<Vec3> {
    if axis.is_finite() && axis.length_squared() > 0.0 {
        Ok(axis.normalize())
    } else {
        Err(err!(INVALID_VALUE, what = "joint axis"))
    }
}

fn check_limits(limits: Option<[Real; 2]>) -> Result<()> {
    match limits {
        Some([low, high]) if !(low.is_finite() && high.is_finite() && low <= high) => {
            Err(err!(INVALID_VALUE, what = "joint limits"))
        }
        _ => Ok(()),
    }
}

/// The most a spring or a motor with these gains pulls with: nothing without any, which Rapier
/// would take for one that cannot be moved at all.
fn pull(stiffness: Real, damping: Real, most: Real) -> Real {
    if stiffness > 0.0 || damping > 0.0 {
        most
    } else {
        0.0
    }
}

/// Puts a motor on the free axis of a joint.
fn put_motor(joint: &mut GenericJoint, axis: JointAxis, motor: &Motor) {
    joint.set_motor(
        axis,
        motor.target_position,
        motor.target_velocity,
        motor.stiffness,
        motor.damping,
    );
    joint.set_motor_max_force(axis, pull(motor.stiffness, motor.damping, motor.max_force));
}

/// A length, a stiffness or a damping of a joint.
fn check_size(what: &str, value: Real) -> Result<Real> {
    if value.is_finite() && value >= 0.0 {
        Ok(value)
    } else {
        Err(err!(INVALID_VALUE, what = what))
    }
}

/// Rapier's joint for `desc`, with anchors and axes in the frames of the two bodies.
fn generic(desc: &JointDesc) -> Result<GenericJoint> {
    if !desc.anchor_a.is_finite() || !desc.anchor_b.is_finite() {
        return Err(err!(INVALID_VALUE, what = "joint anchor"));
    }
    if !desc.rotation.is_finite() || !desc.rotation.is_normalized() {
        return Err(err!(INVALID_VALUE, what = "joint rotation"));
    }
    let (a, b) = (vector(desc.anchor_a), vector(desc.anchor_b));
    let mut joint: GenericJoint = match &desc.kind {
        JointKind::Fixed => FixedJointBuilder::new()
            .local_anchor1(a)
            .local_anchor2(b)
            .build()
            .into(),
        JointKind::Spherical => SphericalJointBuilder::new()
            .local_anchor1(a)
            .local_anchor2(b)
            .build()
            .into(),
        JointKind::Revolute {
            axis,
            limits,
            motor,
        } => {
            check_limits(*limits)?;
            let mut builder = RevoluteJointBuilder::new(vector(unit_axis(*axis)?))
                .local_anchor1(a)
                .local_anchor2(b);
            if let Some(range) = limits {
                builder = builder.limits(*range);
            }
            let mut joint: GenericJoint = builder.build().into();
            if let Some(motor) = motor {
                check_motor(motor)?;
                put_motor(&mut joint, JointAxis::AngX, motor);
            }
            joint
        }
        JointKind::Prismatic {
            axis,
            limits,
            motor,
        } => {
            check_limits(*limits)?;
            let mut builder = PrismaticJointBuilder::new(vector(unit_axis(*axis)?))
                .local_anchor1(a)
                .local_anchor2(b);
            if let Some(range) = limits {
                builder = builder.limits(*range);
            }
            let mut joint: GenericJoint = builder.build().into();
            if let Some(motor) = motor {
                check_motor(motor)?;
                put_motor(&mut joint, JointAxis::LinX, motor);
            }
            joint
        }
        JointKind::Distance { length } => {
            RopeJointBuilder::new(check_size("joint length", *length)?)
                .local_anchor1(a)
                .local_anchor2(b)
                .build()
                .into()
        }
        JointKind::Spring {
            length,
            stiffness,
            damping,
        } => {
            let mut joint: GenericJoint = SpringJointBuilder::new(
                check_size("joint length", *length)?,
                check_size("joint stiffness", *stiffness)?,
                check_size("joint damping", *damping)?,
            )
            .spring_model(MotorModel::AccelerationBased)
            .local_anchor1(a)
            .local_anchor2(b)
            .build()
            .into();
            joint.set_motor_max_force(JointAxis::LinX, pull(*stiffness, *damping, Real::MAX));
            joint
        }
    };
    // Both frames were made from the axis in body B's frame: body A sees it turned by the rest.
    joint.local_frame1.rotation = rotation(desc.rotation) * joint.local_frame1.rotation;
    joint.set_contacts_enabled(desc.contacts);
    Ok(joint)
}

/// Adds the joint of `desc` between two bodies of `world`.
pub(super) fn add(world: &mut PhysicsWorld, desc: &JointDesc) -> Result<JointId> {
    let joint = generic(desc)?;
    let (a, b) = (body_handle(desc.body_a), body_handle(desc.body_b));
    let handle = if desc.multibody {
        let handle = world
            .multibody_joints
            .insert(a, b, joint, true)
            .ok_or_else(|| err!(INVALID_VALUE, what = "a multibody joint that closes a loop"))?;
        JointHandle::Multibody(handle)
    } else {
        JointHandle::Impulse(world.impulse_joints.insert(a, b, joint, true))
    };
    Ok(joint_id(handle))
}

/// The bodies of a joint, the first one first.
pub(super) fn bodies(world: &PhysicsWorld, id: JointId) -> Result<(BodyId, BodyId)> {
    let pair = match joint_handle(id) {
        JointHandle::Impulse(handle) => world
            .impulse_joints
            .get(handle)
            .map(|joint| (joint.body1(), joint.body2())),
        JointHandle::Multibody(handle) => {
            world
                .multibody_joints
                .get(handle)
                .and_then(|(multibody, link)| {
                    let link = multibody.link(link)?;
                    let parent = multibody.link(link.parent_id()?)?;
                    Some((parent.rigid_body_handle(), link.rigid_body_handle()))
                })
        }
    };
    pair.map(|(a, b)| (body_id(a), body_id(b)))
        .ok_or_else(|| err!(UNKNOWN_JOINT, id = id.raw()))
}

/// Removes a joint and wakes its bodies.
pub(super) fn remove(world: &mut PhysicsWorld, id: JointId) -> Result<()> {
    bodies(world, id)?;
    match joint_handle(id) {
        JointHandle::Impulse(handle) => drop(world.impulse_joints.remove(handle, true)),
        JointHandle::Multibody(handle) => world.multibody_joints.remove(handle, true),
    }
    Ok(())
}

/// The one free axis a motor can drive: the angle of a revolute joint or the distance of a
/// prismatic one.
fn motor_axis(joint: &GenericJoint) -> Result<JointAxis> {
    let locked = joint.locked_axes;
    if locked == JointAxesMask::LOCKED_REVOLUTE_AXES {
        Ok(JointAxis::AngX)
    } else if locked == JointAxesMask::LOCKED_PRISMATIC_AXES {
        Ok(JointAxis::LinX)
    } else {
        Err(err!(
            INVALID_VALUE,
            what = "a motor on a joint without one free axis"
        ))
    }
}

/// Replaces the motor of a joint and wakes its bodies.
pub(super) fn set_motor(world: &mut PhysicsWorld, id: JointId, motor: &Motor) -> Result<()> {
    check_motor(motor)?;
    let unknown = || err!(UNKNOWN_JOINT, id = id.raw());
    match joint_handle(id) {
        JointHandle::Impulse(handle) => {
            let joint = world
                .impulse_joints
                .get_mut(handle, true)
                .ok_or_else(unknown)?;
            let axis = motor_axis(&joint.data)?;
            put_motor(&mut joint.data, axis, motor);
        }
        JointHandle::Multibody(handle) => {
            let (multibody, link_id) =
                world.multibody_joints.get_mut(handle).ok_or_else(unknown)?;
            let link = multibody.link_mut(link_id).ok_or_else(unknown)?;
            let axis = motor_axis(&link.joint.data)?;
            put_motor(&mut link.joint.data, axis, motor);
            let body = link.rigid_body_handle();
            world.wake_up(body, true);
        }
    }
    Ok(())
}

/// What each impulse joint carried during the last step. Rapier writes back the impulses of the
/// last substep only (it starts every one from nothing), so that one stands for them all, or
/// the blow of the first one when it was larger.
pub(super) fn impulses(world: &PhysicsWorld, knocks: &Knocks) -> Vec<JointImpulse> {
    let substeps = world.integration_parameters.num_solver_iterations as Real;
    let carried = |joint: &ImpulseJoint| {
        let along = |axis: usize| {
            joint.impulses[axis] + joint.data.limits[axis].impulse + joint.data.motors[axis].impulse
        };
        Vec3::new(along(0), along(1), along(2)).length() * substeps
    };
    world
        .impulse_joints
        .iter()
        .map(|(handle, joint)| {
            let id = joint_id(JointHandle::Impulse(handle));
            JointImpulse {
                joint: id,
                impulse: carried(joint).max(knocks.of(id)),
            }
        })
        .collect()
}

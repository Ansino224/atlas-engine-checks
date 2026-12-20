//! Conversion between the Atlas types and Rapier's: the only place both appear.
//!
//! The Atlas `Real` and Rapier's are the same type in each precision (the `f64` crate by
//! default, the `f32` one with `rapier-f32`), so the conversions copy components and never cast.

use atlas_math::{Quat, Vec3};

use super::layers::{collides_with, Tag};
use super::rp;
use super::surfaces::Surface;
use crate::{BodyId, ColliderDesc, CombineRule, JointId, Shape};
use rp::data::Index;
use rp::dynamics::{
    CoefficientCombineRule, ImpulseJointHandle, MultibodyJointHandle, RigidBodyHandle,
};
use rp::geometry::{
    ActiveCollisionTypes, ColliderBuilder, Group, InteractionGroups, InteractionTestMode,
    SharedShape,
};
use rp::math::{Pose, Rotation, Vector};

/// The top bit of a joint id marks a multibody joint.
const MULTIBODY_BIT: u64 = 1 << 63; // fixed: the id layout of this backend

pub(super) fn vector(v: Vec3) -> Vector {
    Vector::new(v.x, v.y, v.z)
}

pub(super) fn vec3(v: Vector) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

pub(super) fn rotation(q: Quat) -> Rotation {
    Rotation::from_xyzw(q.x, q.y, q.z, q.w)
}

pub(super) fn quat(r: Rotation) -> Quat {
    Quat::from_xyzw(r.x, r.y, r.z, r.w)
}

pub(super) fn pose(position: Vec3, orientation: Quat) -> Pose {
    Pose::from_parts(vector(position), rotation(orientation))
}

/// Rapier's shape for an Atlas shape (already validated).
pub(super) fn shape(shape: &Shape) -> SharedShape {
    match shape {
        Shape::Box { half_extents } => {
            SharedShape::cuboid(half_extents.x, half_extents.y, half_extents.z)
        }
        Shape::Sphere { radius } => SharedShape::ball(*radius),
        Shape::Capsule {
            half_height,
            radius,
        } => SharedShape::capsule_y(*half_height, *radius),
        Shape::Boxes(parts) => SharedShape::compound(
            parts
                .iter()
                .map(|part| {
                    let h = part.half_extents;
                    (
                        Pose::from_translation(vector(part.center)),
                        SharedShape::cuboid(h.x, h.y, h.z),
                    )
                })
                .collect(),
        ),
    }
}

/// Rapier's combine rule for an Atlas one. Rapier ranks its rules in the same order (the later
/// wins), so the pair's rule is the same on both sides (read in Rapier 0.36.1 source,
/// `dynamics/coefficient_combine_rule.rs`).
fn combine_rule(rule: CombineRule) -> CoefficientCombineRule {
    match rule {
        CombineRule::Average => CoefficientCombineRule::Average,
        CombineRule::Min => CoefficientCombineRule::Min,
        CombineRule::Multiply => CoefficientCombineRule::Multiply,
        CombineRule::Max => CoefficientCombineRule::Max,
    }
}

/// Rapier's collider for an Atlas collider (already validated), without its mass and events:
/// shape, pose in the body, surface, sensor flag, layers (collision groups), the layers it
/// collides with (solver groups, from `collide_rows`) and its tag.
pub(super) fn collider(
    desc: &ColliderDesc,
    collide_rows: &[u32; 32],
    asks: bool,
) -> ColliderBuilder {
    let groups = |filter: u32| {
        InteractionGroups::new(
            Group::from_bits_retain(desc.layers),
            Group::from_bits_retain(filter),
            InteractionTestMode::And,
        )
    };
    let tag = Tag {
        layers: desc.layers,
        sensor: desc.sensor,
        asks,
        surface: Surface::of(desc).is_some(),
    };
    let mut builder = ColliderBuilder::new(shape(&desc.shape))
        .position(pose(desc.position, desc.rotation))
        .friction(desc.material.friction)
        .restitution(desc.material.restitution)
        .friction_combine_rule(combine_rule(desc.material.friction_combine))
        .restitution_combine_rule(combine_rule(desc.material.restitution_combine))
        .sensor(desc.sensor)
        .collision_groups(groups(desc.mask))
        .solver_groups(groups(collides_with(collide_rows, desc.layers)))
        .user_data(tag.data());
    if desc.sensor {
        // A sensor also finds kinematic bodies (a character entering a static zone).
        builder = builder.active_collision_types(
            ActiveCollisionTypes::default()
                | ActiveCollisionTypes::KINEMATIC_KINEMATIC
                | ActiveCollisionTypes::KINEMATIC_FIXED,
        );
    }
    builder
}

fn pack(index: Index) -> u64 {
    let (slot, generation) = index.into_raw_parts();
    (u64::from(generation) << 32) | u64::from(slot)
}

fn unpack(raw: u64) -> Index {
    Index::from_raw_parts(raw as u32, (raw >> 32) as u32)
}

pub(super) fn body_id(handle: RigidBodyHandle) -> BodyId {
    BodyId::from_raw(pack(handle.0))
}

pub(super) fn body_handle(id: BodyId) -> RigidBodyHandle {
    RigidBodyHandle(unpack(id.raw()))
}

/// The two kinds of Rapier joint behind one Atlas id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum JointHandle {
    Impulse(ImpulseJointHandle),
    Multibody(MultibodyJointHandle),
}

pub(super) fn joint_id(handle: JointHandle) -> JointId {
    JointId::from_raw(match handle {
        JointHandle::Impulse(h) => pack(h.0),
        JointHandle::Multibody(h) => pack(h.0) | MULTIBODY_BIT,
    })
}

pub(super) fn joint_handle(id: JointId) -> JointHandle {
    let raw = id.raw();
    if raw & MULTIBODY_BIT == 0 {
        JointHandle::Impulse(ImpulseJointHandle(unpack(raw)))
    } else {
        JointHandle::Multibody(MultibodyJointHandle(unpack(raw & !MULTIBODY_BIT)))
    }
}

//! The world place of a body entity under parents (L-runtime-19): a body entity's
//! `LocalTransform` is relative to its parent, as for every entity, so the physics world gets
//! the local transform composed with the parents' ([`world_pose`]) and a dynamic body's pose is
//! written back through the inverse ([`local_pose`]). A root (no `Parent`, or a parent that is
//! gone or has no `LocalTransform`, which propagation also treats as a root) keeps its local
//! transform as its world pose, bit for bit.
//!
//! The chain is composed as propagation composes world matrices (`parent_world * local`, the
//! root first) for the position; the rotation is the product of the rotations, and of a half turn
//! for a parent that mirrors: a body cannot be mirrored, and what is left of a mirror after that
//! half turn is every axis turned around, which does not change as the body turns. What the scales
//! do to the colliders is in [`physics_scale`](crate::physics_scale).

use atlas_ecs::{Entity, World};
use atlas_math::{Mat4, Quat, Transform, Vec3};
use atlas_scene::{LocalTransform, Parent};

/// The longest parent chain followed; a longer one (a cycle, which propagation refuses) counts
/// as a root.
const MAX_DEPTH: usize = 1024; // fixed: far deeper than any scene; a guard against cycles

/// The local transforms of the parents of `entity`, the nearest first (none for a root), or
/// `None` for a chain that is too long.
fn chain(world: &World, entity: Entity) -> Option<Vec<Transform>> {
    let mut chain: Vec<Transform> = Vec::new();
    let mut next = world.get::<Parent>(entity).map(|p| p.0);
    while let Some(parent) = next {
        let Some(local) = world.get::<LocalTransform>(parent) else {
            break;
        };
        if chain.len() == MAX_DEPTH {
            return None;
        }
        chain.push(local.0);
        next = world.get::<Parent>(parent).map(|p| p.0);
    }
    Some(chain)
}

/// The turn a parent gives the bodies under it: its rotation, and for a scale with negative parts
/// the half turn that has the same signs, or the opposite ones when it mirrors.
fn turn(parent: &Transform) -> Quat {
    let negative = parent.scale.to_array().map(|s| s < 0.0);
    let mirrors = negative.iter().filter(|n| **n).count() % 2 == 1;
    let half = match negative.map(|n| n != mirrors) {
        [false, true, true] => Quat::from_xyzw(1.0, 0.0, 0.0, 0.0),
        [true, false, true] => Quat::from_xyzw(0.0, 1.0, 0.0, 0.0),
        [true, true, false] => Quat::from_xyzw(0.0, 0.0, 1.0, 0.0),
        _ => return parent.rotation,
    };
    parent.rotation * half
}

/// The scales of the parents of `entity`, the nearest first (none for a root).
pub(crate) fn parent_scales(world: &World, entity: Entity) -> impl Iterator<Item = Vec3> {
    let chain = chain(world, entity).unwrap_or_default();
    chain.into_iter().map(|local| local.scale)
}

/// The parents the world place of `entity` depends on, the nearest first: up to the first one
/// without a `LocalTransform`, which ends the chain until it gets one.
pub(crate) fn parents(world: &World, entity: Entity) -> Vec<Entity> {
    let mut out = Vec::new();
    let mut next = world.get::<Parent>(entity).map(|p| p.0);
    while let Some(parent) = next.filter(|_| out.len() < MAX_DEPTH) {
        out.push(parent);
        next = world
            .get::<LocalTransform>(parent)
            .and_then(|_| world.get::<Parent>(parent))
            .map(|p| p.0);
    }
    out
}

/// The world frame of an entity's parents.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Frame {
    matrix: Mat4,
    rotation: Quat,
}

impl Frame {
    /// The frame of the parents of `entity`, or `None` for a root.
    pub(crate) fn of(world: &World, entity: Entity) -> Option<Self> {
        let chain = chain(world, entity)?;
        let mut frame = Self {
            matrix: chain.last()?.matrix(),
            rotation: turn(chain.last()?),
        };
        for local in chain.iter().rev().skip(1) {
            frame.matrix *= local.matrix();
            frame.rotation *= turn(local);
        }
        Some(frame)
    }

    /// The world pose of a local transform in this frame.
    pub(crate) fn to_world(self, local: &Transform) -> (Vec3, Quat) {
        (
            self.matrix.transform_point3(local.translation),
            self.rotation * local.rotation,
        )
    }

    /// A vector of a local frame `local` under this one, in the world (its scales included).
    pub(crate) fn vector_to_world(self, local: &Transform, v: Vec3) -> Vec3 {
        self.matrix
            .transform_vector3(local.rotation * (local.scale * v))
    }

    /// The local place and rotation of a world pose in this frame.
    pub(crate) fn to_local(self, position: Vec3, rotation: Quat) -> (Vec3, Quat) {
        (
            self.matrix.inverse().transform_point3(position),
            self.rotation.inverse() * rotation,
        )
    }
}

/// The world pose of `entity` whose local transform is `local`.
pub(crate) fn world_pose(world: &World, entity: Entity, local: &Transform) -> (Vec3, Quat) {
    match Frame::of(world, entity) {
        Some(frame) => frame.to_world(local),
        None => (local.translation, local.rotation),
    }
}

/// The vector `v` of the frame of `entity`, whose local transform is `local`, in the world.
#[cfg(feature = "anim")]
pub(crate) fn world_vector(world: &World, entity: Entity, local: &Transform, v: Vec3) -> Vec3 {
    match Frame::of(world, entity) {
        Some(frame) => frame.vector_to_world(local, v),
        None => local.rotation * (local.scale * v),
    }
}

/// The local place and rotation of `entity` at the world pose `position` and `rotation`.
pub(crate) fn local_pose(
    world: &World,
    entity: Entity,
    position: Vec3,
    rotation: Quat,
) -> (Vec3, Quat) {
    match Frame::of(world, entity) {
        Some(frame) => frame.to_local(position, rotation),
        None => (position, rotation),
    }
}

/// How many parents `entity` has (0 for a root), so poses are written back parents first.
pub(crate) fn depth(world: &World, entity: Entity) -> usize {
    let mut depth = 0;
    let mut next = world.get::<Parent>(entity).map(|p| p.0);
    while let Some(parent) = next {
        if depth == MAX_DEPTH || world.get::<LocalTransform>(parent).is_none() {
            break;
        }
        depth += 1;
        next = world.get::<Parent>(parent).map(|p| p.0);
    }
    depth
}

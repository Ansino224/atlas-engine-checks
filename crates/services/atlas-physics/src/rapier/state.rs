//! Saving, restoring and hashing a Rapier world.
//!
//! A saved state is a copy of every part of `PhysicsWorld` that carries simulation state:
//! bodies, colliders, joints, islands (sleep), the broad phase and the narrow phase (contacts
//! and warm-start impulses), and the CCD solver's cache. The step pipeline holds only scratch
//! buffers (Rapier's own note) and is made anew on restore. The copy is in memory; a byte
//! format for files and the network is not part of trait v0.

use atlas_math::StateHasher;

use super::rp;
use rp::dynamics::{
    CCDSolver, ImpulseJointSet, IslandManager, MultibodyJointSet, RigidBodySet, SoftBodySet,
};
use rp::geometry::{BroadPhaseBvh, ColliderSet, NarrowPhase};
use rp::pipeline::{PhysicsPipeline, PhysicsWorld};

/// Everything of a world a replay depends on.
pub(super) struct Saved {
    islands: IslandManager,
    broad_phase: BroadPhaseBvh,
    narrow_phase: NarrowPhase,
    bodies: RigidBodySet,
    colliders: ColliderSet,
    impulse_joints: ImpulseJointSet,
    multibody_joints: MultibodyJointSet,
    soft_bodies: SoftBodySet,
    ccd_solver: CCDSolver,
}

pub(super) fn save(world: &PhysicsWorld) -> Saved {
    Saved {
        islands: world.islands.clone(),
        broad_phase: world.broad_phase.clone(),
        narrow_phase: world.narrow_phase.clone(),
        bodies: world.bodies.clone(),
        colliders: world.colliders.clone(),
        impulse_joints: world.impulse_joints.clone(),
        multibody_joints: world.multibody_joints.clone(),
        soft_bodies: world.soft_bodies.clone(),
        ccd_solver: world.ccd_solver.clone(),
    }
}

pub(super) fn restore(world: &mut PhysicsWorld, saved: &Saved) {
    world.islands = saved.islands.clone();
    world.broad_phase = saved.broad_phase.clone();
    world.narrow_phase = saved.narrow_phase.clone();
    world.bodies = saved.bodies.clone();
    world.colliders = saved.colliders.clone();
    world.impulse_joints = saved.impulse_joints.clone();
    world.multibody_joints = saved.multibody_joints.clone();
    world.soft_bodies = saved.soft_bodies.clone();
    world.ccd_solver = saved.ccd_solver.clone();
    world.physics_pipeline = PhysicsPipeline::new();
}

/// Hashes a Rapier scalar of either precision (widening `f32` is exact).
fn put<T: Into<f64>>(hasher: &mut StateHasher, value: T) {
    hasher.write_f64(value.into());
}

fn put3(hasher: &mut StateHasher, v: rp::math::Vector) {
    put(hasher, v.x);
    put(hasher, v.y);
    put(hasher, v.z);
}

/// The tick, then every body in handle order: handle, position, rotation, velocities, sleep.
pub(super) fn hash(world: &PhysicsWorld, tick: u64) -> u64 {
    let mut hasher = StateHasher::new();
    hasher.write_u64(tick);
    hasher.write_u64(world.bodies.len() as u64);
    for (handle, body) in world.bodies.iter() {
        let (slot, generation) = handle.into_raw_parts();
        hasher.write_u32(slot);
        hasher.write_u32(generation);
        put3(&mut hasher, body.translation());
        let r = body.rotation();
        for c in [r.x, r.y, r.z, r.w] {
            put(&mut hasher, c);
        }
        put3(&mut hasher, body.linvel());
        put3(&mut hasher, body.angvel());
        hasher.write_u8(u8::from(body.is_sleeping()));
    }
    hasher.finish()
}

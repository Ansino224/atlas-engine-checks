//! The break rule of joints (PH-13): the engine's own, on the impulses a backend reports.

use std::collections::BTreeMap;

use atlas_core::Result;
use atlas_math::Real;

use crate::{BrokenJoint, JointId, PhysicsBackend};

/// The joints that carried more than their force (N) in `limits` during the last step, which
/// took `dt` seconds, in the order of their ids. A joint without a force in `limits` never
/// breaks. They stay in the world: the caller removes them
/// ([`PhysicsBackend::remove_joint`]) before the next step, after any save of the last one, so
/// that no saved state holds a removal half done.
///
/// # Errors
/// Those of [`PhysicsBackend::joint_bodies`].
pub fn broken_joints(
    backend: &dyn PhysicsBackend,
    limits: &BTreeMap<JointId, Real>,
    dt: Real,
) -> Result<Vec<BrokenJoint>> {
    let mut broken = Vec::new();
    if limits.is_empty() {
        return Ok(broken);
    }
    for carried in backend.joint_impulses() {
        let force = carried.impulse / dt;
        if limits.get(&carried.joint).is_some_and(|most| force > *most) {
            let (body_a, body_b) = backend.joint_bodies(carried.joint)?;
            broken.push(BrokenJoint {
                joint: carried.joint,
                body_a,
                body_b,
                force,
            });
        }
    }
    broken.sort_by_key(|one| one.joint);
    Ok(broken)
}

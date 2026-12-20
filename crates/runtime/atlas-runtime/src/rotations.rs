//! The repair of rotations a script wrote (engine pitfalls section 4, EP-7): a script that
//! composes a rotation every tick, by hand or with rounded constants, drifts from unit length,
//! and a non-unit rotation scales and deforms the object it turns. After each script system the
//! run puts every local rotation written in this tick back to unit length when it has left
//! [`Tol::UNIT`]; a rotation within it keeps its bits, and one with no direction (zero or not
//! finite) is left to the propagation, which refuses it with its entity named.

use atlas_core::Result;
use atlas_ecs::World;
use atlas_math::{QuatRepair, Tol};
use atlas_scene::LocalTransform;

/// Renormalises the drifted rotations of the local transforms written in the world's current
/// tick (the chunks whose `LocalTransform` column changed in it).
///
/// # Errors
/// A failed query.
pub(crate) fn renormalize_written(world: &mut World) -> Result<()> {
    let tick = world.tick();
    world.for_each_chunk_changed::<(&mut LocalTransform,), LocalTransform>(tick, |_, (locals,)| {
        for local in locals {
            let rotation = local.0.rotation;
            if let Some(fixed) = rotation.renormalize_if_drifted(Tol::UNIT) {
                local.0.rotation = fixed;
            }
        }
    })
}

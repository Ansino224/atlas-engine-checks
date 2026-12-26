//! How an entity that sees or hears (a camera, a listener) is turned in the world: along the axes
//! of its world matrix, without its scale, and never a turn that is none. A stretched parent over
//! a turned child bends the axes, and an entity shrunk to nothing has none.

use atlas_ecs::{Entity, World};
use atlas_math::{view_turn, Mat4, Quat, QuatRepair, Tol};
use atlas_scene::Links;

/// The longest parent chain followed.
const MAX_DEPTH: usize = 1024; // fixed: far deeper than any scene; a guard against cycles

/// The unit rotation of `entity`, whose world matrix is `matrix`. A matrix with no size along an
/// axis has lost the turn: it is then the product of the rotations of the entity and its parents,
/// up to one that is turned off.
pub(crate) fn of(world: &World, entity: Entity, matrix: &Mat4) -> Quat {
    if let Some(turn) = view_turn(matrix) {
        return turn;
    }
    let mut turn = Quat::IDENTITY;
    let links = Links::new(world);
    let mut next = Some(entity);
    for _ in 0..MAX_DEPTH {
        let Some(local) = next.and_then(|e| links.transform(e)) else {
            break;
        };
        turn = local.0.rotation * turn;
        next = next.and_then(|e| links.parent(e));
    }
    turn.renormalize_if_drifted(Tol::UNIT)
        .unwrap_or(Quat::IDENTITY)
}

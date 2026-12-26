//! What a script asks of its own entity beyond its fields (ATS-22): a clip of its `Animator`, a
//! turn about its vertical, and facing a direction of the world. A request is carried out in the
//! script's own tick, after the fields the call wrote.

use atlas_core::Result;
use atlas_ecs::{Entity, World};
use atlas_math::{det, Mat4, Quat, Real, Vec3};
use atlas_scene::{Links, LocalTransform};
use atlas_script::EntityCall;

/// The longest parent chain followed; a longer one (a cycle, which propagation refuses) ends
/// there.
const MAX_DEPTH: usize = 1024; // fixed: far deeper than any scene; a guard against cycles
/// The squared length under which the part of a direction on the ground plane gives no angle.
const NO_WAY: Real = 1e-12; // fixed: a millionth of a unit vector, far above rounding in f64

/// Carries out `call` for `entity`.
///
/// # Errors
/// `ATL-SCR-0080` for an entity without what the call works on.
pub(crate) fn carry_out(world: &mut World, entity: Entity, call: &EntityCall) -> Result<()> {
    match call {
        EntityCall::Play(clip) => play(world, entity, clip).map_err(|why| call.refused(why)),
        EntityCall::RotateY(angle) => turn(world, entity, call, |_| *angle),
        EntityCall::Face(direction, most) => {
            let to_parent = parents(world, entity).inverse();
            let [x, y, z] = direction.map(|part| part as Real);
            let way = to_parent.transform_vector3(Vec3::new(x, y, z));
            turn(world, entity, call, |rotation| {
                let Some(wanted) = yaw(way) else { return 0.0 };
                let left = shorter(wanted - heading(rotation));
                left.clamp(-*most, *most)
            })
        }
    }
}

/// Plays `clip` on the Animator of `entity` from its start, or says why it cannot.
#[cfg(feature = "anim")]
fn play(world: &mut World, entity: Entity, clip: &str) -> Result<(), &'static str> {
    let Some(animator) = world.get_mut::<crate::anim::Animator>(entity) else {
        return Err("it has no Animator");
    };
    if !animator.graph.is_empty() {
        return Err("its Animator plays a graph, which chooses the clip: set its parameters");
    }
    clip.clone_into(&mut animator.clip);
    animator.time = 0.0;
    animator.playing = true;
    Ok(())
}

#[cfg(not(feature = "anim"))]
fn play(_: &mut World, _: Entity, _: &str) -> Result<(), &'static str> {
    Err("this build has no animation")
}

/// Turns `entity` about the vertical of its parent by the angle `by` gives for its rotation.
fn turn(
    world: &mut World,
    entity: Entity,
    call: &EntityCall,
    by: impl FnOnce(Quat) -> f64,
) -> Result<()> {
    let Some(local) = world.get::<LocalTransform>(entity) else {
        return Err(call.refused("it has no LocalTransform"));
    };
    let rotation = local.0.rotation;
    let half = by(rotation) / 2.0;
    // An entity that already faces its way is not written, so what watches it sleeps on.
    if half != 0.0 {
        let turn = Quat::from_xyzw(0.0, det::sin(half) as Real, 0.0, det::cos(half) as Real);
        if let Some(local) = world.get_mut::<LocalTransform>(entity) {
            local.0.rotation = turn * rotation;
        }
    }
    Ok(())
}

/// The matrix of the parents of `entity`, the identity for a root.
fn parents(world: &World, entity: Entity) -> Mat4 {
    let links = Links::new(world);
    let mut matrix = Mat4::IDENTITY;
    let mut next = links.parent(entity);
    for _ in 0..MAX_DEPTH {
        let Some((parent, local)) = next.and_then(|p| Some((p, links.transform(p)?))) else {
            break;
        };
        matrix = local.0.matrix() * matrix;
        next = links.parent(parent);
    }
    matrix
}

/// A number of the engine, whatever its precision.
fn wide(n: impl Into<f64>) -> f64 {
    n.into()
}

/// The angle about the vertical of a front (-z) turned along `way`; `None` for a direction
/// straight up or down, or none.
fn yaw(way: Vec3) -> Option<f64> {
    let way = way.normalize_or_zero();
    (way.x * way.x + way.z * way.z > NO_WAY).then(|| det::atan2(wide(-way.x), wide(-way.z)))
}

/// The angle about the vertical `rotation` faces: of its front, or of its right side when it looks
/// straight up or down.
fn heading(rotation: Quat) -> f64 {
    yaw(rotation * Vec3::NEG_Z).unwrap_or_else(|| {
        let right = rotation * Vec3::X;
        det::atan2(wide(-right.z), wide(right.x))
    })
}

/// The same turn by the shorter way round.
fn shorter(angle: f64) -> f64 {
    use std::f64::consts::{PI, TAU};
    if angle > PI {
        angle - TAU
    } else if angle < -PI {
        angle + TAU
    } else {
        angle
    }
}

#[cfg(test)]
#[path = "script_entities_tests.rs"]
mod tests;

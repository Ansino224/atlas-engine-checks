//! Root motion in a project run (AN-7): the component [`RootMotion`] lets the animation of an
//! entity move and turn it. Every run knows it (the engine's component list of `atlas-scene`,
//! AN-8), so a project without Rust code uses it; only an entity that carries it is moved, and
//! without it an animator and a character behave as before, bit for bit.
//!
//! Each tick `anim.play` takes the motion of the root bone out of the pose of such an entity
//! (`atlas_anim::root_in_place`) and keeps it ([`Animations::root_motion`]); in the same tick
//! `physics.characters` gives it to the entity's `CharacterController` as the velocity it wants,
//! so walls, steps, slopes and pushes work as for a walk by input, and turns the entity by the
//! turn of the clip. While the animation moves the whole of the pose the `move` action does
//! not; under a cross-fade with a state that does not move it, the two share by the fade's
//! weight. Jumps and gravity stay the controller's.
//!
//! ```text
//! CharacterController: { .. },
//! Animator: { skeleton: "models/hero.glb", clip: "", graph: "anims/hero.atl", .. },
//! RootMotion: { states: "dodge, climb" }
//! ```

#[cfg(feature = "physics")]
use std::collections::BTreeMap;

use atlas_anim::errors::BAD_GRAPH;
use atlas_anim::{root_motion, Clip, CompiledGraph, GraphState, RootMotion as Moved};
use atlas_core::{err, AtlasError, Result};
#[cfg(feature = "physics")]
use atlas_ecs::{Entity, World};
#[cfg(feature = "physics")]
use atlas_math::Vec3;
#[cfg(feature = "physics")]
use atlas_scene::LocalTransform;

use crate::anim::Animator;
pub use atlas_scene::RootMotion;

/// Makes the states of `graph` that `names` lists (separated by commas; empty: every one) the
/// ones of `state` that move the entity. The error names the first that the graph does not
/// have; the others count. No list (`None`) chooses none.
pub(crate) fn choose(
    names: Option<&str>,
    graph: &CompiledGraph,
    state: &mut GraphState,
) -> Result<()> {
    let listed: Vec<&str> = names
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .collect();
    for index in 0..graph.state_count() {
        let name = graph.state_name(index).unwrap_or_default();
        state.drive_root(
            index,
            names.is_some() && (listed.is_empty() || listed.contains(&name)),
        );
    }
    match listed.iter().find(|n| graph.state_of(n).is_none()) {
        None => Ok(()),
        Some(name) => Err(unknown(name, graph)),
    }
}

fn unknown(name: &str, graph: &CompiledGraph) -> AtlasError {
    let known: Vec<&str> = (0..graph.state_count())
        .filter_map(|i| graph.state_name(i))
        .collect();
    let reason = format!("no state `{name}`; the states are: {}", known.join(", "));
    err!(BAD_GRAPH, path = "RootMotion.states", reason = reason)
}

/// The root motion of `clip` over the tick of `dt` seconds that took the time of `animator` to
/// `to`.
pub(crate) fn clip_motion(animator: &Animator, clip: &Clip, dt: f64, to: f64) -> Result<Moved> {
    if !animator.playing {
        return Ok(Moved {
            weight: 1.0,
            ..Moved::default()
        });
    }
    let duration = f64::from(clip.duration());
    if !(animator.looping && duration > 0.0) {
        let from = animator.time.clamp(0.0, duration);
        return root_motion(clip, from as f32, to as f32, 0);
    }
    // A time set past the end plays from where it falls in the loop.
    let from = animator.time.rem_euclid(duration);
    let cycles = ((from + animator.speed * dt - to) / duration).round();
    root_motion(clip, from as f32, to as f32, cycles as i64)
}

/// How the animation moved each entity that follows it at the last tick.
#[cfg(feature = "physics")]
pub(crate) fn motions(resources: &atlas_core::Resources) -> BTreeMap<Entity, Moved> {
    resources
        .get::<crate::Animations>()
        .map(crate::Animations::root_motions)
        .unwrap_or_default()
}

/// Turns each character of `moved` that follows its animation by the turn of `roots`, about its
/// own up.
#[cfg(feature = "physics")]
pub(crate) fn turn(world: &mut World, moved: &[(Entity, Vec3)], roots: &BTreeMap<Entity, Moved>) {
    for (entity, _) in moved {
        if let (Some(root), Some(local)) =
            (roots.get(entity), world.get_mut::<LocalTransform>(*entity))
        {
            local.0.rotation = (local.0.rotation * root.dt_rot).normalize();
        }
    }
}

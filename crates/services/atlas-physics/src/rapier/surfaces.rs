//! One-way colliders and surfaces that move (PH-14) on Rapier (tier 1, no fork): our own rule,
//! asked for each contact of a step in the hook that may change it, and for each hit of a query.
//!
//! **One-way.** A contact holds when the surface met leans at most `angle` from `direction` and
//! the body came from that side: the two do not part, and it is no deeper than [`SLOP`] and the
//! way they closed in the last step; or the contact held in that step already (so a body that
//! landed hard is held while it is pushed out, and one that entered from below never is). Rapier's
//! own `update_as_oneway_platform` is not used: it forgets its state for a shape of several boxes
//! (their manifolds are merged anew each step), and a body that left sideways while inside falls
//! through the next time.
//!
//! **A surface that moves** gives the contacts Rapier's tangent velocity; friction does the rest.
//!
//! The hook only reads the colliders, bodies and map it is given: Rapier may call it from
//! worker threads.

use std::collections::BTreeMap;

use atlas_math::{det, Real, Vec3};

use super::convert::{quat, vec3, vector};
use super::layers::Tag;
use super::rp;
use crate::ColliderDesc;
use rp::dynamics::{RigidBody, RigidBodyHandle};
use rp::geometry::{Collider, ColliderHandle};
use rp::pipeline::{ContactModificationContext, PhysicsWorld};

/// How deep (m) a body may be in a one-way collider beyond the way it came in the last step and
/// still count as on it.
const SLOP: Real = 0.01; // fixed: above the depth of a contact at rest, below what is seen
/// The mark in a manifold's user data of a one-way contact that held in the last step.
const HELD: u32 = 1; // fixed: the user data layout of this backend

/// What the surface of one collider does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Surface {
    /// The unit way out of the side that holds (collider frame) and the cosine of the angle.
    one_way: Option<(Vec3, Real)>,
    /// How it moves (m/s, collider frame).
    velocity: Vec3,
}

/// The surfaces by the raw parts of their collider's handle.
pub(super) type Surfaces = BTreeMap<(u32, u32), Surface>;

/// A surface in a saved state: its collider, its side and its velocity.
pub(super) type SurfaceRow = ((u32, u32), Option<([Real; 3], Real)>, [Real; 3]);

/// A `Real` of either precision as an `f64` (widening `f32` is exact).
fn wide<T: Into<f64>>(value: T) -> f64 {
    value.into()
}

impl Surface {
    /// The surface `desc` (already validated) asks for; `None` for a plain one and a sensor's.
    pub(super) fn of(desc: &ColliderDesc) -> Option<Self> {
        let plain = desc.one_way.is_none() && desc.surface_velocity == Vec3::ZERO;
        (!desc.sensor && !plain).then(|| Self {
            one_way: desc
                .one_way
                .map(|w| (w.direction.normalize(), det::cos(wide(w.angle)) as Real)),
            velocity: desc.surface_velocity,
        })
    }

    pub(super) fn row(&self, key: (u32, u32)) -> SurfaceRow {
        let side = self.one_way.map(|(way, cos)| (way.to_array(), cos));
        (key, side, self.velocity.to_array())
    }

    pub(super) fn from_row((key, side, velocity): SurfaceRow) -> ((u32, u32), Self) {
        let surface = Self {
            one_way: side.map(|(way, cos)| (Vec3::from_array(way), cos)),
            velocity: Vec3::from_array(velocity),
        };
        (key, surface)
    }
}

/// The surface of a collider, when it has one.
fn surface_of<'a>(
    surfaces: &'a Surfaces,
    handle: ColliderHandle,
    collider: &Collider,
) -> Option<&'a Surface> {
    Tag::of(collider)
        .surface
        .then(|| surfaces.get(&handle.into_raw_parts()))
        .flatten()
}

/// The side that holds of a one-way collider: its way out on the world's axes and the cosine.
fn side(surfaces: &Surfaces, handle: ColliderHandle, collider: &Collider) -> Option<(Vec3, Real)> {
    let (way, cos) = surface_of(surfaces, handle, collider)?.one_way?;
    Some((quat(collider.rotation()) * way, cos))
}

/// Whether a collider is one-way.
pub(super) fn is_one_way(surfaces: &Surfaces, handle: ColliderHandle, collider: &Collider) -> bool {
    side(surfaces, handle, collider).is_some()
}

/// How the surface of a collider moves over its body (m/s, world's axes).
pub(super) fn velocity(surfaces: &Surfaces, handle: ColliderHandle, collider: &Collider) -> Vec3 {
    surface_of(surfaces, handle, collider).map_or(Vec3::ZERO, |surface| {
        quat(collider.rotation()) * surface.velocity
    })
}

/// Whether a collider holds a probe whose nearest way out of it is `normal`, with `depth` (m) of
/// the probe inside at `point`: always, unless it is one-way and the probe is not on its side by
/// more than `margin` and the way it came towards the probe in the last step.
pub(super) fn holds(
    world: &PhysicsWorld,
    surfaces: &Surfaces,
    handle: ColliderHandle,
    normal: Vec3,
    point: Vec3,
    depth: Real,
    margin: Real,
) -> bool {
    let Some(collider) = world.colliders.get(handle) else {
        return true;
    };
    let Some((way, cos)) = side(surfaces, handle, collider) else {
        return true;
    };
    let body = collider.parent().and_then(|b| world.bodies.get(b));
    let towards = body.map_or(0.0, |b| {
        vec3(b.velocity_at_point(vector(point))).dot(way) * world.integration_parameters.dt
    });
    normal.dot(way) >= cos && depth <= margin + towards.max(0.0)
}

/// Lets the contacts of a one-way collider through when the body did not come from its side, and
/// gives the others the motion of the surfaces that move.
pub(super) fn apply(surfaces: &Surfaces, dt: Real, context: &mut ContactModificationContext<'_>) {
    if surfaces.is_empty() {
        return;
    }
    let (bodies, colliders) = (context.bodies, context.colliders);
    let (Some(one), Some(two)) = (
        colliders.get(context.collider1),
        colliders.get(context.collider2),
    ) else {
        return;
    };
    let sides = (
        side(surfaces, context.collider1, one),
        side(surfaces, context.collider2, two),
    );
    let moving =
        velocity(surfaces, context.collider1, one) - velocity(surfaces, context.collider2, two);
    let body = |handle: Option<RigidBodyHandle>| handle.and_then(|h| bodies.get(h));
    let (body_one, body_two) = (body(context.rigid_body1), body(context.rigid_body2));
    let Some(manifold) = context.rigid_mut() else {
        return;
    };
    // Out of the first collider.
    let normal = vec3(*manifold.normal);
    if sides != (None, None) {
        let faces = |side: Option<(Vec3, Real)>, out: Vec3| {
            side.is_none_or(|(way, cos)| out.dot(way) >= cos)
        };
        let carried = manifold
            .manifold
            .points
            .iter()
            .any(|p| p.data.impulse > 0.0);
        let held = *manifold.user_data == HELD || carried;
        let at = |body: Option<&RigidBody>, point| {
            body.map_or(Vec3::ZERO, |b| vec3(b.velocity_at_point(point)))
        };
        let entered = || {
            let (depth, closed) = manifold.solver_contacts.iter().fold(
                (0.0, Real::NEG_INFINITY),
                |(depth, closed): (Real, Real), c| {
                    let closing = at(body_one, c.anchor1) - at(body_two, c.anchor2);
                    (depth.max(-c.dist), closed.max(closing.dot(normal) * dt))
                },
            );
            closed >= 0.0 && depth <= SLOP + closed
        };
        let holds = faces(sides.0, normal) && faces(sides.1, -normal) && (held || entered());
        if !holds {
            manifold.solver_contacts.clear();
        }
        let touching = !manifold.solver_contacts.is_empty();
        *manifold.user_data = if touching { HELD } else { 0 };
    }
    if moving != Vec3::ZERO {
        let along = vector(moving - normal * moving.dot(normal));
        for contact in manifold.solver_contacts.iter_mut() {
            contact.tangent_velocity = along;
        }
    }
}

/// Keeps what touches a surface that moves awake: Rapier puts a body slower than 0.1 m/s to
/// sleep, and a slow conveyor would stop with it.
pub(super) fn keep_awake(world: &mut PhysicsWorld, surfaces: &Surfaces) {
    let mut drowsy: Vec<RigidBodyHandle> = Vec::new();
    for ((slot, generation), surface) in surfaces {
        if surface.velocity == Vec3::ZERO {
            continue;
        }
        let belt = ColliderHandle::from_raw_parts(*slot, *generation);
        for pair in world.narrow_phase.contact_pairs_with(belt) {
            if !pair.has_any_active_contact() {
                continue;
            }
            for collider in [pair.collider1, pair.collider2] {
                let parent = world.colliders.get(collider).and_then(Collider::parent);
                drowsy.extend(parent.filter(|handle| {
                    world.bodies.get(*handle).is_some_and(|body| {
                        let activation = body.activation();
                        body.is_dynamic()
                            && !activation.sleeping
                            && activation.time_since_can_sleep > 0.0
                    })
                }));
            }
        }
    }
    for handle in drowsy {
        if let Some(body) = world.bodies.get_mut(handle) {
            body.wake_up(true);
        }
    }
}

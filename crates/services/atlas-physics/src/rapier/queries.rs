//! Ray casts, shape casts and overlap queries on Rapier's broad phase.

use atlas_core::{err, Result};
use atlas_math::{Quat, Real, Vec3};

use super::convert::{body_handle, body_id, pose, shape, vec3, vector};
use super::layers::Tag;
use super::rp;
use super::surfaces::{self, Surfaces};
use crate::errors::INVALID_VALUE;
use crate::{BodyId, OneWayQuery, QueryFilter, RayHit, Shape, ShapeHit};
use rp::geometry::{Collider, ColliderHandle, Ray, SharedShape};
use rp::math::Pose;
use rp::parry::query::{contact, ShapeCastOptions};
use rp::pipeline::{PhysicsWorld, QueryPipeline};

/// Which colliders a query sees.
type Seen<'a> = dyn Fn(ColliderHandle, &Collider) -> bool + 'a;

/// The colliders on a layer of the filter (the layers are in the collider's tag), without those
/// in `passed` (one-way ones the query went through) and, when the filter ignores them, without
/// any one-way one.
fn seen<'a>(
    surfaces: &'a Surfaces,
    filter: QueryFilter,
    passed: &'a [ColliderHandle],
) -> impl Fn(ColliderHandle, &Collider) -> bool + 'a {
    move |handle, collider| {
        Tag::of(collider).layers & filter.mask != 0
            && !passed.contains(&handle)
            && !(filter.one_way == OneWayQuery::Ignored
                && surfaces::is_one_way(surfaces, handle, collider))
    }
}

fn pipeline<'a>(
    world: &'a PhysicsWorld,
    filter: QueryFilter,
    seen: &'a Seen<'a>,
) -> QueryPipeline<'a> {
    let mut rapier_filter = rp::pipeline::QueryFilter::default();
    if let Some(body) = filter.exclude {
        rapier_filter = rapier_filter.exclude_rigid_body(body_handle(body));
    }
    if !filter.sensors {
        rapier_filter = rapier_filter.exclude_sensors();
    }
    rapier_filter.predicate = Some(seen);
    world.query_pipeline_with_filter(rapier_filter)
}

fn owner(world: &PhysicsWorld, collider: ColliderHandle) -> Option<BodyId> {
    world.colliders.get(collider)?.parent().map(body_id)
}

/// The largest coordinate and size of a query. A shape query multiplies three lengths: past the
/// number range the solver answers with numbers that are not finite, or panics.
// fixed: the cube of 1e50 is far inside f64, the fourth power of 1e8 inside f32
const MAX_LENGTH: Real = if Real::MANTISSA_DIGITS > 24 {
    1e50_f64 as Real
} else {
    1e8
};

/// Whether every part of `v` is a number a query can work with (a NaN is not).
fn in_range(v: Vec3) -> bool {
    v.to_array().iter().all(|x| x.abs() <= MAX_LENGTH)
}

fn sweep(origin: Vec3, direction: Vec3, max_distance: Real) -> Result<Vec3> {
    if !in_range(origin) {
        return Err(err!(INVALID_VALUE, what = "query origin"));
    }
    if !in_range(direction) || direction.length_squared() == 0.0 {
        return Err(err!(INVALID_VALUE, what = "query direction"));
    }
    if max_distance.is_nan() || max_distance < 0.0 {
        return Err(err!(INVALID_VALUE, what = "query distance"));
    }
    Ok(direction.normalize())
}

/// The shape of a probe, checked with the rotation it is placed with.
fn placed(probe: &Shape, rotation: Quat) -> Result<SharedShape> {
    probe.validate()?;
    let built = shape(probe);
    let bounds = built.compute_local_aabb();
    if !(in_range(vec3(bounds.mins)) && in_range(vec3(bounds.maxs))) {
        return Err(err!(INVALID_VALUE, what = "query shape size"));
    }
    if rotation.is_finite() && rotation.is_normalized() {
        Ok(built)
    } else {
        Err(err!(INVALID_VALUE, what = "query rotation"))
    }
}

/// How the surface of a collider moves, on the world's axes.
fn surface_velocity(world: &PhysicsWorld, surfaces: &Surfaces, handle: ColliderHandle) -> Vec3 {
    world.colliders.get(handle).map_or(Vec3::ZERO, |collider| {
        surfaces::velocity(surfaces, handle, collider)
    })
}

pub(super) fn cast_ray(
    world: &PhysicsWorld,
    surfaces: &Surfaces,
    origin: Vec3,
    direction: Vec3,
    max_distance: Real,
    filter: QueryFilter,
) -> Result<Option<RayHit>> {
    let unit = sweep(origin, direction, max_distance)?;
    let ray = Ray::new(vector(origin), vector(unit));
    let mut passed = Vec::new();
    loop {
        let hit = pipeline(world, filter, &seen(surfaces, filter, &passed))
            .cast_ray_and_get_normal(&ray, max_distance, true);
        let Some((collider, hit)) = hit else {
            return Ok(None);
        };
        let distance = hit.time_of_impact;
        let (point, normal) = (origin + unit * distance, vec3(hit.normal));
        let held = match filter.one_way {
            OneWayQuery::Sided { margin } => {
                // A ray that starts inside is as deep as can be.
                let depth = if distance > 0.0 { 0.0 } else { Real::INFINITY };
                surfaces::holds(world, surfaces, collider, normal, point, depth, margin)
            }
            OneWayQuery::Solid | OneWayQuery::Ignored => true,
        };
        if held {
            return Ok(owner(world, collider).map(|body| RayHit {
                body,
                distance,
                point,
                normal,
                surface_velocity: surface_velocity(world, surfaces, collider),
            }));
        }
        passed.push(collider);
    }
}

/// Whether a one-way collider holds a probe that overlaps it at `at`.
fn holds_inside(
    world: &PhysicsWorld,
    surfaces: &Surfaces,
    handle: ColliderHandle,
    probe: &SharedShape,
    at: &Pose,
    margin: Real,
) -> bool {
    let Some(collider) = world.colliders.get(handle) else {
        return true;
    };
    let touch = contact(
        collider.position(),
        collider.shape(),
        at,
        probe.as_ref(),
        0.0,
    );
    // Two shapes that no longer overlap by the more exact test touch at their surfaces.
    touch.ok().flatten().is_none_or(|touch| {
        let (normal, point) = (vec3(touch.normal1), vec3(touch.point1));
        surfaces::holds(world, surfaces, handle, normal, point, -touch.dist, margin)
    })
}

#[expect(
    clippy::too_many_arguments,
    reason = "the arguments of the trait's cast, with the world and its surfaces"
)]
pub(super) fn cast_shape(
    world: &PhysicsWorld,
    surfaces: &Surfaces,
    probe: &Shape,
    position: Vec3,
    rotation: Quat,
    direction: Vec3,
    max_distance: Real,
    filter: QueryFilter,
) -> Result<Option<ShapeHit>> {
    let probe = placed(probe, rotation)?;
    let unit = sweep(position, direction, max_distance)?;
    let options = ShapeCastOptions {
        max_time_of_impact: max_distance,
        target_distance: 0.0,
        stop_at_penetration: true,
        compute_impact_geometry_on_penetration: true,
    };
    let at = pose(position, rotation);
    let mut passed = Vec::new();
    loop {
        let hit = pipeline(world, filter, &seen(surfaces, filter, &passed)).cast_shape(
            &at,
            vector(unit),
            probe.as_ref(),
            options,
        );
        let Some((collider, hit)) = hit else {
            return Ok(None);
        };
        let (point, normal) = (vec3(hit.witness1), vec3(hit.normal1));
        let held = match filter.one_way {
            OneWayQuery::Sided { margin } if hit.time_of_impact > 0.0 => {
                surfaces::holds(world, surfaces, collider, normal, point, 0.0, margin)
            }
            OneWayQuery::Sided { margin } => {
                holds_inside(world, surfaces, collider, &probe, &at, margin)
            }
            OneWayQuery::Solid | OneWayQuery::Ignored => true,
        };
        if held {
            return Ok(owner(world, collider).map(|body| ShapeHit {
                body,
                distance: hit.time_of_impact,
                point,
                normal,
                surface_velocity: surface_velocity(world, surfaces, collider),
            }));
        }
        passed.push(collider);
    }
}

pub(super) fn overlap(
    world: &PhysicsWorld,
    surfaces: &Surfaces,
    probe: &Shape,
    position: Vec3,
    rotation: Quat,
    filter: QueryFilter,
) -> Result<Vec<BodyId>> {
    let probe = placed(probe, rotation)?;
    if !in_range(position) {
        return Err(err!(INVALID_VALUE, what = "query origin"));
    }
    let at = pose(position, rotation);
    let held = |handle| match filter.one_way {
        OneWayQuery::Sided { margin } => holds_inside(world, surfaces, handle, &probe, &at, margin),
        OneWayQuery::Solid | OneWayQuery::Ignored => true,
    };
    let mut found: Vec<BodyId> = pipeline(world, filter, &seen(surfaces, filter, &[]))
        .intersect_shape(at, probe.as_ref())
        .filter(|(collider, _)| held(*collider))
        .filter_map(|(collider, _)| owner(world, collider))
        .collect();
    found.sort_unstable();
    found.dedup();
    Ok(found)
}

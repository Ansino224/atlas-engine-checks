//! Ray casts, shape casts and overlap queries on Rapier's broad phase.

use atlas_core::{err, Result};
use atlas_math::{Quat, Real, Vec3};

use super::convert::{body_handle, body_id, pose, shape, vec3, vector};
use super::layers::Tag;
use super::rp;
use crate::errors::INVALID_VALUE;
use crate::{BodyId, QueryFilter, RayHit, Shape, ShapeHit};
use rp::geometry::{Collider, ColliderHandle, Ray, SharedShape};
use rp::parry::query::ShapeCastOptions;
use rp::pipeline::{PhysicsWorld, QueryPipeline};

/// The colliders on a layer of `mask` (the layers are in the collider's tag).
type OnLayers = dyn Fn(ColliderHandle, &Collider) -> bool;

fn on_layers(mask: u32) -> impl Fn(ColliderHandle, &Collider) -> bool {
    move |_, collider| Tag::of(collider).layers & mask != 0
}

fn pipeline<'a>(
    world: &'a PhysicsWorld,
    filter: QueryFilter,
    layers: &'a OnLayers,
) -> QueryPipeline<'a> {
    let mut rapier_filter = rp::pipeline::QueryFilter::default();
    if let Some(body) = filter.exclude {
        rapier_filter = rapier_filter.exclude_rigid_body(body_handle(body));
    }
    if !filter.sensors {
        rapier_filter = rapier_filter.exclude_sensors();
    }
    rapier_filter.predicate = Some(layers);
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

pub(super) fn cast_ray(
    world: &PhysicsWorld,
    origin: Vec3,
    direction: Vec3,
    max_distance: Real,
    filter: QueryFilter,
) -> Result<Option<RayHit>> {
    let unit = sweep(origin, direction, max_distance)?;
    let ray = Ray::new(vector(origin), vector(unit));
    let hit = pipeline(world, filter, &on_layers(filter.mask)).cast_ray_and_get_normal(
        &ray,
        max_distance,
        true,
    );
    Ok(hit.and_then(|(collider, intersection)| {
        Some(RayHit {
            body: owner(world, collider)?,
            distance: intersection.time_of_impact,
            point: origin + unit * intersection.time_of_impact,
            normal: vec3(intersection.normal),
        })
    }))
}

pub(super) fn cast_shape(
    world: &PhysicsWorld,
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
    let hit = pipeline(world, filter, &on_layers(filter.mask)).cast_shape(
        &pose(position, rotation),
        vector(unit),
        probe.as_ref(),
        options,
    );
    Ok(hit.and_then(|(collider, hit)| {
        Some(ShapeHit {
            body: owner(world, collider)?,
            distance: hit.time_of_impact,
            point: vec3(hit.witness1),
            normal: vec3(hit.normal1),
        })
    }))
}

pub(super) fn overlap(
    world: &PhysicsWorld,
    probe: &Shape,
    position: Vec3,
    rotation: Quat,
    filter: QueryFilter,
) -> Result<Vec<BodyId>> {
    let probe = placed(probe, rotation)?;
    if !in_range(position) {
        return Err(err!(INVALID_VALUE, what = "query origin"));
    }
    let mut found: Vec<BodyId> = pipeline(world, filter, &on_layers(filter.mask))
        .intersect_shape(pose(position, rotation), probe.as_ref())
        .filter_map(|(collider, _)| owner(world, collider))
        .collect();
    found.sort_unstable();
    found.dedup();
    Ok(found)
}

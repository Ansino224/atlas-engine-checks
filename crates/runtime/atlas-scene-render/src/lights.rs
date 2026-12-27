//! The scene's `Light` components as the point and spot lights of `atlas-render`, one path for
//! the Studio viewport and the runtime: [`entity_light`] reads one entity's component at its
//! world matrix (the position is the matrix's translation, a spot points along the matrix's
//! `-Z`), [`light`] converts a component value, and [`apply_lights`] sets them on a renderer.

use atlas_core::{err, AtlasError, Result};
use atlas_math::{Mat4, Vec3};
use atlas_reflect::{Reflect, Value};
use atlas_render::{LightKind, LocalLight, Renderer};
use atlas_scene::Light;

use crate::errors::BAD_LIGHT;
use crate::items::field;

/// The name of the component in a scene document.
pub const LIGHT: &str = "Light"; // fixed: the reflected name of `atlas_scene::Light`

fn bad(entity: &str, field: &str, reason: &str) -> AtlasError {
    err!(BAD_LIGHT, entity = entity, field = field, reason = reason)
}

/// The light of component `l` of `entity` placed by `world`.
///
/// # Errors
/// `ATL-DRAW-0004` naming the entity and the field: an unknown kind, a colour that is not three
/// numbers of 0 or more, a negative or non-finite intensity, a range that is not above 0, or
/// spot angles outside `0 <= inner <= outer < 90` degrees.
pub fn light(entity: &str, l: &Light, world: &Mat4) -> Result<LocalLight> {
    let kind = match l.kind.as_str() {
        "point" => LightKind::Point,
        "spot" => {
            let (inner, outer) = (l.inner_angle, l.outer_angle);
            if !(inner.is_finite() && (0.0..90.0).contains(&inner)) {
                return Err(bad(
                    entity,
                    "inner_angle",
                    "it must be from 0 to below 90 degrees",
                ));
            }
            if !(outer.is_finite() && (inner..90.0).contains(&outer)) {
                return Err(bad(
                    entity,
                    "outer_angle",
                    "it must be from inner_angle to below 90 degrees",
                ));
            }
            LightKind::Spot {
                inner: inner.to_radians(),
                outer: outer.to_radians(),
            }
        }
        _ => return Err(bad(entity, "kind", "the kind is point or spot")),
    };
    if l.color.len() != 3 || !l.color.iter().all(|v| v.is_finite() && *v >= 0.0) {
        return Err(bad(
            entity,
            "color",
            "a colour is three numbers of 0 or more",
        ));
    }
    if !(l.intensity.is_finite() && l.intensity >= 0.0) {
        return Err(bad(entity, "intensity", "it must be a number of 0 or more"));
    }
    if !(l.range.is_finite() && l.range > 0.0) {
        return Err(bad(entity, "range", "it must be a number above 0"));
    }
    Ok(LocalLight {
        kind,
        position: world.transform_point3(Vec3::ZERO),
        direction: world
            .transform_vector3(Vec3::NEG_Z)
            .normalize_or(Vec3::NEG_Z),
        color: [l.color[0], l.color[1], l.color[2]],
        intensity: l.intensity,
        range: l.range,
    })
}

/// The light of the entity `entity` with the component `fields` at `world`: `None` when it has
/// no `Light`. A field left out keeps its default value.
///
/// # Errors
/// `ATL-DRAW-0004` if the value does not fit the component or a value is out of range.
pub fn entity_light(
    entity: &str,
    fields: &[(String, Value)],
    world: &Mat4,
) -> Option<Result<LocalLight>> {
    let value = field(fields, LIGHT)?;
    let mut component = Light::default();
    if let Err(e) = component.apply(value) {
        return Some(Err(bad(entity, LIGHT, &e.to_string())));
    }
    Some(light(entity, &component, world))
}

/// Sets `lights` on `renderer` (an empty list restores the engine default: no point or spot
/// light).
pub fn apply_lights(renderer: &mut Renderer, lights: &[LocalLight]) {
    renderer.set_lights(lights.to_vec());
}

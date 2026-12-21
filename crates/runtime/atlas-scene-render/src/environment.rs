//! The scene's `Environment` as renderer settings, one path for the Studio viewport and the
//! runtime: [`scene_environment`] finds the component in a scene's entities, [`shading`] turns it
//! into the light, scene lighting and grade of `atlas-render`, and [`apply`] sets them on a
//! renderer. The sun of a scene's `Environment` casts one shadow (render-core V1-7, with the
//! default [`SunShadow`] settings). A scene without one draws with the engine defaults (no sky,
//! constant ambient, no tone curve, no shadow), bit for bit as before LK-0; the Studio shows the default look as a preview
//! instead, until the scene has its own.

use atlas_core::{err, AtlasError, Result};
use atlas_math::{Real, Vec3};
use atlas_reflect::{Reflect, Value};
use atlas_render::{Exposure, Grade, Light, Renderer, SceneLighting, SunShadow, ToneMap};
use atlas_scene::Environment;

use crate::errors::BAD_ENVIRONMENT;

/// The name of the component in a scene document.
pub const ENVIRONMENT: &str = "Environment"; // fixed: the reflected name of `atlas_scene::Environment`

/// What a renderer draws a scene's environment with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shading {
    /// The sun's direction of travel and the hemisphere ambient strength.
    pub light: Light,
    /// Sky, ambient colours, sun colour and fog.
    pub lighting: SceneLighting,
    /// Exposure and tone curve.
    pub grade: Grade,
    /// The sun's shadow.
    pub shadow: Option<SunShadow>,
}

fn bad(entity: &str, field: &str, reason: &str) -> AtlasError {
    err!(
        BAD_ENVIRONMENT,
        entity = entity,
        field = field,
        reason = reason
    )
}

fn tone_curve(name: &str) -> Option<ToneMap> {
    Some(match name {
        "none" => ToneMap::None,
        "reinhard" => ToneMap::Reinhard,
        "aces" => ToneMap::Aces,
        "neutral" => ToneMap::Neutral,
        // With its look: the base curve alone washes every colour out (audit SA-9).
        "agx" => ToneMap::AgxPunchy,
        _ => return None,
    })
}

fn exposure(name: &str) -> Option<Exposure> {
    Some(match name {
        "sunlight" => Exposure::Sunlight,
        "overcast" => Exposure::Overcast,
        "blender" => Exposure::Blender,
        "indoor" => Exposure::Indoor,
        _ => return None,
    })
}

/// The first three values of `c`, missing ones 0.
fn rgb(c: &[f32]) -> [f32; 3] {
    [0, 1, 2].map(|i| c.get(i).copied().unwrap_or(0.0))
}

/// Every value of `e` that the conversion would have to repair, as the first bad field.
fn check(entity: &str, e: &Environment) -> Result<()> {
    let colours = [
        ("sky_zenith", &e.sky_zenith),
        ("sky_horizon", &e.sky_horizon),
        ("sky_ground", &e.sky_ground),
        ("sun_color", &e.sun_color),
        ("ground_color", &e.ground_color),
    ];
    for (field, c) in colours {
        if c.len() != 3 || !c.iter().all(|v| v.is_finite() && *v >= 0.0) {
            return Err(bad(entity, field, "a colour is three numbers of 0 or more"));
        }
    }
    let at_least_zero = [
        ("ambient", e.ambient),
        ("sun_intensity", e.sun_intensity),
        ("fog_start", e.fog_start),
        ("fog_end", e.fog_end),
        ("ground_bounce", e.ground_bounce),
        ("sky_haze", e.sky_haze),
        ("ambient_shape", e.ambient_shape),
        ("horizon_haze", e.horizon_haze),
        ("sun_size", e.sun_size),
        ("sun_halo", e.sun_halo),
        ("white_lift", e.white_lift),
    ];
    for (field, v) in at_least_zero {
        if !(v.is_finite() && v >= 0.0) {
            return Err(bad(entity, field, "it must be a number of 0 or more"));
        }
    }
    for (field, v) in [
        ("sun_altitude", e.sun_altitude),
        ("sun_azimuth", e.sun_azimuth),
        ("exposure_offset", e.exposure_offset),
    ] {
        if !v.is_finite() {
            return Err(bad(entity, field, "it must be a finite number"));
        }
    }
    if exposure(&e.exposure).is_none() {
        return Err(bad(entity, "exposure", "unknown exposure preset"));
    }
    if tone_curve(&e.tone_curve).is_none() {
        return Err(bad(entity, "tone_curve", "unknown tone curve"));
    }
    Ok(())
}

/// The conversion itself; a value [`check`] refuses is repaired (a missing colour channel is 0,
/// an unknown name is the default).
fn convert(e: &Environment) -> Shading {
    let altitude = Real::from(e.sun_altitude).to_radians();
    let azimuth = Real::from(e.sun_azimuth).to_radians();
    // Towards the sun: the azimuth turns from -Z (ahead of the default view) towards +X.
    let to_sun = Vec3::new(
        altitude.cos() * azimuth.sin(),
        altitude.sin(),
        -altitude.cos() * azimuth.cos(),
    );
    Shading {
        light: Light {
            direction: -to_sun,
            ambient: e.ambient,
        },
        lighting: SceneLighting {
            zenith: rgb(&e.sky_zenith),
            horizon: rgb(&e.sky_horizon),
            ground: rgb(&e.sky_ground),
            sun_color: rgb(&e.sun_color),
            sun_intensity: e.sun_intensity,
            fog_start: e.fog_start,
            fog_end: e.fog_end,
            ground_color: rgb(&e.ground_color),
            ground_bounce: e.ground_bounce,
            haze: e.sky_haze,
            ambient_shape: e.ambient_shape,
            horizon_haze: e.horizon_haze,
            sun_size: e.sun_size,
            sun_halo: e.sun_halo,
            sky: true,
        },
        grade: Grade {
            tone_map: tone_curve(&e.tone_curve).unwrap_or(ToneMap::AgxPunchy),
            exposure_ev: exposure(&e.exposure).unwrap_or_default().compensation()
                + e.exposure_offset,
            white_lift: e.white_lift,
        },
        shadow: Some(SunShadow::default()),
    }
}

/// The renderer settings of `environment`.
///
/// # Errors
/// `ATL-DRAW-0003` naming `entity` and the field, for a colour that is not three numbers of 0 or
/// more, a negative or non-finite amount, or an unknown exposure or tone curve name.
pub fn shading(entity: &str, environment: &Environment) -> Result<Shading> {
    check(entity, environment)?;
    Ok(convert(environment))
}

/// The settings of the default look (the Studio's preview).
#[must_use]
pub fn default_shading() -> Shading {
    convert(&Environment::default())
}

/// The `Environment` of the entity with the smallest id among those that have one, read over
/// the default look (a field left out keeps its default value), with that id. The smallest id,
/// not the first row, so a host that lists entities in file order and one that lists them by id
/// agree.
///
/// # Errors
/// `ATL-DRAW-0003` if the value does not fit the component.
pub fn scene_environment<'a>(
    entities: impl IntoIterator<Item = (&'a str, &'a [(String, Value)])>,
) -> Result<Option<(String, Environment)>> {
    let found = entities
        .into_iter()
        .filter_map(|(id, fields)| {
            let value = fields.iter().find(|(k, _)| k == ENVIRONMENT)?;
            Some((id, &value.1))
        })
        .min_by(|a, b| a.0.cmp(b.0));
    let Some((id, value)) = found else {
        return Ok(None);
    };
    let mut environment = Environment::default();
    environment
        .apply(value)
        .map_err(|e| bad(id, ENVIRONMENT, &e.to_string()))?;
    Ok(Some((id.to_owned(), environment)))
}

/// The settings of the `Environment` of a scene document as read (its `entities` list), for a
/// host that has the document value rather than rows (the runtime); `None` when the scene has
/// none.
///
/// # Errors
/// `ATL-DRAW-0003` for an `Environment` that does not fit.
pub fn scene_shading(scene: &Value) -> Result<Option<Shading>> {
    let Some(Value::List(entities)) = scene.field("entities") else {
        return Ok(None);
    };
    let rows = entities.iter().filter_map(|e| match (e, e.field("id")) {
        (Value::Struct(fields), Some(Value::Str(id))) => Some((id.as_str(), fields.as_slice())),
        _ => None,
    });
    match scene_environment(rows)? {
        Some((id, found)) => shading(&id, &found).map(Some),
        None => Ok(None),
    }
}

/// Sets the scene lighting, grade and sun shadow of `shading` on `renderer`; `None` restores
/// the engine defaults (no scene lighting, no curve, 0 EV, no shadow).
pub fn apply(renderer: &mut Renderer, shading: Option<&Shading>) {
    renderer.set_lighting(shading.map(|s| s.lighting));
    renderer.set_grade(shading.map_or_else(Grade::default, |s| s.grade));
    renderer.set_sun_shadow(shading.and_then(|s| s.shadow));
}

//! Point and spot lights (slice LG-1 of shadows-and-global-lighting, the unclustered T0 list):
//! up to [`MAX_LIGHTS`] per frame in the globals uniform, added by the lit shader on top of the
//! sun and the ambient. A clustered or tiled list is later (LG-4).
//!
//! Units. The intensity of a light is its luminous intensity in candela, so at `d` metres it
//! gives `intensity / d^2` lux. The shader's unit of light is the sun of intensity 1 of the
//! scene lighting, calibrated at the sunlight exposure (EV100 15, [`crate::Exposure`]); it is
//! taken as [`LUX_PER_UNIT`] lux, a clear-day sun. A 1000 cd lamp 2 m away is therefore 250 lux,
//! dim under the sunlight exposure and bright under the indoor one (8 stops more), as a camera
//! would see it.
//!
//! The falloff is the inverse square times a window that reaches 0 exactly at the range
//! (`(1 - (d / range)^4)^2`, clamped), and a spot is limited by its cone: full inside the inner
//! angle, 0 outside the outer one, a squared linear ramp between. The functions here are the CPU
//! reference of the shader's code (`shader.wgsl`), in the same order of operations.

use atlas_core::{err, AtlasError};
use atlas_math::{Real, ToGpu, Vec3};

use crate::errors::TOO_MANY_LIGHTS;

/// Most point and spot lights drawn in one frame.
pub const MAX_LIGHTS: usize = 8; // fixed: the T0 list of shadows-and-global-lighting section 4.2

/// Lux per unit of light in the shader: a sun of intensity 1 (a clear day) is 100 000 lux.
pub const LUX_PER_UNIT: f32 = 100_000.0; // fixed: the calibration of the sunlight exposure (clear-day sun, unverified as a citation)

/// The shape of a light's influence.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LightKind {
    /// Light in every direction from a point.
    Point,
    /// Light in a cone along the light's direction.
    Spot {
        /// Half angle of the full-strength cone, radians.
        inner: f32,
        /// Half angle where the light ends, radians (at least `inner`, below a right angle).
        outer: f32,
    },
}

/// A point or spot light, world space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LocalLight {
    /// Its shape.
    pub kind: LightKind,
    /// World position (`f64`; made camera-relative before reaching the GPU).
    pub position: Vec3,
    /// Direction a spot points (need not be normalised; unused by a point light).
    pub direction: Vec3,
    /// Linear colour.
    pub color: [f32; 3],
    /// Luminous intensity, candela.
    pub intensity: f32,
    /// Distance, metres, where the light ends.
    pub range: f32,
}

impl LocalLight {
    /// Whether every value is usable: finite, a non-negative intensity and colour, a positive
    /// range and, for a spot, `0 <= inner <= outer < pi / 2`. The renderer skips other lights.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        let cone = match self.kind {
            LightKind::Point => true,
            LightKind::Spot { inner, outer } => {
                (0.0..=outer).contains(&inner) && outer < std::f32::consts::FRAC_PI_2
            }
        };
        self.position.is_finite()
            && self.direction.is_finite()
            && self.color.iter().all(|c| c.is_finite() && *c >= 0.0)
            && self.intensity.is_finite()
            && self.intensity >= 0.0
            && self.range.is_finite()
            && self.range > 0.0
            && cone
    }
}

/// The window of the falloff at `distance` from a light of `range`: 1 at the light, 0 from the
/// range on, `(1 - (d / range)^4)^2` between.
#[must_use]
pub fn range_window(distance: f32, range: f32) -> f32 {
    let r = distance / range;
    let r2 = r * r;
    let w = (1.0 - r2 * r2).clamp(0.0, 1.0);
    w * w
}

/// How much of a spot reaches a direction whose angle to the spot's axis has the cosine
/// `cos_angle`: 1 inside the inner cone, 0 outside the outer one, a squared ramp between.
#[must_use]
pub fn spot_cone(cos_angle: f32, cos_inner: f32, cos_outer: f32) -> f32 {
    let t = ((cos_angle - cos_outer) / (cos_inner - cos_outer).max(1.0e-4)).clamp(0.0, 1.0);
    t * t
}

/// The light `light` adds to a surface at `point` facing `normal` (unit), in shader units before
/// the surface colour and the exposure: colour times intensity over [`LUX_PER_UNIT`], times the
/// inverse square, the window, the cone and the cosine of the incidence.
#[must_use]
pub fn irradiance(light: &LocalLight, point: Vec3, normal: Vec3) -> [f32; 3] {
    let to = (light.position - point).to_gpu();
    let d2 = to.length_squared();
    let d = d2.sqrt();
    let l = to / d.max(1.0e-6);
    let attenuation = range_window(d, light.range) / d2.max(1.0e-4);
    let cone = match light.kind {
        LightKind::Point => 1.0,
        LightKind::Spot { inner, outer } => {
            let axis = light.direction.normalize_or_zero().to_gpu();
            spot_cone((-l).dot(axis), inner.cos(), outer.cos())
        }
    };
    let facing = normal.to_gpu().dot(l).max(0.0);
    let scale = light.intensity / LUX_PER_UNIT * attenuation * cone * facing;
    light.color.map(|c| c * scale)
}

/// How strongly a light matters to a view from `camera`: its intensity over one plus the square
/// of the distance from the camera to the edge of its range (inside the range, its intensity).
fn score(light: &LocalLight, camera: Vec3) -> Real {
    let gap = ((light.position - camera).length() - Real::from(light.range)).max(0.0);
    Real::from(light.intensity) / (1.0 + gap * gap)
}

/// The lights a frame draws: the valid ones, and when there are more than [`MAX_LIGHTS`], the
/// ones that matter most to the camera (see the module page), ties kept in input order, with
/// `ATL-RENDER-0013` (a warning) naming how many were left out.
#[must_use]
pub fn select_lights(lights: &[LocalLight], camera: Vec3) -> (Vec<LocalLight>, Option<AtlasError>) {
    let valid: Vec<LocalLight> = lights
        .iter()
        .copied()
        .filter(LocalLight::is_valid)
        .collect();
    if valid.len() <= MAX_LIGHTS {
        return (valid, None);
    }
    let mut ranked: Vec<(usize, Real)> = valid
        .iter()
        .enumerate()
        .map(|(i, l)| (i, score(l, camera)))
        .collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    let mut kept: Vec<usize> = ranked.iter().take(MAX_LIGHTS).map(|(i, _)| *i).collect();
    kept.sort_unstable();
    let warning = err!(
        TOO_MANY_LIGHTS,
        count = valid.len(),
        cap = MAX_LIGHTS,
        dropped = valid.len() - MAX_LIGHTS
    );
    (kept.into_iter().map(|i| valid[i]).collect(), Some(warning))
}

/// Floats of the light list in the globals: a header (the count) and [`MAX_LIGHTS`] slots of
/// four `vec4`.
pub(crate) const LIGHT_FLOATS: usize = 4 + MAX_LIGHTS * 16; // fixed: GPU uniform layout

/// The light list as the shader reads it: the count, then per light the camera-relative
/// position and range, the colour times intensity in shader units and the kind (1 for a spot),
/// the unit axis and the cosine of the outer angle, the cosine of the inner angle.
pub(crate) fn light_floats(lights: &[LocalLight], camera: Vec3) -> Vec<f32> {
    let mut data = vec![0.0; LIGHT_FLOATS];
    let count = lights.len().min(MAX_LIGHTS);
    data[0] = f32::from(u8::try_from(count).unwrap_or(0));
    for (slot, light) in lights.iter().take(MAX_LIGHTS).enumerate() {
        let at = 4 + slot * 16;
        let relative = (light.position - camera).to_gpu();
        let axis = light.direction.normalize_or_zero().to_gpu();
        let (spot, cos_inner, cos_outer) = match light.kind {
            LightKind::Point => (0.0, 1.0, 0.0),
            LightKind::Spot { inner, outer } => (1.0, inner.cos(), outer.cos()),
        };
        let scale = light.intensity / LUX_PER_UNIT;
        let c = light.color.map(|v| v * scale);
        data[at..at + 16].copy_from_slice(&[
            relative.x,
            relative.y,
            relative.z,
            light.range,
            c[0],
            c[1],
            c[2],
            spot,
            axis.x,
            axis.y,
            axis.z,
            cos_outer,
            cos_inner,
            0.0,
            0.0,
            0.0,
        ]);
    }
    data
}

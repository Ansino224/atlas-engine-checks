//! The light of a scene beyond the one directional light: a gradient sky behind everything with
//! the sun's disc and halo, the ground below the horizon (a level plane at height 0 of the
//! ground's colour), ambient light from the gradient, the ground and the sun's haze, a coloured sun
//! and uniform distance fog in the horizon's colour. Off by default ([`crate::Renderer::set_lighting`] with `None`): the
//! renderer then draws exactly what it drew before (post-processing principle 4).
//!
//! The functions here are the CPU reference of the shader's code (`shader.wgsl` and `sky.wgsl`),
//! so the tests can compare what the GPU drew with what the formula says.

use atlas_math::{Real, ToGpu};

use crate::lights::{light_floats, LIGHT_FLOATS};
use crate::shadow::SHADOW_FLOATS;
use crate::tonemap::{exposure_scale, Grade};
use crate::{Camera, Light, LocalLight};

/// Sky, ambient, sun and fog of a scene, in linear colour. With it set, the lit shader uses the
/// [`Light`] passed to a render as the sun's direction (`direction`) and the strength of the
/// hemisphere ambient (`ambient`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneLighting {
    /// The sky straight up.
    pub zenith: [f32; 3],
    /// The sky at eye level; also the colour of the fog.
    pub horizon: [f32; 3],
    /// The ambient light from below that no sun gives.
    pub ground: [f32; 3],
    /// The colour of the sun.
    pub sun_color: [f32; 3],
    /// The sun's intensity (1 is a clear day at the sunlight exposure).
    pub sun_intensity: f32,
    /// The distance, metres, where the fog starts.
    pub fog_start: f32,
    /// The distance, metres, where the fog hides everything; at or below `fog_start` there is no
    /// fog.
    pub fog_end: f32,
    /// The colour of the ground drawn below the horizon ([`SceneLighting::lit_ground`]).
    pub ground_color: [f32; 3],
    /// How much of the sunlight on that ground lights the surfaces that face it.
    pub ground_bounce: f32,
    /// The light the haze scatters, as a share of the sun's light on level ground.
    pub haze: f32,
    /// How much brighter the ambient light is on the side of a low sun, and dimmer on the other.
    pub ambient_shape: f32,
    /// How far below the horizon the ground goes into the haze, degrees.
    pub horizon_haze: f32,
    /// The width of the sun's disc, degrees; 0 draws none.
    pub sun_size: f32,
    /// How strong the glow round the sun is ([`SceneLighting::halo`]).
    pub sun_halo: f32,
    /// Whether the sky and the ground are drawn behind everything; without them the colour the
    /// frame is cleared with stays (the light and the fog are the same).
    pub sky: bool,
}

impl Default for SceneLighting {
    /// Every light off, with the sky drawn (black): a base for the fields a caller sets.
    fn default() -> Self {
        Self {
            zenith: [0.0; 3],
            horizon: [0.0; 3],
            ground: [0.0; 3],
            sun_color: [0.0; 3],
            sun_intensity: 0.0,
            fog_start: 0.0,
            fog_end: 0.0,
            ground_color: [0.0; 3],
            ground_bounce: 0.0,
            haze: 0.0,
            ambient_shape: 0.0,
            horizon_haze: 0.0,
            sun_size: 0.0,
            sun_halo: 0.0,
            sky: true,
        }
    }
}

impl SceneLighting {
    /// The sun's light on level ground: its colour by its intensity and the sine of its altitude.
    fn sun_on_ground(&self, to_sun: [f32; 3]) -> [f32; 3] {
        let amount = self.sun_intensity * to_sun[1].max(0.0);
        self.sun_color.map(|c| c * amount)
    }

    /// The ambient light from below: what the scene says, and the share of the sunlight on the
    /// ground that comes back up.
    fn light_below(&self, to_sun: [f32; 3]) -> [f32; 3] {
        let sun = self.sun_on_ground(to_sun);
        [0, 1, 2].map(|i| self.ground[i] + self.ground_bounce * self.ground_color[i] * sun[i])
    }

    /// The ground drawn below the horizon: a level floor of the ground's colour in the sun and an
    /// ambient of strength `ambient`, with nothing on it.
    #[must_use]
    pub fn lit_ground(&self, to_sun: [f32; 3], ambient: f32) -> [f32; 3] {
        let (sky, sun) = (
            hemisphere([0.0, 1.0, 0.0], to_sun, self),
            self.sun_on_ground(to_sun),
        );
        [0, 1, 2].map(|i| self.ground_color[i] * (sky[i] * ambient + sun[i]))
    }

    /// The sun's glow in a direction `cos_angle` (the cosine of the angle) off it: a narrow lobe
    /// and a wide one, gone as the sun sinks below the horizon.
    #[must_use]
    pub fn halo(&self, cos_angle: f32, to_sun: [f32; 3]) -> [f32; 3] {
        let lobes = NARROW.1 * (NARROW.0 * (cos_angle - 1.0)).exp()
            + (1.0 - NARROW.1) * (WIDE * (cos_angle - 1.0)).exp();
        let amount = self.sun_intensity * self.halo_strength(to_sun) * lobes;
        self.sun_color.map(|c| c * amount)
    }

    /// [`SceneLighting::sun_halo`], faded out over the six degrees below the horizon.
    fn halo_strength(&self, to_sun: [f32; 3]) -> f32 {
        self.sun_halo * above_horizon(to_sun)
    }
}

/// The halo's narrow lobe: how fast it falls with the angle (half of it is gone 13 degrees off the
/// sun) and its share of the whole.
const NARROW: (f32, f32) = (28.0, 0.7); // fixed: a soft glow round the disc; same constants in shader.wgsl
/// How fast the halo's wide lobe falls: the brighter side of the sky.
const WIDE: f32 = 4.0; // fixed: an eighth is left 60 degrees off; same constant in shader.wgsl
/// How much the ambient light leans to the sun's side: [`SceneLighting::ambient_shape`], faded out
/// as the sun sinks below the horizon, over how far the sun is from overhead, so a sun lower than
/// 53 degrees leans it whole and an overhead one not at all.
fn shape_strength(to_sun: [f32; 3], lighting: &SceneLighting) -> f32 {
    let across = (to_sun[0] * to_sun[0] + to_sun[2] * to_sun[2]).sqrt();
    lighting.ambient_shape * above_horizon(to_sun) / across.max(WHOLE_LEAN)
}

/// The cosine of the sun's altitude from which the ambient leans whole.
const WHOLE_LEAN: f32 = 0.6; // fixed: 53 degrees, so a high sun still shapes

/// 1 for a sun over the horizon, falling to 0 at six degrees under it.
fn above_horizon(to_sun: [f32; 3]) -> f32 {
    (1.0 + 10.0 * to_sun[1]).clamp(0.0, 1.0)
}

/// The haze's light on level ground: a share of the sun's.
fn haze_share(to_sun: [f32; 3], lighting: &SceneLighting) -> f32 {
    lighting.haze * to_sun[1].max(0.0)
}

/// The ambient light on a surface of unit normal `normal` with the sun towards `to_sun`: what
/// the whole gradient of [`sky_color`] sends to it (its irradiance over pi) with the ground's half
/// ([`SceneLighting::ground`] and the bounce), plus the sun's light scattered by the haze over the
/// upper half of the sky, all of it brighter on the sun's side ([`SceneLighting::ambient_shape`]:
/// level surfaces keep theirs and a ring of walls its mean). The irradiance is
/// the cosine convolution of the gradient's Legendre series to the second order (Ramamoorthi and
/// Hanrahan 2001), which holds to about one percent; the three weights below are that integral in
/// closed form and add up to 1.
#[must_use]
pub fn hemisphere(normal: [f32; 3], to_sun: [f32; 3], lighting: &SceneLighting) -> [f32; 3] {
    let [zenith, horizon, ground] = ambient_weights(normal[1]);
    let below = lighting.light_below(to_sun);
    let haze = haze_share(to_sun, lighting) * (0.5 + 0.5 * normal[1]);
    let side = normal[0] * to_sun[0] + normal[2] * to_sun[2];
    let shape = 1.0 + shape_strength(to_sun, lighting) * side;
    [0, 1, 2].map(|i| {
        (lighting.zenith[i] * zenith
            + lighting.horizon[i] * horizon
            + below[i] * ground
            + lighting.sun_color[i] * lighting.sun_intensity * haze)
            * shape
    })
}

/// How much of the zenith, the horizon and the ground colour reaches a normal of vertical
/// component `up`.
fn ambient_weights(up: f32) -> [f32; 3] {
    let p2 = 1.5 * up * up - 0.5;
    let zenith = 0.333_333_34 + 0.416_666_66 * up + 0.072_916_66 * p2;
    let ground = 0.4375 - 0.489_583_34 * up + 0.037_841_8 * p2;
    [zenith, 1.0 - zenith - ground, ground]
}

/// The sky gradient in a direction whose vertical component is `up` (`-1..=1`) over the colour
/// `ground`: the horizon colour at eye level, easing to the zenith colour above and quickly to the
/// ground below. It is what the ambient sums and what a surface mirrors.
#[must_use]
pub fn sky_color(up: f32, ground: [f32; 3], lighting: &SceneLighting) -> [f32; 3] {
    if up >= 0.0 {
        mix(lighting.horizon, lighting.zenith, up * (2.0 - up))
    } else {
        mix(lighting.horizon, ground, (-up * GROUND_FADE).min(1.0))
    }
}

/// How much of the air's colour covers a point `distance` metres away in a direction whose vertical
/// component is `up`: the fog at that distance, and over the rest of it the haze of the horizon, a
/// low band round eye level that far things stand in, so the ground has no edge against the sky.
#[must_use]
pub fn air_cover(up: f32, distance: f32, lighting: &SceneLighting) -> f32 {
    let fog = fog_factor(distance, lighting.fog_start, lighting.fog_end);
    fog + (1.0 - fog) * (FAR * fog).min(1.0) * (-up.abs() * haze_rate(lighting)).exp()
}

/// How much of it covers the ground drawn in a direction whose vertical component is `up` (below 0),
/// seen from `height` metres over it: [`air_cover`] where the ray meets the ground, and the
/// horizon's haze alone without fog.
#[must_use]
pub fn ground_haze(up: f32, height: f32, lighting: &SceneLighting) -> f32 {
    if lighting.fog_end <= lighting.fog_start {
        return (up * haze_rate(lighting)).exp();
    }
    air_cover(up, height / (-up).max(1.0e-6), lighting)
}

/// How much sooner than the fog the horizon's haze is whole.
const FAR: f32 = 8.0; // fixed: at an eighth of the fog's range; same constant in shader.wgsl

/// How fast the horizon's haze falls below the horizon, by the sine of the angle.
fn haze_rate(lighting: &SceneLighting) -> f32 {
    1.0 / lighting.horizon_haze.to_radians().sin().max(1.0e-6)
}

/// How much fog covers a point `distance` metres from the camera: 0 before `start`, 1 after
/// `end`, linear between; 0 everywhere when `end <= start`.
#[must_use]
pub fn fog_factor(distance: f32, start: f32, end: f32) -> f32 {
    if end <= start {
        return 0.0;
    }
    ((distance - start) / (end - start)).clamp(0.0, 1.0)
}

/// How fast the sky turns to the ground colour below the horizon (fully at 14 degrees down).
const GROUND_FADE: f32 = 4.0; // fixed: same constant in sky.wgsl

/// `a * (1 - t) + b * t` per channel, as WGSL `mix`: exactly `a` at 0 and `b` at 1.
fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| a[i] * (1.0 - t) + b[i] * t)
}

/// Floats of the globals uniform.
pub(crate) const GLOBALS_FLOATS: usize = 56 + LIGHT_FLOATS + SHADOW_FLOATS; // fixed: GPU uniform layout (two matrices, six vec4, the light list, the shadow)

/// Floats of the sky at the end of the globals block (`sky_ground` and `sky_sun` of the shader).
pub(crate) const SKY_FLOATS: usize = 8; // fixed: GPU uniform layout (two vec4)
/// The one of them that says whether the frame has the ambient occlusion ([`crate::ao`]).
pub(crate) const OCCLUSION_ON: usize = 7; // fixed: GPU uniform layout (`sky_sun.w`)
/// The lowest eye over the ground drawn below the horizon, metres.
const LEAST_HEIGHT: Real = 1.0; // fixed: an eye on or under the ground still sees one

/// The sky's floats: the lit ground and the height of the eye over it; the size of the sun's disc
/// (the length of the chord from its middle to its edge), the strength of its halo, the rate of
/// the horizon's haze and the place of the ambient occlusion's switch,
/// 0 (a parallel view has one direction, so no disc and no halo).
pub(crate) fn sky_floats(
    camera: &Camera,
    light: &Light,
    lighting: Option<&SceneLighting>,
) -> [f32; SKY_FLOATS] {
    let Some(l) = lighting else {
        return [0.0; SKY_FLOATS];
    };
    let d = light.direction.normalize_or_zero().to_gpu();
    let to_sun = [-d.x, -d.y, -d.z];
    let ground = l.lit_ground(to_sun, light.ambient);
    let parallel = camera.ortho_height.is_some();
    // shader parameters are f32; the values are small (the workspace allows the truncation, and
    // in an f32 build there is none to expect)
    let height = camera.position.y.max(LEAST_HEIGHT) as f32;
    let chord = 2.0 * (l.sun_size.to_radians() / 4.0).sin();
    [
        ground[0],
        ground[1],
        ground[2],
        height,
        if parallel { 0.0 } else { chord },
        if parallel {
            0.0
        } else {
            l.halo_strength(to_sun)
        },
        haze_rate(l),
        0.0,
    ]
}

/// The globals uniform: view-projection, light, grade, then (read only when the scene lighting
/// is on, `grade.z = 1`) the zenith with the fog start, the horizon with the fog end, the ground,
/// the sun colour times its intensity, the inverse view-projection for the sky, and the point
/// and spot lights (`lights::light_floats`), then the sun's shadow (`shadow::shadow_floats`).
pub(crate) fn globals(
    camera: &Camera,
    aspect: Real,
    light: &Light,
    grade: Grade,
    lighting: Option<&SceneLighting>,
    lights: &[LocalLight],
    shadow: &[f32; SHADOW_FLOATS],
) -> Vec<f32> {
    let direction = light.direction.normalize_or_zero().to_gpu();
    let mut data = camera.view_projection(aspect).to_vec();
    data.extend([direction.x, direction.y, direction.z, light.ambient]);
    data.extend([
        exposure_scale(grade.exposure_ev),
        grade.shader_curve(),
        if lighting.is_some() { 1.0 } else { 0.0 },
        if camera.ortho_height.is_some() {
            1.0
        } else {
            0.0
        },
    ]);
    let l = lighting.copied().unwrap_or_default();
    let to_sun = [-direction.x, -direction.y, -direction.z];
    let sun = l.sun_color.map(|c| c * l.sun_intensity);
    // A parallel view has no eye to measure distance from.
    let (fog_start, fog_end) = if camera.ortho_height.is_some() {
        (0.0, 0.0)
    } else {
        (l.fog_start, l.fog_end)
    };
    for (rgb, w) in [
        (l.zenith, fog_start),
        (l.horizon, fog_end),
        (l.light_below(to_sun), haze_share(to_sun, &l)),
        (sun, shape_strength(to_sun, &l)),
    ] {
        data.extend([rgb[0], rgb[1], rgb[2], w]);
    }
    data.extend(camera.inverse_view_projection(aspect));
    data.extend(light_floats(lights, camera.position));
    data.extend(shadow);
    data
}

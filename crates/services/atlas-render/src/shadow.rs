//! The sun's shadow (render-core V1-7, shadows-and-global-lighting LG-2 = S0, LG-3a = the
//! cascades of S1): up to four cascades, each a directional shadow map in one tile of a 2x2
//! atlas, rendered from the light before the scene, sampled with a comparison sampler and
//! percentage-closer filtering (one tap, 3x3 or a 16-tap disk, [`crate::ShadowFilter`]), with a
//! constant depth bias and a receiver normal offset, both scaled by the world size of each
//! cascade's texel, and a slope-scaled bias on the casters in the depth pass.
//!
//! The view from the near plane to [`SunShadow::distance`] is split into slices by the practical
//! scheme (the first slice ends at [`SunShadow::first_far`], the others blend uniform and
//! logarithmic splits by [`SunShadow::lambda`]), neighbouring slices overlapping by
//! [`SunShadow::overlap`] of the nearer one's far bound so the shaders can blend across the
//! split. Each cascade covers the bounding sphere of its slice (the sphere does not change size
//! when the camera turns), its centre snapped to its own texel grid in light space (the shadow
//! does not shimmer when the camera moves), and its depth range reaches back towards the light
//! far enough to hold every caster that touches it. One cascade is S0: one map over the whole
//! texture. Depth is reversed as everywhere else: 1 nearest the light, 0 farthest, compared with
//! `GreaterEqual`. The functions here run on the CPU, so the tests check the fit as data.

use atlas_core::{err, AtlasError};
use atlas_math::{Mat4, Real, ToGpu, Vec3, Vec4};

use crate::errors::CASCADE_SETTING;
use crate::instance_blocks::InstanceBlocks;
use crate::{Camera, ShadowFilter};

/// The most cascades: the tiles of the 2x2 atlas.
pub const MAX_CASCADES: usize = 4; // fixed: the 2x2 shadow atlas

/// Floats the shadow adds to the globals uniform: one matrix per cascade, then five vectors
/// (the filter, the count and the tap spacing; the depth bias, the normal offset, the far bound
/// and the start of each cascade; the camera's forward axis).
pub(crate) const SHADOW_FLOATS: usize = 16 * MAX_CASCADES + 4 * 6; // fixed: GPU uniform layout (four matrices and six vec4)

/// How the sun's shadow is drawn ([`crate::Renderer::set_sun_shadow`]). Biases and the filter
/// are in shadow texels, so they follow the resolution and the distance of each cascade.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SunShadow {
    /// The side of one cascade's map in texels (clamped to 16 to the device limit; the atlas of
    /// several cascades is twice as wide, and each cascade halves when the atlas would pass the
    /// device limit).
    pub resolution: u32,
    /// How far from the camera shadows reach, metres.
    pub distance: f32,
    /// Depth added to a receiver before it is compared, in texels: removes shadow acne on
    /// surfaces facing the sun.
    pub depth_bias: f32,
    /// How far a receiver is moved along its normal before it is compared, in texels: removes
    /// acne at grazing angles without detaching the shadow from its caster.
    pub normal_offset: f32,
    /// The spacing of the filter taps, in texels (0 is a single 2x2 comparison): wider is
    /// softer.
    pub pcf_radius: f32,
    /// How far each caster is pushed away from the sun in the depth pass, as a factor of its
    /// depth slope per shadow texel: removes acne on surfaces the sun meets at a grazing angle,
    /// where a constant bias would have to be large everywhere.
    pub slope_bias: f32,
    /// Cascades, 1 to 4 (`render.shadow.directional.cascades`); 1 is one map over the whole
    /// distance.
    pub cascades: u32,
    /// The far bound of the first cascade, metres (`render.shadow.directional.first_far`).
    pub first_far: f32,
    /// The part of a cascade's far bound the next cascade starts before it, 0 to 0.5: the
    /// shaders blend the two across it (`render.shadow.directional.overlap`).
    pub overlap: f32,
    /// The split scheme after the first cascade, 0 uniform to 1 logarithmic
    /// (`render.shadow.directional.lambda`).
    pub lambda: f32,
}

impl Default for SunShadow {
    /// Four cascades of 2048 over 150 metres, the first ending at 10 metres, overlapping by a
    /// tenth, split three quarters logarithmically; one texel of bias, one and a half of normal
    /// offset, taps one texel apart, a slope bias of 2.
    fn default() -> Self {
        Self {
            resolution: 2048,
            distance: 150.0,
            depth_bias: 1.0,
            normal_offset: 1.5,
            pcf_radius: 1.0,
            slope_bias: 2.0,
            cascades: 4,
            first_far: 10.0,
            overlap: 0.1,
            lambda: 0.75,
        }
    }
}

/// The smallest map side.
const MIN_RESOLUTION: u32 = 16; // fixed: below it a shadow is one blot

/// The range of the first cascade's far bound, metres.
const FIRST_FAR: (f32, f32) = (1.0, 200.0); // fixed: design section 10, render.shadow.directional.first_far
/// The largest overlap.
const MAX_OVERLAP: f32 = 0.5; // fixed: design section 10, render.shadow.directional.overlap

/// `value` when it is a number in `min..=max`; otherwise the nearest end (`fallback` for a value
/// that is not a number).
fn clamped(value: f32, (min, max): (f32, f32), fallback: f32) -> f32 {
    if value.is_nan() {
        fallback
    } else {
        value.clamp(min, max)
    }
}

impl SunShadow {
    /// The side of one map on a device whose largest texture side is `limit`.
    #[must_use]
    pub fn side(&self, limit: u32) -> u32 {
        self.resolution
            .clamp(MIN_RESOLUTION, limit.max(MIN_RESOLUTION))
    }

    /// How many cascades are drawn: [`SunShadow::cascades`] kept to 1 to 4.
    #[must_use]
    pub fn cascade_count(&self) -> usize {
        self.cascades.clamp(1, 4) as usize
    }

    /// The side of the shadow atlas on a device whose largest texture side is `limit`: one
    /// map ([`SunShadow::side`]) for one cascade; otherwise a 2x2 atlas of tiles twice the
    /// resolution wide, kept even and to the limit (each tile halves to fit).
    #[must_use]
    pub fn atlas_side(&self, limit: u32) -> u32 {
        if self.cascade_count() == 1 {
            return self.side(limit);
        }
        let wanted = self.resolution.max(MIN_RESOLUTION).saturating_mul(2);
        wanted.min(limit.max(2 * MIN_RESOLUTION)) & !1
    }

    /// Whether every value can be used: finite, a distance above zero, biases and radius of 0
    /// or more.
    #[must_use]
    pub fn is_usable(&self) -> bool {
        let finite = [
            self.distance,
            self.depth_bias,
            self.normal_offset,
            self.pcf_radius,
            self.slope_bias,
        ]
        .iter()
        .all(|v| v.is_finite() && *v >= 0.0);
        finite && self.distance > 0.0
    }

    /// The settings with the cascade values kept to their ranges (cascades 1 to 4, the first far
    /// bound 1 to 200 metres and, with more than one cascade, below the distance, the overlap 0
    /// to 0.5, lambda 0 to 1; a value that is not a number takes the default) and one warning
    /// (`ATL-RENDER-0017`) for each value that changed. The resolution and the distance keep the
    /// rules of S0 ([`SunShadow::side`], [`SunShadow::is_usable`]).
    #[must_use]
    pub fn resolved(&self) -> (Self, Vec<AtlasError>) {
        let d = Self::default();
        let mut out = *self;
        let mut warnings = Vec::new();
        let mut warn = |name: &str, requested: String, used: String| {
            warnings.push(err!(
                CASCADE_SETTING,
                what = format!("render.shadow.directional.{name}"),
                requested = requested,
                used = used
            ));
        };
        out.cascades = self.cascades.clamp(1, 4);
        if out.cascades != self.cascades {
            warn(
                "cascades",
                self.cascades.to_string(),
                out.cascades.to_string(),
            );
        }
        out.first_far = clamped(self.first_far, FIRST_FAR, d.first_far);
        if out.cascades > 1 && out.distance.is_finite() && out.first_far >= out.distance {
            #[expect(clippy::cast_precision_loss, reason = "at most 4")]
            let count = out.cascades as f32;
            out.first_far = out.distance / count;
        }
        out.overlap = clamped(self.overlap, (0.0, MAX_OVERLAP), d.overlap);
        out.lambda = clamped(self.lambda, (0.0, 1.0), d.lambda);
        let floats = [
            ("first_far", self.first_far, out.first_far),
            ("overlap", self.overlap, out.overlap),
            ("lambda", self.lambda, out.lambda),
        ];
        for (name, requested, used) in floats {
            if requested.to_bits() != used.to_bits() {
                warn(name, requested.to_string(), used.to_string());
            }
        }
        (out, warnings)
    }
}

/// The view distance bounds of each cascade (near, far), nearest first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Splits {
    bounds: [(Real, Real); MAX_CASCADES],
    count: usize,
}

impl Splits {
    /// One (near, far) pair per cascade.
    #[must_use]
    pub fn as_slice(&self) -> &[(Real, Real)] {
        &self.bounds[..self.count]
    }
}

/// The slices of the view from `near` to `end` (view distances along the camera's axis) for
/// [`SunShadow::cascade_count`] cascades: one slice is the whole range; otherwise the first ends
/// at [`SunShadow::first_far`] and each later far bound blends, by [`SunShadow::lambda`], the
/// uniform and the logarithmic split of the rest, the last ending at `end`; each slice after the
/// first starts [`SunShadow::overlap`] of the previous far bound before it (never before the
/// previous start).
#[must_use]
pub fn cascade_splits(near: Real, end: Real, settings: &SunShadow) -> Splits {
    let count = settings.cascade_count();
    let near = near.max(0.0);
    let end = end.max(near);
    let mut bounds = [(near, end); MAX_CASCADES];
    if count > 1 {
        let first = Real::from(settings.first_far).clamp(near, end);
        let lambda = Real::from(settings.lambda).clamp(0.0, 1.0);
        let keep = 1.0 - Real::from(settings.overlap).clamp(0.0, Real::from(MAX_OVERLAP));
        let last = count - 1;
        bounds[0] = (near, first);
        for k in 1..count {
            let far = if k == last {
                end
            } else {
                #[expect(clippy::cast_precision_loss, reason = "at most 4")]
                let t = k as Real / last as Real;
                let uniform = first + (end - first) * t;
                let log = first * (end / first).powf(t);
                lambda * log + (1.0 - lambda) * uniform
            };
            let (before_near, before_far) = bounds[k - 1];
            bounds[k] = ((before_far * keep).max(before_near), far);
        }
    }
    Splits { bounds, count }
}

/// The light's view of one cascade.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowView {
    /// World to shadow clip space (`x`, `y` in `-1..=1` over the cascade's tile, depth 1 at the
    /// light end).
    pub world_to_clip: Mat4,
    /// The world size of one shadow texel, metres.
    pub texel: Real,
    /// The depth range of the map, metres.
    pub range: Real,
    /// The centre of the covered sphere, world space.
    pub centre: Vec3,
    /// Its radius, metres.
    pub radius: Real,
}

/// The bounding sphere of the camera's view between the view distances `near` and `far`:
/// centre and radius. Its size depends on the field of view, aspect and distances only, not on
/// where the camera looks.
#[must_use]
pub fn slice_sphere(camera: &Camera, aspect: Real, near: Real, far: Real) -> (Vec3, Real) {
    let near = near.max(0.0);
    let far = far.max(near);
    let forward = camera.rotation * Vec3::NEG_Z;
    if let Some(height) = camera.ortho_height {
        let (y, z) = (0.5 * height, 0.5 * (far - near));
        let radius = (y * y * (1.0 + aspect * aspect) + z * z).sqrt();
        return (camera.position + forward * (near + z), radius);
    }
    let tan = (camera.fov_y * 0.5).tan();
    // The squared slope of the frustum's corner ray per metre of depth.
    let k2 = tan * tan * (1.0 + aspect * aspect);
    let along = (0.5 * (far + near) * (1.0 + k2)).min(far);
    let radius = ((far - along) * (far - along) + far * far * k2).sqrt();
    (camera.position + forward * along, radius)
}

/// The bounding sphere of the camera's view from its near plane to `distance` (capped at its
/// view distance): [`slice_sphere`] of the whole shadowed range.
#[must_use]
pub fn view_sphere(camera: &Camera, aspect: Real, distance: Real) -> (Vec3, Real) {
    slice_sphere(camera, aspect, camera.near, distance.min(camera.far))
}

/// The light's rotation-only view for a sun travelling along `direction`.
fn light_view(direction: Vec3) -> Mat4 {
    let d = direction.normalize_or(Vec3::NEG_Y);
    let up = if d.y.abs() < 0.99 { Vec3::Y } else { Vec3::X };
    Mat4::look_to_rh(Vec3::ZERO, d, up)
}

/// The world directions of the map's `x` and `y` axes for a sun travelling along `direction`.
#[must_use]
pub fn light_basis(direction: Vec3) -> (Vec3, Vec3) {
    let inverse = light_view(direction).inverse();
    (
        inverse.transform_vector3(Vec3::X),
        inverse.transform_vector3(Vec3::Y),
    )
}

/// What may cast into a shadow map: world bounding spheres, and the still things on some layers.
#[derive(Clone, Copy)]
pub(crate) struct Casters<'a> {
    pub(crate) spheres: &'a [(Vec3, Real)],
    pub(crate) still: Option<(&'a InstanceBlocks, u32)>,
}

impl<'a> From<&'a [(Vec3, Real)]> for Casters<'a> {
    fn from(spheres: &'a [(Vec3, Real)]) -> Self {
        Self {
            spheres,
            still: None,
        }
    }
}

/// The map of the sphere (`centre`, `radius`) seen through the light's `view`, `side` texels
/// wide: its centre snapped to the texel grid when `snap`, reaching towards the light to hold
/// every caster of `casters` that touches it.
fn fit_sphere(
    view: &Mat4,
    (centre, radius): (Vec3, Real),
    side: u32,
    casters: Casters<'_>,
    snap: bool,
) -> ShadowView {
    let texel = 2.0 * radius / f64::from(side.max(1)) as Real;
    let c = view.transform_point3(centre);
    let snap_to = |v: Real| if snap { (v / texel).floor() * texel } else { v };
    let (cx, cy) = (snap_to(c.x), snap_to(c.y));
    // The view looks down -Z: a larger z is nearer the light.
    let far_z = c.z - radius;
    let mut near_z = c.z + radius;
    // Whether the caster is in the map and nearer the light than what it reaches to.
    let ahead = |(at, r): (Vec3, Real), near_z: Real| {
        let p = view.transform_point3(at);
        let reach = radius + r;
        let inside = (p.x - cx).abs() <= reach && (p.y - cy).abs() <= reach && p.z + r >= far_z;
        (inside && p.z + r > near_z).then_some(p.z + r)
    };
    for caster in casters.spheres {
        near_z = ahead(*caster, near_z).unwrap_or(near_z);
    }
    if let Some((blocks, mask)) = casters.still {
        // Of a block that is not ahead, no instance is.
        blocks.spheres(mask, &mut |sphere, whole| {
            let nearer = ahead(sphere, near_z);
            if let Some(z) = nearer.filter(|_| !whole) {
                near_z = z;
            }
            nearer.is_some()
        });
    }
    let range = (near_z - far_z).max(texel);
    let scale = Mat4::from_cols(
        Vec4::new(1.0 / radius, 0.0, 0.0, 0.0),
        Vec4::new(0.0, 1.0 / radius, 0.0, 0.0),
        Vec4::new(0.0, 0.0, 1.0 / range, 0.0),
        Vec4::new(-cx / radius, -cy / radius, -far_z / range, 1.0),
    );
    ShadowView {
        world_to_clip: scale * *view,
        texel,
        range,
        centre: view.inverse().transform_point3(Vec3::new(cx, cy, c.z)),
        radius,
    }
}

/// Fits one shadow map of a sun travelling along `direction` to `camera` (with the target's
/// `aspect`): the view sphere of [`view_sphere`], snapped to the texel grid of a map of `side`
/// texels, reaching towards the light to hold every caster of `casters` (world bounding
/// spheres: centre and radius). `None` for a direction of zero length. This is S0, and the
/// cascade of [`fit_cascades`] with one cascade.
#[must_use]
pub fn fit(
    camera: &Camera,
    aspect: Real,
    direction: Vec3,
    settings: &SunShadow,
    side: u32,
    casters: &[(Vec3, Real)],
) -> Option<ShadowView> {
    if direction.length_squared() <= 0.0 || !direction.is_finite() {
        return None;
    }
    let sphere = view_sphere(camera, aspect, Real::from(settings.distance));
    Some(fit_sphere(
        &light_view(direction),
        sphere,
        side,
        casters.into(),
        true,
    ))
}

/// Whether a caster with the world bounding sphere (`centre`, `radius`) is drawn into the
/// cascade of `view`: it overlaps the map's square or lies towards the light from it, and it
/// does not lie wholly behind the map's far end (the test of the fit's depth reach).
#[must_use]
pub fn touches(view: &ShadowView, centre: Vec3, radius: Real) -> bool {
    let p = view.world_to_clip * Vec4::from((centre, 1.0));
    let reach = 1.0 + radius / view.radius;
    p.x.abs() <= reach && p.y.abs() <= reach && p.z >= -radius / view.range
}

/// Whether the world sphere (`centre`, `radius`) lies wholly in the map of `view` or towards the
/// light from it: then every caster inside it [`touches`] the map.
pub(crate) fn covers(view: &ShadowView, centre: Vec3, radius: Real) -> bool {
    let p = view.world_to_clip * Vec4::from((centre, 1.0));
    let room = 1.0 - radius / view.radius;
    p.x.abs() <= room && p.y.abs() <= room && p.z >= radius / view.range
}

/// The sun's cascades of one frame: the light's view of each, its slice of the view and where
/// its tile lies in the atlas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cascades {
    views: [ShadowView; MAX_CASCADES],
    splits: Splits,
    forward: Vec3,
    tile: u32,
    atlas: u32,
}

impl Cascades {
    /// The light's view of each cascade, nearest first.
    #[must_use]
    pub fn views(&self) -> &[ShadowView] {
        &self.views[..self.splits.count]
    }

    /// The view distances (near, far) each cascade covers.
    #[must_use]
    pub fn splits(&self) -> &[(Real, Real)] {
        self.splits.as_slice()
    }

    /// The side of one cascade's tile, texels.
    #[must_use]
    pub fn tile(&self) -> u32 {
        self.tile
    }

    /// The side of the atlas, texels.
    #[must_use]
    pub fn atlas(&self) -> u32 {
        self.atlas
    }

    /// The top-left texel of cascade `k`'s tile: the whole texture for one cascade, else
    /// row by row in the 2x2 atlas.
    #[must_use]
    pub fn tile_origin(&self, k: usize) -> (u32, u32) {
        if self.splits.count == 1 {
            return (0, 0);
        }
        let column = u32::from(k % 2 == 1);
        let row = u32::from(k >= 2);
        (column * self.tile, row * self.tile)
    }
}

/// Fits the cascades of a sun travelling along `direction` to `camera` (with the target's
/// `aspect`) in an atlas of `atlas` texels: the slices of [`cascade_splits`] up to
/// [`SunShadow::distance`] (capped at the camera's view distance), each fitted as [`fit`] fits
/// the whole view, to a tile of the atlas. `None` for a direction of zero length.
#[must_use]
pub fn fit_cascades(
    camera: &Camera,
    aspect: Real,
    direction: Vec3,
    settings: &SunShadow,
    atlas: u32,
    casters: &[(Vec3, Real)],
) -> Option<Cascades> {
    fit_cascades_with(
        camera,
        aspect,
        direction,
        (settings, atlas),
        casters.into(),
        true,
    )
}

/// [`fit_cascades`], with the texel snapping turned off when `snap` is false (the flicker test
/// shows what snapping removes).
pub(crate) fn fit_cascades_with(
    camera: &Camera,
    aspect: Real,
    direction: Vec3,
    (settings, atlas): (&SunShadow, u32),
    casters: Casters<'_>,
    snap: bool,
) -> Option<Cascades> {
    if direction.length_squared() <= 0.0 || !direction.is_finite() {
        return None;
    }
    let end = Real::from(settings.distance).min(camera.far);
    let splits = cascade_splits(camera.near, end, settings);
    let tile = if splits.count == 1 { atlas } else { atlas / 2 };
    let view = light_view(direction);
    let fitted = |(near, far): (Real, Real)| {
        let sphere = slice_sphere(camera, aspect, near, far);
        fit_sphere(&view, sphere, tile, casters, snap)
    };
    let mut views = [fitted(splits.bounds[0]); MAX_CASCADES];
    for (k, bounds) in splits.as_slice().iter().enumerate().skip(1) {
        views[k] = fitted(*bounds);
    }
    Some(Cascades {
        views,
        splits,
        forward: camera.rotation * Vec3::NEG_Z,
        tile,
        atlas,
    })
}

/// The camera-relative world-to-shadow matrix of cascade `k` for a camera at `camera`.
pub(crate) fn cascade_matrix(cascades: &Cascades, k: usize, camera: Vec3) -> [f32; 16] {
    let view = cascades.views.get(k).unwrap_or(&cascades.views[0]);
    (view.world_to_clip * Mat4::from_translation(camera))
        .to_gpu()
        .to_cols_array()
}

/// The shadow floats of the globals uniform: the camera-relative world-to-shadow matrix of each
/// cascade; then the filter (see [`crate::ShadowFilter`]), the cascade count and the filter tap
/// spacing in atlas coordinates (`side` texels wide); per cascade the depth bias in depth units,
/// the normal offset in metres, the far bound and the start (view distances); the camera's
/// forward axis. All zero when there is no shadow, which the shaders read as "fully lit"
/// without sampling.
pub(crate) fn shadow_floats(
    cascades: Option<&Cascades>,
    (settings, filter): (&SunShadow, ShadowFilter),
    side: u32,
    camera: Vec3,
) -> [f32; SHADOW_FLOATS] {
    let mut out = [0.0; SHADOW_FLOATS];
    let Some(c) = cascades else { return out };
    let views = c.views();
    for k in 0..views.len() {
        out[16 * k..16 * (k + 1)].copy_from_slice(&cascade_matrix(c, k, camera));
    }
    let at = 16 * MAX_CASCADES;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        reason = "shader parameters are f32; the values are small"
    )]
    {
        out[at..at + 4].copy_from_slice(&[
            filter.shader_id(),
            views.len() as f32,
            settings.pcf_radius / side.max(1) as f32,
            0.0,
        ]);
        for (k, (view, (near, far))) in views.iter().zip(c.splits()).enumerate() {
            out[at + 4 + k] = (Real::from(settings.depth_bias) * view.texel / view.range) as f32;
            out[at + 8 + k] = (Real::from(settings.normal_offset) * view.texel) as f32;
            out[at + 12 + k] = *far as f32;
            out[at + 16 + k] = *near as f32;
        }
        let f = c.forward.to_gpu();
        out[at + 20..at + 24].copy_from_slice(&[f.x, f.y, f.z, 0.0]);
    }
    out
}

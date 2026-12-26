//! Anti-aliasing and render scale (anti-aliasing-and-upscaling AA-0): the settings a project
//! chooses (`render.aa.*`, `render.scale`, `render.shadow.filter`, the sun's cascades
//! `render.shadow.directional.*` read by [`sun_shadow_of`] and its contact shadows
//! `render.shadow.contact.*` read by [`crate::contact_shadow_of`], `render.post.ao`), declared once as
//! [`atlas_config`] specs, and the resolver that turns them and the device's capabilities into
//! what a renderer draws ([`ResolvedAa`]). A choice the device cannot honour, or a technique the
//! engine does not have yet, goes one step down with a coded warning (`ATL-RENDER-0016`), never
//! an error and never silently.
//!
//! The ladder that exists: none, MSAA with 2, 4 or 8 samples (where every format of the frame
//! has the count), FXAA, a contrast-adaptive sharpener and a render scale below 1 (bilinear up
//! to the display size). SMAA and TAA are named so a project can ask for them; until they exist
//! they resolve to FXAA.

use atlas_config::{Apply, Config, Configurable, Scope, Spec, Value};
use atlas_core::{err, AtlasError};
use atlas_rhi::{Capabilities, TextureFormat};

use crate::errors::AA_DOWNGRADED;
use crate::{AoMode, Pending, SunShadow};

/// The format of the scene target when the post chain runs: linear light in 16-bit float.
pub(crate) const SCENE_FORMAT: TextureFormat = TextureFormat::Rgba16Float; // fixed: design section 4, scene colour

/// The smallest render scale.
const MIN_SCALE: f32 = 0.25; // fixed: design section 7, render.scale range

/// The anti-aliasing technique a project asks for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AaMode {
    /// No anti-aliasing: the frame draws exactly as before anti-aliasing existed.
    None,
    /// A spatial filter over the final picture (one pass, cheap, slightly soft).
    Fxaa,
    /// Several coverage samples per pixel, resolved before tone mapping: smooth geometry edges.
    #[default]
    Msaa,
    /// Subpixel morphological anti-aliasing (not written yet: FXAA is used).
    Smaa,
    /// Temporal anti-aliasing (not written yet: FXAA is used).
    Taa,
}

impl AaMode {
    /// Every mode, in the order the settings list them.
    pub const ALL: [Self; 5] = [Self::None, Self::Fxaa, Self::Msaa, Self::Smaa, Self::Taa]; // fixed: one entry per variant

    /// The name the settings use.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Fxaa => "fxaa",
            Self::Msaa => "msaa",
            Self::Smaa => "smaa",
            Self::Taa => "taa",
        }
    }

    /// The mode called `name` (exactly as [`AaMode::name`] writes it).
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.name() == name)
    }
}

/// How the sun's shadow map is filtered at each receiver.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShadowFilter {
    /// One filtered comparison (2x2 texels): the hardest edge.
    Hard,
    /// Nine filtered comparisons on a 3x3 grid one tap spacing apart.
    #[default]
    Pcf3x3,
    /// Sixteen filtered comparisons on a golden-angle disk of radius 1.5 tap spacings: a rounder,
    /// slightly softer penumbra for a few more samples.
    Disk16,
}

impl ShadowFilter {
    /// Every filter, in the order the settings list them.
    pub const ALL: [Self; 3] = [Self::Hard, Self::Pcf3x3, Self::Disk16]; // fixed: one entry per variant

    /// The name the settings use.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Hard => "hard",
            Self::Pcf3x3 => "pcf3x3",
            Self::Disk16 => "disk16",
        }
    }

    /// The filter called `name`.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|f| f.name() == name)
    }

    /// The number the shader switches on (`shadow.x` of the globals).
    pub(crate) fn shader_id(self) -> f32 {
        match self {
            Self::Pcf3x3 => 1.0,
            Self::Hard => 2.0,
            Self::Disk16 => 3.0,
        }
    }
}

/// What a project chooses for anti-aliasing, render scale and shadow filtering.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderSettings {
    /// The technique.
    pub aa_mode: AaMode,
    /// Samples per pixel with [`AaMode::Msaa`] (1, 2, 4 or 8).
    pub msaa_samples: u32,
    /// Strength of the sharpener after anti-aliasing, 0 (off) to 1.
    pub sharpen: f32,
    /// Render size over display size, 0.25 to 1.
    pub scale: f32,
    /// The sun shadow's filter.
    pub shadow_filter: ShadowFilter,
    /// The ambient occlusion.
    pub ao: AoMode,
    /// What an item shows while the pipelines of its material are made
    /// ([`crate::Renderer::make_pipelines_behind`]).
    pub pending: Pending,
}

impl Default for RenderSettings {
    /// MSAA with 4 samples, no sharpening, full size, 3x3 PCF: the default of new projects and
    /// of the Studio.
    fn default() -> Self {
        Self {
            aa_mode: AaMode::Msaa,
            msaa_samples: 4,
            sharpen: 0.0,
            scale: 1.0,
            shadow_filter: ShadowFilter::Pcf3x3,
            ao: AoMode::Off,
            pending: Pending::default(),
        }
    }
}

impl RenderSettings {
    /// The settings a project's settings file names (as `atlas_project::ProjectRender` holds
    /// them): a name the engine does not know keeps the default, numbers are kept as given (the
    /// resolver clamps them).
    #[must_use]
    pub fn from_names(
        (aa_mode, msaa_samples): (&str, u32),
        (sharpen, scale): (f64, f64),
        shadow_filter: &str,
    ) -> Self {
        let d = Self::default();
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the settings reader keeps them between 0 and 1"
        )]
        let narrow = |v: f64| v as f32;
        Self {
            aa_mode: AaMode::from_name(aa_mode).unwrap_or(d.aa_mode),
            msaa_samples,
            sharpen: narrow(sharpen),
            scale: narrow(scale),
            shadow_filter: ShadowFilter::from_name(shadow_filter).unwrap_or(d.shadow_filter),
            ao: d.ao,
            pending: d.pending,
        }
    }
}

fn names<T: Copy>(all: &[T], name: fn(T) -> &'static str) -> Vec<&'static str> {
    all.iter().map(|v| name(*v)).collect()
}

impl Configurable for RenderSettings {
    const PREFIX: &'static str = "render";

    fn specs() -> Vec<Spec> {
        let d = Self::default();
        vec![
            Spec::new("render.aa.mode", d.aa_mode.name())
                .choices(&names(&AaMode::ALL, AaMode::name))
                .scope(Scope::Engine)
                .apply(Apply::Restart)
                .doc("Anti-aliasing: `msaa` smooths geometry edges, `fxaa` is a cheap filter of the whole picture, `none` draws hard edges; `smaa` and `taa` use `fxaa` until they exist"),
            Spec::new("render.aa.msaa_samples", i64::from(d.msaa_samples))
                .range(1.0, 8.0)
                .scope(Scope::Engine)
                .apply(Apply::Restart)
                .doc("Samples per pixel with `msaa` (1, 2, 4 or 8); a count the device lacks goes down to one it has, with a warning"),
            Spec::new("render.aa.sharpen", f64::from(d.sharpen))
                .range(0.0, 1.0)
                .scope(Scope::Engine)
                .apply(Apply::Restart)
                .doc("Strength of the contrast-adaptive sharpener after anti-aliasing; 0 turns it off"),
            Spec::new("render.scale", f64::from(d.scale))
                .range(f64::from(MIN_SCALE), 1.0)
                .scope(Scope::Engine)
                .apply(Apply::Restart)
                .doc("Render size over display size; below 1 the 3D picture is drawn smaller and scaled up"),
            Spec::new("render.shadow.filter", d.shadow_filter.name())
                .choices(&names(&ShadowFilter::ALL, ShadowFilter::name))
                .scope(Scope::Engine)
                .apply(Apply::Restart)
                .doc("Filter of the sun's shadow edge: `hard` one tap, `pcf3x3` nine taps, `disk16` sixteen taps on a disk"),
            Spec::new("render.layer_names", "")
                .scope(Scope::Engine)
                .apply(Apply::Restart)
                .doc("Names of the render layers after layer 0, which is always `default`, separated by commas: up to 31"),
        ]
        .into_iter()
        .chain(cascade_specs())
        .chain(crate::contact::contact_specs())
        .chain([crate::ao::ao_spec()])
        .chain(shader_specs())
        .collect()
    }

    fn read(config: &Config) -> Self {
        let d = Self::default();
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the specs keep the values in small ranges"
        )]
        let float = |key: &str, default: f32| config.get_float(key).map_or(default, |v| v as f32);
        Self {
            aa_mode: config
                .get_text("render.aa.mode")
                .and_then(AaMode::from_name)
                .unwrap_or(d.aa_mode),
            msaa_samples: config
                .get_int("render.aa.msaa_samples")
                .and_then(|v| u32::try_from(v).ok())
                .unwrap_or(d.msaa_samples),
            sharpen: float("render.aa.sharpen", d.sharpen),
            scale: float("render.scale", d.scale),
            shadow_filter: config
                .get_text("render.shadow.filter")
                .and_then(ShadowFilter::from_name)
                .unwrap_or(d.shadow_filter),
            ao: config
                .get_text("render.post.ao")
                .and_then(AoMode::from_name)
                .unwrap_or(d.ao),
            pending: config
                .get_text("render.shader.pending")
                .and_then(Pending::from_name)
                .unwrap_or(d.pending),
        }
    }
}

/// The specs of the materials' shaders (`render.shader.*`, SH-5): the loader of the materials
/// takes them ([`crate::Surface::compile_with`]), not the renderer.
fn shader_specs() -> Vec<Spec> {
    let spec = |key: &'static str, doc: &'static str, default: Value| {
        Spec::new(key, default)
            .scope(Scope::Engine)
            .apply(Apply::Restart)
            .doc(doc)
    };
    let d = atlas_shader::Budget::default();
    vec![
        spec(
            "render.shader.features",
            "The features the materials of the project may use, separated by commas: `all`, or only those named; an option of a material type that needs another one is compiled out, with its variants",
            "all".into(),
        ),
        spec(
            "render.shader.pending",
            "What an item shows while the pipelines of its material are made: `ubershader` the slower variant of the type that fits every choice once there is one, `skip` nothing, `placeholder` the plain lit model",
            Pending::default().name().into(),
        )
        .choices(&Pending::ALL.map(Pending::name)),
        spec(
            "render.shader.pipeline_budget",
            "The most pipelines of a material type; a set of six draws one variant",
            i64::from(d.pipelines).into(),
        )
        .range(6.0, 16384.0),
        spec(
            "render.shader.variant_budget",
            "The most shaders of a material type: over it its options of the highest rank become constants of the pipeline or branches",
            i64::from(d.variants).into(),
        )
        .range(1.0, 2048.0),
    ]
}

/// The specs of the sun's cascades (`render.shadow.directional.*`, LG-3a), defaults from
/// [`SunShadow::default`].
fn cascade_specs() -> Vec<Spec> {
    let d = SunShadow::default();
    let spec = |key: &'static str, default: f64, (min, max): (f64, f64), doc: &'static str| {
        Spec::new(key, default)
            .range(min, max)
            .scope(Scope::Engine)
            .apply(Apply::Restart)
            .doc(doc)
    };
    vec![
        Spec::new("render.shadow.directional.cascades", i64::from(d.cascades))
            .range(1.0, 4.0)
            .scope(Scope::Engine)
            .apply(Apply::Restart)
            .doc("Cascades of the sun's shadow, 1 to 4: more keep near shadows sharp farther out; 1 is one map over the whole distance"),
        spec(
            "render.shadow.directional.distance",
            f64::from(d.distance),
            (10.0, 5000.0),
            "How far from the camera the sun's shadow reaches, metres",
        ),
        spec(
            "render.shadow.directional.first_far",
            f64::from(d.first_far),
            (1.0, 200.0),
            "Where the first cascade ends, metres; below the distance",
        ),
        spec(
            "render.shadow.directional.overlap",
            crate::contact::decimal(d.overlap),
            (0.0, 0.5),
            "The part of a cascade the next one starts before it ends, blended to hide the split",
        ),
        spec(
            "render.shadow.directional.lambda",
            f64::from(d.lambda),
            (0.0, 1.0),
            "How the cascades after the first split the distance: 0 evenly, 1 logarithmically",
        ),
        Spec::new("render.shadow.directional.resolution", i64::from(d.resolution))
            .range(512.0, 8192.0)
            .scope(Scope::Engine)
            .apply(Apply::Restart)
            .doc("Texels on the side of each cascade's map; four cascades use an atlas twice as wide"),
    ]
}

/// `base` with the sun's cascade settings `config` holds (`render.shadow.directional.*`); a key
/// that is not set keeps the value of `base`. The renderer clamps them ([`SunShadow::resolved`]).
#[must_use]
pub fn sun_shadow_of(config: &Config, base: SunShadow) -> SunShadow {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the specs keep the values in small ranges"
    )]
    let float = |key: &str, default: f32| config.get_float(key).map_or(default, |v| v as f32);
    let int = |key: &str, default: u32| {
        config
            .get_int(key)
            .and_then(|v| u32::try_from(v).ok())
            .unwrap_or(default)
    };
    SunShadow {
        cascades: int("render.shadow.directional.cascades", base.cascades),
        distance: float("render.shadow.directional.distance", base.distance),
        first_far: float("render.shadow.directional.first_far", base.first_far),
        overlap: float("render.shadow.directional.overlap", base.overlap),
        lambda: float("render.shadow.directional.lambda", base.lambda),
        resolution: int("render.shadow.directional.resolution", base.resolution),
        ..base
    }
}

/// What a renderer draws, after the settings met the device.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResolvedAa {
    /// Samples per pixel of the scene (1, 2, 4 or 8).
    pub samples: u32,
    /// The FXAA pass runs.
    pub fxaa: bool,
    /// Strength of the sharpener, 0 (off) to 1.
    pub sharpen: f32,
    /// Render size over display size, 0.25 to 1.
    pub scale: f32,
    /// The tone map runs as its own pass even when nothing else needs the post chain (for tests
    /// and for passes that need the linear scene, such as bloom).
    pub tone_map_pass: bool,
}

impl ResolvedAa {
    /// Nothing on: one sample, no pass after the scene; the frame draws exactly as before.
    pub const OFF: Self = Self {
        samples: 1,
        fxaa: false,
        sharpen: 0.0,
        scale: 1.0,
        tone_map_pass: false,
    }; // fixed: the anti-aliasing-off contract

    /// The format the scene is drawn in on its way to a target of `color_format`.
    pub(crate) fn scene_format(&self, color_format: TextureFormat) -> TextureFormat {
        if self.post_chain() {
            SCENE_FORMAT
        } else {
            color_format
        }
    }

    /// Whether the frame needs the post chain: the scene drawn in linear light into a float
    /// target, resolved, then tone-mapped in its own pass.
    #[must_use]
    pub fn post_chain(&self) -> bool {
        self.samples > 1
            || self.fxaa
            || self.sharpen > 0.0
            || self.scale < 1.0
            || self.tone_map_pass
    }
}

/// The largest sample count of at most `wanted` that every format of a post-chain frame (the
/// scene target, the output and the depth) has on the device.
fn supported_samples(wanted: u32, caps: &Capabilities, target: TextureFormat) -> u32 {
    let formats = [SCENE_FORMAT, target, crate::plan::DEPTH_FORMAT];
    [8, 4, 2]
        .into_iter()
        .find(|n| *n <= wanted && formats.iter().all(|f| caps.format(*f).supports_samples(*n)))
        .unwrap_or(1)
}

fn downgraded(what: &str, requested: &str, used: &str) -> AtlasError {
    err!(
        AA_DOWNGRADED,
        what = what,
        requested = requested,
        used = used
    )
}

/// `value` when it is finite and in `min..=max`; otherwise the nearest end (`fallback` for a
/// value that is not a number) and a warning.
fn clamped(
    what: &str,
    value: f32,
    (min, max, fallback): (f32, f32, f32),
    warnings: &mut Vec<AtlasError>,
) -> f32 {
    let used = if value.is_nan() {
        fallback
    } else if value.is_infinite() {
        if fallback > min {
            max
        } else {
            min
        }
    } else {
        value.clamp(min, max)
    };
    if used.to_bits() != value.to_bits() {
        warnings.push(downgraded(what, &value.to_string(), &used.to_string()));
    }
    used
}

/// Resolves `settings` against the device `caps` for frames drawn into `target`: the technique
/// that runs and one warning (`ATL-RENDER-0016`) for each choice that went down a step (a
/// sample count the device lacks, a mode that does not exist yet, a value out of range).
#[must_use]
pub fn resolve_aa(
    settings: &RenderSettings,
    caps: &Capabilities,
    target: TextureFormat,
) -> (ResolvedAa, Vec<AtlasError>) {
    let mut warnings = Vec::new();
    let mut aa = ResolvedAa::OFF;
    match settings.aa_mode {
        AaMode::None => {}
        AaMode::Fxaa => aa.fxaa = true,
        AaMode::Msaa => {
            let wanted = settings.msaa_samples.max(1);
            aa.samples = supported_samples(wanted, caps, target);
            if aa.samples != wanted {
                warnings.push(downgraded(
                    "MSAA",
                    &format!("{wanted} samples"),
                    &format!("{} samples", aa.samples),
                ));
            }
        }
        mode @ (AaMode::Smaa | AaMode::Taa) => {
            aa.fxaa = true;
            warnings.push(downgraded("anti-aliasing", mode.name(), "fxaa"));
        }
    }
    aa.sharpen = clamped(
        "render.aa.sharpen",
        settings.sharpen,
        (0.0, 1.0, 0.0),
        &mut warnings,
    );
    aa.scale = clamped(
        "render.scale",
        settings.scale,
        (MIN_SCALE, 1.0, 1.0),
        &mut warnings,
    );
    (aa, warnings)
}

/// The render size of a display of `display` pixels at `scale` (clamped to 0.25 to 1): the
/// display size at 1; below it each side scaled, rounded up to an even number, never above the
/// display side and never below one pixel.
#[must_use]
pub fn render_size(display: (u32, u32), scale: f32) -> (u32, u32) {
    let scale = if scale.is_finite() {
        scale.clamp(MIN_SCALE, 1.0)
    } else {
        1.0
    };
    let side = |d: u32| -> u32 {
        let d = d.max(1);
        if scale >= 1.0 {
            return d;
        }
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a positive side times a scale of at most 1 fits"
        )]
        let scaled = (f64::from(d) * f64::from(scale)).ceil() as u32;
        let even = scaled + scaled % 2;
        even.clamp(1, d)
    };
    (side(display.0), side(display.1))
}

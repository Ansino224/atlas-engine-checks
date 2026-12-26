//! The render settings of a project: the anti-aliasing technique (`render.aa.mode`, default
//! `msaa`), its samples (`render.aa.msaa_samples`, default 4), the sharpener
//! (`render.aa.sharpen`, default 0), the render scale (`render.scale`, default 1), the sun
//! shadow's filter (`render.shadow.filter`, default `pcf3x3`) and its cascades
//! (`render.shadow.directional.*`: `cascades` 4, `distance` 150, `first_far` 10, `overlap` 0.1,
//! `lambda` 0.75, `resolution` 2048) and contact shadows (`render.shadow.contact`, on, with
//! `length` 0.3, `steps` 16, `thickness` 0.1; written `contact: false`, or a section of the
//! numbers with an optional `on`), the ambient occlusion (`render.post.ao`, default `off`), and the
//! names of the render layers (`render.layer_names`, layer 0 always `default`). Each project sets its own; the renderer resolves them
//! against the device (`atlas_render::aa`). `render.shader.*` is for the materials with a surface
//! of their own (SH-5): the features they may use (`features`, default `all`) and the most
//! shaders (`variant_budget` 64) and pipelines (`pipeline_budget` 256) of a type.
//!
//! ```text
//! //! atlas settings 1
//! { render: { layer_names: "hud, minimap", aa: { mode: "fxaa", sharpen: 0.2 }, scale: 0.75,
//!             shadow: { filter: "disk16", directional: { cascades: 2, distance: 80 },
//!                       contact: { length: 0.5, steps: 24 } } } }
//! ```

use std::path::Path;

use atlas_core::{err, AtlasError, Result};
use atlas_reflect::Value;

use crate::errors::BAD_RENDER_SETTING;
use crate::manifest::Manifest;
use crate::settings::{parse_settings, read_settings};

/// The section of the settings that holds the render settings.
const RENDER: &str = "render"; // fixed: the settings key prefix of the renderer
/// The anti-aliasing section, under [`RENDER`].
const AA: &str = "aa"; // fixed: the settings key of anti-aliasing
/// The shadow section, under [`RENDER`].
const SHADOW: &str = "shadow"; // fixed: the settings key of the shadow settings
/// The sun's cascades section, under [`SHADOW`].
const DIRECTIONAL: &str = "directional"; // fixed: the settings key of the sun's cascades
/// The sun's contact shadows, under [`SHADOW`]: `true`, `false` or a section of their numbers.
const CONTACT: &str = "contact"; // fixed: the settings key of the sun's contact shadows

/// The section of the passes after the scene's light, under [`RENDER`].
const POST: &str = "post"; // fixed: the settings key of the post-processing
/// The section of the materials' shaders, under [`RENDER`].
const SHADER: &str = "shader"; // fixed: the settings key of the shader settings

/// The render settings of a project, validated: the names are ones the engine knows.
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectRender {
    /// One of [`ProjectRender::AA_MODES`].
    pub aa_mode: &'static str,
    /// Samples per pixel with MSAA: 1, 2, 4 or 8.
    pub msaa_samples: u32,
    /// Sharpener strength, 0 to 1.
    pub sharpen: f64,
    /// Render size over display size, 0.25 to 1.
    pub scale: f64,
    /// One of [`ProjectRender::SHADOW_FILTERS`].
    pub shadow_filter: &'static str,
    /// Cascades of the sun's shadow, 1 to 4 (`render.shadow.directional.cascades`).
    pub shadow_cascades: u32,
    /// How far the sun's shadow reaches, 10 to 5000 metres.
    pub shadow_distance: f64,
    /// Where the first cascade ends, 1 to 200 metres, below the distance with more than one.
    pub shadow_first_far: f64,
    /// The part of a cascade the next one starts before it ends, 0 to 0.5.
    pub shadow_overlap: f64,
    /// The split scheme after the first cascade, 0 (uniform) to 1 (logarithmic).
    pub shadow_lambda: f64,
    /// Texels on the side of each cascade's map, 512 to 8192.
    pub shadow_resolution: u32,
    /// The sun's contact shadows are drawn (`render.shadow.contact`).
    pub shadow_contact: bool,
    /// How far the contact ray reaches toward the sun, 0.01 to 2 metres.
    pub shadow_contact_length: f64,
    /// Depth samples along the contact ray, 4 to 64.
    pub shadow_contact_steps: u32,
    /// How deep a depth-buffer surface is assumed to be, 0.005 to 1 metres.
    pub shadow_contact_thickness: f64,
    /// One of [`ProjectRender::AO_MODES`] (`render.post.ao`).
    pub ao: &'static str,
    /// The names of the render layers: name `k` is layer `k`, the first always `default`
    /// (`render.layer_names`).
    pub layer_names: Vec<String>,
    /// The features an option of a material type may need (`render.shader.features`); `None` for
    /// every one.
    pub shader_features: Option<Vec<String>>,
    /// One of [`ProjectRender::SHADER_PENDING`] (`render.shader.pending`).
    pub shader_pending: &'static str,
    /// The most shaders of a material type, 1 to 2048 (`render.shader.variant_budget`).
    pub shader_variants: u32,
    /// The most pipelines of a material type, 6 to 16384 (`render.shader.pipeline_budget`).
    pub shader_pipelines: u32,
}

impl ProjectRender {
    /// The anti-aliasing modes, as `atlas_render::AaMode` names them.
    pub const AA_MODES: [&'static str; 5] = ["none", "fxaa", "msaa", "smaa", "taa"]; // fixed: atlas_render::AaMode::ALL
    /// The shadow filters, as `atlas_render::ShadowFilter` names them.
    pub const SHADOW_FILTERS: [&'static str; 3] = ["hard", "pcf3x3", "disk16"]; // fixed: atlas_render::ShadowFilter::ALL
    /// The ambient occlusions, as `atlas_render::AoMode` names them.
    pub const AO_MODES: [&'static str; 2] = ["off", "cheap"]; // fixed: atlas_render::AoMode::ALL
    /// What is drawn while pipelines are made, as `atlas_render::Pending` names them.
    pub const SHADER_PENDING: [&'static str; 3] = ["ubershader", "skip", "placeholder"]; // fixed: atlas_render::Pending::ALL
    /// What `render.shader.features` says for every feature.
    pub const EVERY_FEATURE: &'static str = "all"; // fixed: the default of the setting
    /// The name of layer 0.
    const DEFAULT_LAYER: &'static str = "default"; // fixed: the layer of an entity that names none
    /// How many render layers there are.
    const LAYERS: usize = 32; // fixed: the bits of a layer mask
    /// The sample counts.
    const SAMPLES: [u64; 4] = [1, 2, 4, 8]; // fixed: the counts a GPU offers
}

impl Default for ProjectRender {
    /// MSAA with 4 samples, no sharpening, full size and 3x3 PCF; four cascades of 2048 over
    /// 150 metres, the first ending at 10, overlapping by a tenth, lambda 0.75 (as
    /// `atlas_render::SunShadow::default`); contact shadows on, 16 steps over 0.3 metres, 0.1
    /// thick (as `atlas_render::ContactShadow::default`); no ambient occlusion; every shader feature, 64 shaders and
    /// 256 pipelines of a material type (as `atlas_shader::Budget::default`).
    fn default() -> Self {
        Self {
            aa_mode: "msaa",
            msaa_samples: 4,
            sharpen: 0.0,
            scale: 1.0,
            shadow_filter: "pcf3x3",
            shadow_cascades: 4,
            shadow_distance: 150.0,
            shadow_first_far: 10.0,
            shadow_overlap: 0.1,
            shadow_lambda: 0.75,
            shadow_resolution: 2048,
            shadow_contact: true,
            shadow_contact_length: 0.3,
            shadow_contact_steps: 16,
            shadow_contact_thickness: 0.1,
            ao: Self::AO_MODES[0],
            layer_names: vec![Self::DEFAULT_LAYER.to_owned()],
            shader_features: None,
            shader_pending: Self::SHADER_PENDING[0],
            shader_variants: 64,
            shader_pipelines: 256,
        }
    }
}

/// The section `name` of `value`: `None` when absent, an error naming `key` when it is not a
/// struct.
pub(crate) fn section<'a>(
    value: &'a Value,
    name: &str,
    key: &str,
    bad: &dyn Fn(&str, &str) -> AtlasError,
) -> Result<Option<&'a Value>> {
    match value.field(name) {
        None => Ok(None),
        Some(s @ Value::Struct(_)) => Ok(Some(s)),
        Some(_) => Err(bad(key, "it must be a struct of settings")),
    }
}

/// A number of the settings (a whole number counts; a negative one, an `Int`, is never in a
/// render range and is refused like text).
pub(crate) fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Float(x) => Some(*x),
        Value::UInt(n) => Some(*n as f64),
        _ => None,
    }
}

/// The name of `known` that `value` is.
pub(crate) fn one_of(value: &Value, known: &[&'static str]) -> Option<&'static str> {
    let Value::Str(name) = value else {
        return None;
    };
    known.iter().copied().find(|k| k == name)
}

/// The render settings of the settings text `text` (read from `file`): the defaults
/// ([`ProjectRender::default`]) with each key that is set.
///
/// # Errors
/// The parse error of the settings document; `ATL-PROJECT-0028` naming the key when `render`,
/// `render.aa`, `render.post`, `render.shader`, `render.shadow` or
/// `render.shadow.directional` is not a struct, a name is not one the engine knows, the samples are not 1, 2, 4 or 8, the sharpener is not a number from 0
/// to 1, the scale is not a number from 0.25 to 1, a cascade key is out of its range or
/// inconsistent (a first far bound at or past the distance with more than one cascade),
/// `render.shadow.contact` is neither a switch nor a struct, a contact key is out of its
/// range, `render.layer_names` or `render.shader.features` is not a list of names separated by
/// commas, or a budget of `render.shader` is out of its range.
pub fn render_settings_of(file: &str, text: &str) -> Result<ProjectRender> {
    let bad = |key: &str, reason: &str| -> AtlasError {
        err!(BAD_RENDER_SETTING, key = key, file = file, reason = reason)
    };
    let mut out = ProjectRender::default();
    let document = parse_settings(file, text)?;
    let Some(render) = section(&document.value, RENDER, RENDER, &bad)? else {
        return Ok(out);
    };
    let in_range = |key: &str, value: &Value, (min, max): (f64, f64), reason: &str| {
        number(value)
            .filter(|v| (min..=max).contains(v))
            .ok_or_else(|| bad(key, reason))
    };
    if let Some(post) = section(render, POST, "render.post", &bad)? {
        if let Some(value) = post.field("ao") {
            out.ao = one_of(value, &ProjectRender::AO_MODES)
                .ok_or_else(|| bad("render.post.ao", "it must be off or cheap"))?;
        }
    }
    if let Some(aa) = section(render, AA, "render.aa", &bad)? {
        if let Some(value) = aa.field("mode") {
            out.aa_mode = one_of(value, &ProjectRender::AA_MODES).ok_or_else(|| {
                bad(
                    "render.aa.mode",
                    "it must be one of none, fxaa, msaa, smaa, taa",
                )
            })?;
        }
        if let Some(value) = aa.field("msaa_samples") {
            let n = match value {
                Value::UInt(n) => Some(*n),
                _ => None,
            };
            out.msaa_samples = n
                .filter(|n| ProjectRender::SAMPLES.contains(n))
                .and_then(|n| u32::try_from(n).ok())
                .ok_or_else(|| bad("render.aa.msaa_samples", "it must be 1, 2, 4 or 8"))?;
        }
        if let Some(value) = aa.field("sharpen") {
            out.sharpen = in_range(
                "render.aa.sharpen",
                value,
                (0.0, 1.0),
                "it must be a number from 0 (off) to 1",
            )?;
        }
    }
    if let Some(value) = render.field("layer_names") {
        out.layer_names = layer_names(value).ok_or_else(|| {
            bad(
                "render.layer_names",
                "it must be a text of up to 31 different names separated by commas, each of \
                 lowercase letters, digits, `_` and `-` and not starting with a digit",
            )
        })?;
    }
    if let Some(value) = render.field("scale") {
        out.scale = in_range(
            "render.scale",
            value,
            (0.25, 1.0),
            "it must be a number from 0.25 to 1",
        )?;
    }
    if let Some(shader) = section(render, SHADER, "render.shader", &bad)? {
        read_shader(shader, &mut out, &bad)?;
    }
    if let Some(shadow) = section(render, SHADOW, "render.shadow", &bad)? {
        if let Some(value) = shadow.field("filter") {
            out.shadow_filter = one_of(value, &ProjectRender::SHADOW_FILTERS).ok_or_else(|| {
                bad(
                    "render.shadow.filter",
                    "it must be one of hard, pcf3x3, disk16",
                )
            })?;
        }
        if let Some(directional) = section(shadow, DIRECTIONAL, "render.shadow.directional", &bad)?
        {
            read_cascades(directional, &mut out, &bad)?;
        }
        match shadow.field(CONTACT) {
            None => {}
            Some(Value::Bool(on)) => out.shadow_contact = *on,
            Some(contact @ Value::Struct(_)) => read_contact(contact, &mut out, &bad)?,
            Some(_) => {
                return Err(bad(
                    "render.shadow.contact",
                    "it must be true, false or a struct of contact shadow settings",
                ))
            }
        }
    }
    Ok(out)
}

/// The render layers `value` names after `default` (which it may name first), or `None` when it
/// is not such a list.
fn layer_names(value: &Value) -> Option<Vec<String>> {
    let Value::Str(text) = value else {
        return None;
    };
    let mut names = vec![ProjectRender::DEFAULT_LAYER.to_owned()];
    let listed = text.split(',').map(str::trim).filter(|n| !n.is_empty());
    for (at, name) in listed.enumerate() {
        if at == 0 && name == ProjectRender::DEFAULT_LAYER {
            continue;
        }
        let valid = name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
            && !name.starts_with(|c: char| c.is_ascii_digit());
        if !valid || names.len() >= ProjectRender::LAYERS || names.iter().any(|n| n == name) {
            return None;
        }
        names.push(name.to_owned());
    }
    Some(names)
}

/// The settings of the materials' shaders of the section `render.shader` into `out`.
///
/// # Errors
/// `ATL-PROJECT-0028` naming the key for a value of the wrong kind or out of its range.
fn read_shader(
    shader: &Value,
    out: &mut ProjectRender,
    bad: &dyn Fn(&str, &str) -> AtlasError,
) -> Result<()> {
    if let Some(value) = shader.field("features") {
        let reason = "it must be `all`, or a text of names separated by commas, each of \
                      lowercase letters, digits and `_`; an empty one allows none";
        let Value::Str(text) = value else {
            return Err(bad("render.shader.features", reason));
        };
        let listed = text.split(',').map(str::trim).filter(|n| !n.is_empty());
        let names: Vec<String> = listed.map(str::to_owned).collect();
        let is_name = |n: &String| {
            n.bytes()
                .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_'))
        };
        let every = names.iter().any(|n| n == ProjectRender::EVERY_FEATURE);
        if !names.iter().all(is_name) || (every && names.len() > 1) {
            return Err(bad("render.shader.features", reason));
        }
        out.shader_features = (!every).then_some(names);
    }
    if let Some(value) = shader.field("pending") {
        let reason = "it must be `ubershader`, `skip` or `placeholder`";
        out.shader_pending = one_of(value, &ProjectRender::SHADER_PENDING)
            .ok_or_else(|| bad("render.shader.pending", reason))?;
    }
    let budgets: [(&str, (u64, u64), &str, &mut u32); 2] = [
        (
            "variant_budget",
            (1, 2048),
            "it must be a whole number from 1 to 2048",
            &mut out.shader_variants,
        ),
        (
            "pipeline_budget",
            (6, 16384),
            "it must be a whole number from 6 to 16384",
            &mut out.shader_pipelines,
        ),
    ];
    for (name, (min, max), reason, slot) in budgets {
        if let Some(value) = shader.field(name) {
            let n = match value {
                Value::UInt(n) => Some(*n),
                _ => None,
            };
            *slot = n
                .filter(|n| (min..=max).contains(n))
                .and_then(|n| u32::try_from(n).ok())
                .ok_or_else(|| bad(&format!("render.shader.{name}"), reason))?;
        }
    }
    Ok(())
}

/// The sun's contact shadows of the section `render.shadow.contact` into `out`: a section turns
/// them on unless its `on` is false.
///
/// # Errors
/// `ATL-PROJECT-0028` naming the key for a value of the wrong kind or out of its range.
fn read_contact(
    contact: &Value,
    out: &mut ProjectRender,
    bad: &dyn Fn(&str, &str) -> AtlasError,
) -> Result<()> {
    let key = |name: &str| format!("render.shadow.contact.{name}");
    out.shadow_contact = match contact.field("on") {
        None => true,
        Some(Value::Bool(on)) => *on,
        Some(_) => return Err(bad(&key("on"), "it must be true or false")),
    };
    if let Some(value) = contact.field("steps") {
        let n = match value {
            Value::UInt(n) => Some(*n),
            _ => None,
        };
        out.shadow_contact_steps = n
            .filter(|n| (4..=64).contains(n))
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| bad(&key("steps"), "it must be a whole number from 4 to 64"))?;
    }
    let reals: [(&str, (f64, f64), &str, &mut f64); 2] = [
        (
            "length",
            (0.01, 2.0),
            "it must be a number from 0.01 to 2 (metres)",
            &mut out.shadow_contact_length,
        ),
        (
            "thickness",
            (0.005, 1.0),
            "it must be a number from 0.005 to 1 (metres)",
            &mut out.shadow_contact_thickness,
        ),
    ];
    for (name, (min, max), reason, slot) in reals {
        if let Some(value) = contact.field(name) {
            *slot = number(value)
                .filter(|v| (min..=max).contains(v))
                .ok_or_else(|| bad(&key(name), reason))?;
        }
    }
    Ok(())
}

/// The sun's cascades of the section `render.shadow.directional` into `out`.
///
/// # Errors
/// `ATL-PROJECT-0028` naming the key for a value of the wrong kind or out of its range, or a
/// first far bound at or past the distance with more than one cascade.
fn read_cascades(
    directional: &Value,
    out: &mut ProjectRender,
    bad: &dyn Fn(&str, &str) -> AtlasError,
) -> Result<()> {
    let key = |name: &str| format!("render.shadow.directional.{name}");
    let whole = |name: &str, (min, max): (u64, u64), reason: &str| -> Result<Option<u32>> {
        let Some(value) = directional.field(name) else {
            return Ok(None);
        };
        let n = match value {
            Value::UInt(n) => Some(*n),
            _ => None,
        };
        n.filter(|n| (min..=max).contains(n))
            .and_then(|n| u32::try_from(n).ok())
            .map(Some)
            .ok_or_else(|| bad(&key(name), reason))
    };
    let real = |name: &str, (min, max): (f64, f64), reason: &str| -> Result<Option<f64>> {
        let Some(value) = directional.field(name) else {
            return Ok(None);
        };
        number(value)
            .filter(|v| (min..=max).contains(v))
            .map(Some)
            .ok_or_else(|| bad(&key(name), reason))
    };
    if let Some(n) = whole("cascades", (1, 4), "it must be a whole number from 1 to 4")? {
        out.shadow_cascades = n;
    }
    if let Some(n) = whole(
        "resolution",
        (512, 8192),
        "it must be a whole number from 512 to 8192",
    )? {
        out.shadow_resolution = n;
    }
    let reals: [(&str, (f64, f64), &str, &mut f64); 4] = [
        (
            "distance",
            (10.0, 5000.0),
            "it must be a number from 10 to 5000 (metres)",
            &mut out.shadow_distance,
        ),
        (
            "first_far",
            (1.0, 200.0),
            "it must be a number from 1 to 200 (metres)",
            &mut out.shadow_first_far,
        ),
        (
            "overlap",
            (0.0, 0.5),
            "it must be a number from 0 to 0.5",
            &mut out.shadow_overlap,
        ),
        (
            "lambda",
            (0.0, 1.0),
            "it must be a number from 0 (uniform) to 1 (logarithmic)",
            &mut out.shadow_lambda,
        ),
    ];
    for (name, range, reason, slot) in reals {
        if let Some(v) = real(name, range, reason)? {
            *slot = v;
        }
    }
    if out.shadow_cascades > 1 && out.shadow_first_far >= out.shadow_distance {
        return Err(bad(
            &key("first_far"),
            "it must be below render.shadow.directional.distance when there is more than one cascade",
        ));
    }
    Ok(())
}

/// The render settings of the project in `dir`: [`render_settings_of`] over its settings
/// document, or the defaults when the project has no settings file.
///
/// # Errors
/// `ATL-PROJECT-0005` when the settings file exists but cannot be read; the errors of
/// [`render_settings_of`].
pub fn render_settings(dir: &Path, manifest: &Manifest) -> Result<ProjectRender> {
    match read_settings(dir, manifest)? {
        Some(text) => render_settings_of(&manifest.settings, &text),
        None => Ok(ProjectRender::default()),
    }
}

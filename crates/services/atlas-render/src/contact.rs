//! Contact shadows for the sun (shadows-and-global-lighting LG-3b, the contact part of S1): a
//! short ray from each lit pixel toward the sun, marched through a depth prepass of the opaque
//! scene, restores the contact a cascade texel is too coarse to hold (a plank on a floor, a foot
//! on the ground).
//!
//! While they are on and the frame draws the sun's shadow, the frame graph gains a
//! `depth-prepass` pass that draws the opaque runs (not the masked or blended ones) into a
//! single-sample `Depth32Float` texture at the scene's size (`contact-depth`, reversed, cleared
//! to 0); the lit shaders read it with `textureLoad`, so MSAA does not matter. Off, there is no
//! prepass (unless the ambient occlusion draws it, [`crate::ao`]), the shaders skip the ray (`contact.x` is 0) and the frame is the one of before, bit
//! for bit. The ray starts one and a half pixels above the receiver along its normal (a pixel's
//! world size at the receiver's depth, so a lit floor never shadows itself at any angle), takes
//! [`ContactShadow::steps`] samples toward the sun over [`ContactShadow::length`], projects each
//! with the camera and calls the point occluded when the depth buffer's surface is nearer than
//! it by less than [`ContactShadow::thickness`], compared in view distance ([`linear_depth`]:
//! with reverse-Z and an infinite far plane the view distance is `near / depth`). The darker of
//! the map's shadow and the ray's wins; the ray's fades out over the last tenth of the screen
//! toward its edges. The functions here are the CPU twins of the shader's.

use atlas_config::{Apply, Config, Scope, Spec};
use atlas_core::{err, AtlasError, Result};
use atlas_math::{Real, Vec3};
use atlas_rhi::{
    BindGroup, BindLayout, BlendMode, Buffer, CullMode, DepthAttachment, DepthLoad, DepthMode,
    Frame, Gpu, PassTiming, PipelineDesc, PipelineState, PrimitiveTopology, RenderPassDesc,
    RenderPipeline, Texture, TextureFormat, TextureUsage,
};

use crate::errors::CASCADE_SETTING;
use crate::lighting::{GLOBALS_FLOATS, SKY_FLOATS};
use crate::lit::{depth_group, depth_layout, vertex_layouts};
use crate::pass_off::PassesOff;
use crate::plan::{DEPTH_CLEAR, DEPTH_FORMAT};
use crate::shaders::{self, Program};
use crate::Camera;

/// How the sun's contact shadows are drawn ([`crate::Renderer::set_contact_shadow`]): the
/// starting values are Bevy's (16 steps, 0.1 and 0.3; design section 14, LG-3b).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContactShadow {
    /// How far the ray reaches toward the sun, metres, 0.01 to 2
    /// (`render.shadow.contact.length`).
    pub length: f32,
    /// Depth samples along the ray, 4 to 64 (`render.shadow.contact.steps`).
    pub steps: u32,
    /// How deep a surface of the depth buffer is assumed to be, metres, 0.005 to 1: a ray point
    /// farther behind it than this passes behind the object (`render.shadow.contact.thickness`).
    pub thickness: f32,
}

impl Default for ContactShadow {
    /// 16 samples over 30 cm, surfaces 10 cm thick.
    fn default() -> Self {
        Self {
            length: 0.3,
            steps: 16,
            thickness: 0.1,
        }
    }
}

/// The range of the ray's length, metres.
const LENGTH: (f32, f32) = (0.01, 2.0); // fixed: design section 10, render.shadow.contact.length
/// The range of the samples along the ray.
const STEPS: (u32, u32) = (4, 64); // fixed: design section 10, render.shadow.contact.steps
/// The range of the assumed thickness, metres.
const THICKNESS: (f32, f32) = (0.005, 1.0); // fixed: design section 10, render.shadow.contact.thickness

/// `value` kept to `min..=max` (`fallback` for a value that is not a number).
fn clamped(value: f32, (min, max): (f32, f32), fallback: f32) -> f32 {
    if value.is_nan() {
        fallback
    } else {
        value.clamp(min, max)
    }
}

impl ContactShadow {
    /// The settings kept to their ranges (length 0.01 to 2, steps 4 to 64, thickness 0.005 to
    /// 1; a value that is not a number takes the default) and one warning (`ATL-RENDER-0017`)
    /// for each value that changed, in that order.
    #[must_use]
    pub fn resolved(&self) -> (Self, Vec<AtlasError>) {
        let d = Self::default();
        let out = Self {
            length: clamped(self.length, LENGTH, d.length),
            steps: self.steps.clamp(STEPS.0, STEPS.1),
            thickness: clamped(self.thickness, THICKNESS, d.thickness),
        };
        let mut warnings = Vec::new();
        let mut warn = |name: &str, requested: String, used: String| {
            warnings.push(err!(
                CASCADE_SETTING,
                what = format!("render.shadow.contact.{name}"),
                requested = requested,
                used = used
            ));
        };
        if out.length.to_bits() != self.length.to_bits() {
            warn("length", self.length.to_string(), out.length.to_string());
        }
        if out.steps != self.steps {
            warn("steps", self.steps.to_string(), out.steps.to_string());
        }
        if out.thickness.to_bits() != self.thickness.to_bits() {
            warn(
                "thickness",
                self.thickness.to_string(),
                out.thickness.to_string(),
            );
        }
        (out, warnings)
    }
}

/// The view distance of the reversed depth `depth` for a camera whose near plane is `near`
/// (an infinite far plane: depth is `near / distance`): `near` at depth 1, infinitely far
/// (`f32::MAX`) at the cleared depth 0 or below. The shader's `linear_depth`.
#[must_use]
pub fn linear_depth(depth: f32, near: f32) -> f32 {
    if depth <= 0.0 {
        f32::MAX
    } else {
        near / depth
    }
}

/// The view distance of the reversed depth `depth` for a parallel view between `near` and
/// `far`: depth falls linearly from 1 to 0. The shader's `linear_depth` of such a view.
#[must_use]
pub fn ortho_depth(depth: f32, near: f32, far: f32) -> f32 {
    near + (1.0 - depth) * (far - near)
}

/// The points the ray of `settings` samples from `start` toward the light (`toward_light`, any
/// length): [`ContactShadow::steps`] points evenly spaced, the last at [`ContactShadow::length`];
/// none for a direction of zero length. The shader's loop in `contact_shadow`.
#[must_use]
pub fn contact_ray(start: Vec3, toward_light: Vec3, settings: &ContactShadow) -> Vec<Vec3> {
    let Some(unit) = toward_light.try_normalize() else {
        return Vec::new();
    };
    let steps = settings.steps.max(1);
    // through f64: `f32` has no exact `From<u32>`
    let step = Real::from(settings.length) / f64::from(steps) as Real;
    (1..=steps)
        .map(|i| start + unit * (step * f64::from(i) as Real))
        .collect()
}

/// Floats the contact shadows add after the globals: `contact` (on, steps, length, thickness)
/// and `contact_view` (the camera's near plane, the height of the view one metre ahead, the far
/// plane of a parallel view and whether the view is one).
pub(crate) const CONTACT_FLOATS: usize = 8; // fixed: GPU uniform layout (two vec4)

/// Where the camera's part ([`view_floats`]) starts among the contact floats.
pub(crate) const CONTACT_VIEW: usize = 4; // fixed: GPU uniform layout (`contact_view`)

/// Floats of the whole globals uniform block: the contact shadows, then the sky last.
pub(crate) const UNIFORM_FLOATS: usize = GLOBALS_FLOATS + CONTACT_FLOATS + SKY_FLOATS; // fixed: GPU uniform layout

/// The contact floats of a frame: all zero when `settings` is `None`, which the shaders read as
/// "no contact shadow" without reading the prepass.
pub(crate) fn contact_floats(
    settings: Option<&ContactShadow>,
    camera: &Camera,
) -> [f32; CONTACT_FLOATS] {
    let Some(s) = settings else {
        return [0.0; CONTACT_FLOATS];
    };
    #[expect(
        clippy::cast_precision_loss,
        reason = "shader parameters are f32; the steps are at most 64"
    )]
    let steps = s.steps as f32;
    let [near, height, far, parallel] = view_floats(camera);
    [
        1.0,
        steps,
        s.length,
        s.thickness,
        near,
        height,
        far,
        parallel,
    ]
}

/// What the shaders need of `camera` to read the prepass (`contact_view`): the near plane, the
/// height of the view one metre ahead, the far plane of a parallel view and whether it is one.
pub(crate) fn view_floats(camera: &Camera) -> [f32; CONTACT_FLOATS - CONTACT_VIEW] {
    let parallel = camera.ortho_height.is_some();
    let height = camera
        .ortho_height
        .unwrap_or_else(|| 2.0 * (camera.fov_y * 0.5).tan());
    #[expect(
        clippy::cast_possible_truncation,
        reason = "shader parameters are f32; the values are small"
    )]
    [
        camera.near as f32,
        height as f32,
        if parallel {
            camera.ortho_far() as f32
        } else {
            0.0
        },
        if parallel { 1.0 } else { 0.0 },
    ]
}

/// The `f64` written as the shortest decimal of `value` (0.3, not 0.30000001192092896): a
/// spec's default and range as the settings reference shows them.
pub(crate) fn decimal(value: f32) -> f64 {
    value.to_string().parse().unwrap_or(f64::from(value))
}

/// The specs of the sun's contact shadows (`render.shadow.contact` and its three numbers),
/// defaults from [`ContactShadow::default`].
pub(crate) fn contact_specs() -> Vec<Spec> {
    let d = ContactShadow::default();
    let spec = |key: &'static str, default: f64, (min, max): (f64, f64), doc: &'static str| {
        Spec::new(key, default)
            .range(min, max)
            .scope(Scope::Engine)
            .apply(Apply::Restart)
            .doc(doc)
    };
    vec![
        Spec::new("render.shadow.contact", true)
            .scope(Scope::Engine)
            .apply(Apply::Restart)
            .doc("Contact shadows for the sun: a short ray toward it through a depth prepass restores the shadow where thin things touch the ground"),
        spec(
            "render.shadow.contact.length",
            decimal(d.length),
            (decimal(LENGTH.0), decimal(LENGTH.1)),
            "How far the contact ray reaches toward the sun, metres",
        ),
        Spec::new("render.shadow.contact.steps", i64::from(d.steps))
            .range(f64::from(STEPS.0), f64::from(STEPS.1))
            .scope(Scope::Engine)
            .apply(Apply::Restart)
            .doc("Depth samples along the contact ray: more find thinner contacts and cost more"),
        spec(
            "render.shadow.contact.thickness",
            decimal(d.thickness),
            (decimal(THICKNESS.0), decimal(THICKNESS.1)),
            "How deep a surface is assumed to be, metres: a ray passing farther behind it is not shadowed",
        ),
    ]
}

/// The sun's contact shadows `config` asks for (`render.shadow.contact.*`): `None` when
/// `render.shadow.contact` is false; a key that is not set keeps the default. The renderer
/// clamps them ([`ContactShadow::resolved`]).
#[must_use]
pub fn contact_shadow_of(config: &Config) -> Option<ContactShadow> {
    if !config.get_bool("render.shadow.contact").unwrap_or(true) {
        return None;
    }
    let d = ContactShadow::default();
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the specs keep the values in small ranges"
    )]
    let float = |key: &str, default: f32| config.get_float(key).map_or(default, |v| v as f32);
    Some(ContactShadow {
        length: float("render.shadow.contact.length", d.length),
        steps: config
            .get_int("render.shadow.contact.steps")
            .and_then(|v| u32::try_from(v).ok())
            .unwrap_or(d.steps),
        thickness: float("render.shadow.contact.thickness", d.thickness),
    })
}

/// The depth prepass of the contact shadows: its depth-only pipeline over the frame's globals
/// and the texture it fills (one texel until a frame with contact shadows sizes it).
pub(crate) struct DepthPrepass {
    /// `None` when the device refused the pipeline: no contact shadow is drawn.
    pass: Option<(RenderPipeline, BindLayout, BindGroup)>,
    pub(crate) depth: Texture,
}

fn prepass_texture(gpu: &Gpu, (width, height): (u32, u32)) -> Result<Texture> {
    gpu.create_texture(
        "contact depth",
        width.max(1),
        height.max(1),
        DEPTH_FORMAT,
        TextureUsage::RENDER_TARGET | TextureUsage::SAMPLED,
    )
}

impl DepthPrepass {
    /// The prepass pipeline, `off` when the device refuses it, and a one-texel texture.
    /// `buffers` are the globals and the offsets of the blocks.
    pub(crate) fn new(gpu: &Gpu, buffers: (&Buffer, &Buffer), off: &mut PassesOff) -> Result<Self> {
        Ok(Self {
            pass: off.optional("the contact shadows", Self::pipeline(gpu, buffers))?,
            depth: prepass_texture(gpu, (1, 1))?,
        })
    }

    /// Binds the globals and the offsets of the blocks again: one of them was replaced.
    pub(crate) fn rebind(
        &mut self,
        gpu: &Gpu,
        (globals, offsets): (&Buffer, &Buffer),
    ) -> Result<()> {
        if let Some((_, layout, group)) = &mut self.pass {
            *group = depth_group(gpu, layout, globals, offsets)?;
        }
        Ok(())
    }

    /// Whether the device took the pipeline.
    pub(crate) fn works(&self) -> bool {
        self.pass.is_some()
    }

    /// The prepass pipeline (the camera's view, reversed depth written, no culling so a mirrored
    /// or double-sided instance needs no other pipeline) and its group.
    fn pipeline(
        gpu: &Gpu,
        (globals, offsets): (&Buffer, &Buffer),
    ) -> Result<(RenderPipeline, BindLayout, BindGroup)> {
        let source = shaders::source(Program::Casters)?;
        let source = shaders::for_device(gpu, &source);
        let shader = gpu.create_shader("atlas-render depth prepass", &source)?;
        let layout = depth_layout(gpu)?;
        let pipeline = gpu.create_pipeline_with(
            &PipelineDesc {
                label: "atlas-render depth prepass",
                shader: &shader,
                vertex_entry: "vs_prepass",
                fragment_entry: "fs_shadow",
                vertex_buffers: &vertex_layouts(false),
                color_format: TextureFormat::Rgba8Unorm,
                depth_format: Some(DEPTH_FORMAT),
                topology: PrimitiveTopology::TriangleList,
                cull: CullMode::None,
                uniform_buffers: 0,
                bind_layout: Some(&layout),
                blend: BlendMode::Opaque,
                samples: 1,
            },
            &PipelineState {
                depth: DepthMode::Write.reversed(),
                targets: Some(&[]),
            },
        )?;
        let group = depth_group(gpu, &layout, globals, offsets)?;
        Ok((pipeline, layout, group))
    }

    /// Makes the texture `size` pixels if it is not; `true` when it was replaced (every bind
    /// group that reads it must be made again).
    pub(crate) fn resize(&mut self, gpu: &Gpu, size: (u32, u32)) -> Result<bool> {
        let size = (size.0.max(1), size.1.max(1));
        if (self.depth.width(), self.depth.height()) == size {
            return Ok(false);
        }
        self.depth = prepass_texture(gpu, size)?;
        Ok(true)
    }

    /// Draws the prepass, cleared to the far end, timed into `timing` when given; `draw` binds
    /// the instances and issues the draws of the opaque runs.
    pub(crate) fn render(
        &self,
        gpu: &Gpu,
        frame: &mut Frame,
        timing: Option<&PassTiming<'_>>,
        draw: &dyn Fn(&mut atlas_rhi::RenderPass<'_>),
    ) -> Result<()> {
        let desc = RenderPassDesc {
            colors: &[],
            depth: Some(DepthAttachment {
                texture: &self.depth,
                load: DepthLoad::Clear(DEPTH_CLEAR),
            }),
        };
        let mut pass = match timing {
            Some(timing) => frame.begin_pass_timed(gpu, &desc, timing)?,
            None => frame.begin_pass(gpu, &desc)?,
        };
        if let Some((pipeline, _, group)) = &self.pass {
            pass.set_pipeline(pipeline);
            pass.set_bind_group(group);
            draw(&mut pass);
        }
        Ok(())
    }
}

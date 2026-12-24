//! Cheap ambient occlusion (post-processing PP-4a, `render.post.ao`): corners and contacts darken
//! in the ambient light only, never in the sun's, a local light's or an emission.
//!
//! While it is on, the frame graph gains the `depth-prepass` pass of the contact shadows
//! ([`crate::contact`]; drawn once when both want it) and an `ambient-occlusion` pass after it: one
//! full-screen triangle (`ao.wgsl`) that rebuilds the position and the normal of each pixel from
//! that depth and writes the share of the ambient light that reaches it into a texture of the
//! scene's size. The lit shaders read the texture through a 3x3 filter that takes only the texels
//! of the surface they shade, so what is not in the prepass (a masked or a blended surface) and the
//! edges of MSAA are not darkened by what lies behind them. Off, the default, there is no pass, no
//! texture and no pipeline, and the frame is the one of before, bit for bit.
//!
//! It belongs to the main camera of a frame, whose depth and projection it reads: the cameras of a
//! stack and the views are drawn without it. A device that refuses the pass draws without it, with
//! one warning (`ATL-RENDER-0020`).

use atlas_config::{Apply, Scope, Spec};
use atlas_core::Result;
use atlas_rhi::{
    BindGroup, BindLayout, Binding, BlendMode, Buffer, ColorAttachment, CullMode, DepthMode, Frame,
    Gpu, LoadOp, PassTiming, PipelineDesc, PrimitiveTopology, RenderPassDesc, RenderPipeline,
    Resource, Texture, TextureFormat, TextureUsage,
};

use crate::pass_off::PassesOff;
use crate::plan::reversed_with;
use crate::shaders::{self, Program};

/// The texture of the term: its red channel, 1 where all the ambient light arrives. The engine's
/// smallest colour format that every device filters and draws into; 1 is exact in it.
pub(crate) const FORMAT: TextureFormat = TextureFormat::Rgba8Unorm; // fixed: read by `occluded_share` of shader.wgsl

/// How far a surface still darkens another, metres.
const RADIUS: f64 = 0.5; // tunable: render.post.ao.radius (planned)
/// Depth samples per pixel: more smooth the term and cost more.
const SAMPLES: f64 = 12.0; // tunable: render.post.ao.samples (planned)
/// How strongly the mean of the samples darkens.
const STRENGTH: f64 = 2.0; // tunable: render.post.ao.strength (planned)
/// The sine of the height over the surface below which a sample does not count: it keeps a flat
/// or slightly curved surface from darkening itself.
const BIAS: f64 = 0.08; // tunable: render.post.ao.bias (planned)
/// The radius is at most this part of the height of the view at a pixel's distance, so a surface
/// close to the eye does not read samples all over the picture.
const SCREEN: f64 = 0.2; // tunable: render.post.ao.screen (planned)
/// Pixels the radius covers where the term starts to show; it is whole at four times as many.
const PIXELS: f64 = 2.0; // tunable: render.post.ao.pixels (planned)

/// The values of the `override` constants of `ao.wgsl`.
const CONSTANTS: [(&str, f64); 6] = [
    ("OCCLUSION_RADIUS", RADIUS),
    ("OCCLUSION_SAMPLES", SAMPLES),
    ("OCCLUSION_STRENGTH", STRENGTH),
    ("OCCLUSION_BIAS", BIAS),
    ("OCCLUSION_SCREEN", SCREEN),
    ("OCCLUSION_PIXELS", PIXELS),
]; // fixed: one entry per constant of ao.wgsl

/// The ambient occlusion a project asks for (`render.post.ao`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AoMode {
    /// None: the frame draws exactly as before it existed.
    #[default]
    Off,
    /// One pass over a depth prepass at the scene's size.
    Cheap,
}

impl AoMode {
    /// Every mode, in the order the settings list them.
    pub const ALL: [Self; 2] = [Self::Off, Self::Cheap]; // fixed: one entry per variant

    /// The name the settings use.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Cheap => "cheap",
        }
    }

    /// The mode called `name`.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.name() == name)
    }
}

/// The spec of `render.post.ao`.
pub(crate) fn ao_spec() -> Spec {
    Spec::new("render.post.ao", AoMode::default().name())
        .choices(&AoMode::ALL.map(AoMode::name))
        .scope(Scope::Engine)
        .apply(Apply::Restart)
        .doc("Ambient occlusion: `cheap` darkens the ambient light in corners and where things touch, `off` draws none")
}

/// The ambient occlusion of a renderer: the mode asked for and, while a frame draws it, its pass.
#[derive(Default)]
pub(crate) struct AmbientOcclusion {
    pub(crate) mode: AoMode,
    /// The device refused the pass: it is not asked again.
    refused: bool,
    pass: Option<OcclusionPass>,
}

struct OcclusionPass {
    layout: BindLayout,
    pipeline: RenderPipeline,
    /// The texture of the term and the group that reads the depth it is made from.
    target: Option<(Texture, BindGroup)>,
}

impl AmbientOcclusion {
    /// Whether a frame can draw the term: it is on and its pass is made (here, the first time).
    /// The pass is `off`, with its warning, when the device refuses it.
    pub(crate) fn ready(&mut self, gpu: &Gpu, off: &mut PassesOff) -> Result<bool> {
        if self.mode == AoMode::Off || self.refused {
            return Ok(false);
        }
        if self.pass.is_none() {
            let made =
                shaders::source(Program::Occlusion).and_then(|s| OcclusionPass::new(gpu, &s));
            self.pass = off.optional("the ambient occlusion", made)?;
            self.refused = self.pass.is_none();
        }
        Ok(self.pass.is_some())
    }

    /// Frees the pass and its texture; `true` when there was one (every bind group that reads the
    /// texture must be made again).
    pub(crate) fn release(&mut self) -> bool {
        self.pass.take().is_some()
    }

    /// Makes the texture `size` pixels and binds `depth`, when it is not or `moved` says the depth
    /// was replaced; `true` when the texture was replaced.
    pub(crate) fn fit(
        &mut self,
        gpu: &Gpu,
        (width, height): (u32, u32),
        (globals, depth, moved): (&Buffer, &Texture, bool),
    ) -> Result<bool> {
        let size = (width.max(1), height.max(1));
        let Some(pass) = &mut self.pass else {
            return Ok(false);
        };
        let fits = |t: &(Texture, BindGroup)| (t.0.width(), t.0.height()) == size;
        if !moved && pass.target.as_ref().is_some_and(fits) {
            return Ok(false);
        }
        let usage = TextureUsage::RENDER_TARGET | TextureUsage::SAMPLED | TextureUsage::COPY_SRC;
        let texture = gpu.create_texture("ambient occlusion", size.0, size.1, FORMAT, usage)?;
        let resources = [Resource::Buffer(globals), Resource::Texture(depth)];
        let group = gpu.create_bind_group_for(&pass.layout, &resources)?;
        pass.target = Some((texture, group));
        Ok(true)
    }

    /// The texture of the term; `None` while nothing draws it.
    pub(crate) fn term(&self) -> Option<&Texture> {
        Some(&self.pass.as_ref()?.target.as_ref()?.0)
    }

    /// Draws the term, timed into `timing` when given.
    pub(crate) fn draw(
        &self,
        gpu: &Gpu,
        frame: &mut Frame,
        timing: Option<&PassTiming<'_>>,
    ) -> Result<()> {
        let Some(pass) = &self.pass else {
            return Ok(());
        };
        let Some((texture, group)) = &pass.target else {
            return Ok(());
        };
        let desc = RenderPassDesc {
            colors: &[ColorAttachment {
                texture,
                load: LoadOp::Clear([1.0; 4]),
                resolve: None,
            }],
            depth: None,
        };
        let mut drawing = match timing {
            Some(timing) => frame.begin_pass_timed(gpu, &desc, timing)?,
            None => frame.begin_pass(gpu, &desc)?,
        };
        drawing.set_pipeline(&pass.pipeline);
        drawing.set_bind_group(group);
        drawing.draw(3, 0..1);
        Ok(())
    }

    /// Draws the term with `source` from now on.
    #[cfg(test)]
    pub(crate) fn draw_with(&mut self, gpu: &Gpu, source: &str) -> Result<()> {
        if let Some(pass) = &mut self.pass {
            pass.pipeline = OcclusionPass::new(gpu, source)?.pipeline;
        }
        Ok(())
    }
}

impl OcclusionPass {
    fn new(gpu: &Gpu, source: &str) -> Result<Self> {
        let bindings = [Binding::uniform(0), Binding::depth_texture(14)];
        let layout = gpu.create_bind_layout("atlas-render occlusion", &bindings)?;
        let shader = gpu.create_shader("atlas-render occlusion", source)?;
        let desc = PipelineDesc {
            label: "atlas-render occlusion",
            shader: &shader,
            vertex_entry: "vs_occlusion",
            fragment_entry: "fs_occlusion",
            vertex_buffers: &[],
            color_format: FORMAT,
            depth_format: None,
            topology: PrimitiveTopology::TriangleList,
            cull: CullMode::None,
            uniform_buffers: 0,
            bind_layout: Some(&layout),
            blend: BlendMode::Opaque,
            samples: 1,
        };
        let pipeline = reversed_with(gpu, &desc, DepthMode::Off, &CONSTANTS)?;
        Ok(Self {
            layout,
            pipeline,
            target: None,
        })
    }
}

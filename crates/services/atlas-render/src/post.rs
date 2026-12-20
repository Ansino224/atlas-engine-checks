//! The post chain (anti-aliasing-and-upscaling AA-1 and AA-2): the full-screen passes after the
//! scene when [`crate::aa::ResolvedAa::post_chain`] is on. The scene is drawn in linear light
//! into a 16-bit float target and resolved; `tonemap` applies the [`Grade`] once per pixel into
//! the output format (the overlays are drawn over it with the scene's depth); then FXAA, the
//! sharpener, or a plain bilinear scale bring the picture to the display size. Each pass reads
//! one texture through its own small uniform block (`post.wgsl`).

use atlas_core::Result;
use atlas_rhi::{
    AddressMode, BindGroup, BindLayout, Binding, BlendMode, Buffer, BufferUsage, CullMode,
    DepthMode, FilterMode, Gpu, PipelineDesc, PrimitiveTopology, RenderPass, RenderPipeline,
    Resource, Sampler, SamplerDesc, Texture, TextureFormat,
};

use crate::plan::{reversed, DEPTH_FORMAT};
use crate::renderer::bytes;
use crate::tonemap::exposure_scale;
use crate::Grade;

/// The lit shader's tone curves, then the post passes.
const POST_SHADER: &str = concat!(include_str!("shader.wgsl"), include_str!("post.wgsl"));
/// Floats of one pass's uniform block: the grade and source texel, then the parameters.
const POST_FLOATS: usize = 8; // fixed: GPU uniform layout of `Post` in post.wgsl

/// One full-screen pass of the chain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stage {
    /// Exposure and tone curve over the resolved scene.
    Tonemap,
    /// The FXAA-class filter.
    Fxaa,
    /// The contrast-adaptive sharpener.
    Sharpen,
    /// A bilinear copy to the display size.
    Scale,
}

impl Stage {
    /// Every stage, in the order of their uniform blocks.
    const ALL: [Self; 4] = [Self::Tonemap, Self::Fxaa, Self::Sharpen, Self::Scale]; // fixed: one entry per variant

    /// The name of its pass in the frame graph.
    pub(crate) fn pass_name(self) -> &'static str {
        match self {
            Self::Tonemap => "tonemap",
            Self::Fxaa => "aa.fxaa",
            Self::Sharpen => "aa.sharpen",
            Self::Scale => "aa.scale",
        }
    }

    /// The stage whose pass is called `name`.
    pub(crate) fn from_pass(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.pass_name() == name)
    }

    fn index(self) -> usize {
        match self {
            Self::Tonemap => 0,
            Self::Fxaa => 1,
            Self::Sharpen => 2,
            Self::Scale => 3,
        }
    }

    fn entry(self) -> &'static str {
        match self {
            Self::Tonemap => "fs_tonemap",
            Self::Fxaa => "fs_fxaa",
            Self::Sharpen => "fs_sharpen",
            Self::Scale => "fs_scale",
        }
    }
}

/// What one pass reads: the grade, the size of its source, whether its output has the same size,
/// and the sharpening strength.
#[derive(Clone, Copy, Debug)]
pub(crate) struct StageInput {
    pub(crate) grade: Grade,
    pub(crate) source: (u32, u32),
    pub(crate) same_size: bool,
    pub(crate) sharpen: f32,
}

/// The pipelines, sampler and uniform blocks of the chain.
pub(crate) struct PostChain {
    layout: BindLayout,
    sampler: Sampler,
    params: Vec<Buffer>,
    pipelines: Vec<RenderPipeline>,
}

impl PostChain {
    /// The chain for an output of `color_format`: the tone-map pass draws into `samples`
    /// samples per pixel beside the scene's depth, the others into one sample without depth.
    ///
    /// # Errors
    /// `ATL-RHI-0003` or `ATL-RHI-0005` if the shader or a pipeline is rejected.
    pub(crate) fn new(gpu: &Gpu, color_format: TextureFormat, samples: u32) -> Result<Self> {
        let layout = gpu.create_bind_layout(
            "atlas-render post",
            &[
                Binding::uniform(20),
                Binding::texture(21),
                Binding::sampler(22),
            ],
        )?;
        let shader = gpu.create_shader("atlas-render post", POST_SHADER)?;
        let mut pipelines = Vec::new();
        for stage in Stage::ALL {
            let tonemap = stage == Stage::Tonemap;
            let desc = PipelineDesc {
                label: stage.pass_name(),
                shader: &shader,
                vertex_entry: "vs_full",
                fragment_entry: stage.entry(),
                vertex_buffers: &[],
                color_format,
                depth_format: tonemap.then_some(DEPTH_FORMAT),
                topology: PrimitiveTopology::TriangleList,
                cull: CullMode::None,
                uniform_buffers: 0,
                bind_layout: Some(&layout),
                blend: BlendMode::Opaque,
                samples: if tonemap { samples } else { 1 },
            };
            pipelines.push(reversed(gpu, &desc, DepthMode::Off)?);
        }
        let params = Stage::ALL
            .iter()
            .map(|_| gpu.create_buffer_with("post", BufferUsage::UNIFORM, &[0; POST_FLOATS * 4]))
            .collect();
        Ok(Self {
            layout,
            sampler: gpu.create_sampler(&SamplerDesc::new(FilterMode::Linear, AddressMode::Clamp)),
            params,
            pipelines,
        })
    }

    /// Writes the uniform block of `stage`.
    pub(crate) fn write(&self, gpu: &Gpu, stage: Stage, input: StageInput) {
        let (w, h) = input.source;
        #[expect(
            clippy::cast_precision_loss,
            reason = "texture sides are far below 2^24"
        )]
        let texel = [1.0 / w.max(1) as f32, 1.0 / h.max(1) as f32];
        let floats = [
            exposure_scale(input.grade.exposure_ev),
            input.grade.shader_curve(),
            texel[0],
            texel[1],
            input.sharpen,
            if input.same_size { 1.0 } else { 0.0 },
            0.0,
            0.0,
        ];
        if let Some(buffer) = self.params.get(stage.index()) {
            gpu.write_buffer(buffer, 0, &bytes(&floats));
        }
    }

    /// The bind group of `stage` reading `source`.
    ///
    /// # Errors
    /// The errors of the bind group (a source that cannot be sampled).
    pub(crate) fn group(&self, gpu: &Gpu, stage: Stage, source: &Texture) -> Result<BindGroup> {
        let params = self.params.get(stage.index()).ok_or_else(|| {
            atlas_core::AtlasError::Internal("a post stage has no uniform block".into())
        })?;
        gpu.create_bind_group_for(
            &self.layout,
            &[
                Resource::Buffer(params),
                Resource::Texture(source),
                Resource::Sampler(&self.sampler),
            ],
        )
    }

    /// Draws `stage` with `group` (from [`PostChain::group`]).
    pub(crate) fn draw(&self, pass: &mut RenderPass<'_>, stage: Stage, group: &BindGroup) {
        if let Some(pipeline) = self.pipelines.get(stage.index()) {
            pass.set_pipeline(pipeline);
            pass.set_bind_group(group);
            pass.draw(3, 0..1);
        }
    }
}

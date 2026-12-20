//! The gradient sky pipeline (see `sky.wgsl`): drawn at the start of the scene pass when the
//! scene lighting is on, so the meshes, the grid and the overlays land on it.

use atlas_core::Result;
use atlas_rhi::{
    BindGroup, BlendMode, Buffer, CullMode, DepthMode, Gpu, PipelineDesc, PrimitiveTopology,
    RenderPass, RenderPipeline, TextureFormat,
};

use crate::plan::{reversed, DEPTH_FORMAT};

/// The lit shader's globals and tone curves, then the sky's entry points.
const SKY_SHADER: &str = concat!(include_str!("shader.wgsl"), include_str!("sky.wgsl"));

pub(crate) struct SkyDrawer {
    pipeline: RenderPipeline,
    bind_group: BindGroup,
}

impl SkyDrawer {
    pub(crate) fn new(
        gpu: &Gpu,
        globals: &Buffer,
        color_format: TextureFormat,
        samples: u32,
    ) -> Result<Self> {
        let shader = gpu.create_shader("atlas-render sky", SKY_SHADER)?;
        let pipeline = reversed(
            gpu,
            &PipelineDesc {
                label: "atlas-render sky",
                shader: &shader,
                vertex_entry: "vs_sky",
                fragment_entry: "fs_sky",
                vertex_buffers: &[],
                color_format,
                depth_format: Some(DEPTH_FORMAT),
                topology: PrimitiveTopology::TriangleList,
                cull: CullMode::None,
                uniform_buffers: 1,
                bind_layout: None,
                blend: BlendMode::Opaque,
                samples,
            },
            DepthMode::Off,
        )?;
        let bind_group = gpu.create_bind_group(&pipeline, &[globals]);
        Ok(Self {
            pipeline,
            bind_group,
        })
    }

    pub(crate) fn draw(&self, pass: &mut RenderPass<'_>) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(&self.bind_group);
        pass.draw(3, 0..1);
    }
}

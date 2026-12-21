//! The outline pass (studio-ux-v2 IC-1): an editor's selection and hover outline that follows the
//! real shape of a mesh. Two passes of the frame graph: `outline-mask` draws the outlined meshes
//! flat into a single-sample mask (the colour, and the width in the alpha; the last outline
//! queued on top), and `outline` is a full-screen pass over the overlays' attachments that
//! colours each pixel outside the mask within the width of a masked one, with a soft last pixel.
//! The outline is drawn over the scene (not hidden behind other geometry) and never over the
//! object itself. Own code, no dependency; it runs on the card and on the software adapter.

use atlas_core::Result;
use atlas_math::{Mat4, ToGpu, Vec3};
use atlas_rhi::{
    BindGroup, BindLayout, Binding, BlendMode, Buffer, BufferUsage, CullMode, DepthMode, Gpu,
    PipelineDesc, PrimitiveTopology, RenderPipeline, Resource, StepMode, Texture, TextureFormat,
    VertexFormat, VertexLayout,
};

use crate::lit::VERTEX_STRIDE;
use crate::plan::{reversed, DEPTH_FORMAT};
use crate::renderer::{attribute, bytes};

const SHADER: &str = include_str!("outline.wgsl");

/// The widest outline in pixels; a wider one is drawn at this width (`MAX_WIDTH` in the shader).
pub const MAX_OUTLINE_WIDTH: f32 = 4.0; // fixed: the reach of the full-screen pass
/// The narrowest outline in pixels.
const MIN_WIDTH: f32 = 0.5; // fixed: half a pixel still shows as a soft edge
/// The format of the mask: the outline colour and the width over [`MAX_OUTLINE_WIDTH`].
pub(crate) const MASK_FORMAT: TextureFormat = TextureFormat::Rgba8Unorm; // fixed: four 8-bit channels
/// Floats of one outline instance: the camera-relative model matrix and the mark.
const INSTANCE_FLOATS: usize = 20; // fixed: GPU layout of `MaskIn` in outline.wgsl
/// Bytes of one outline instance.
const INSTANCE_STRIDE: u64 = 80; // fixed: GPU layout of `MaskIn` in outline.wgsl
/// Outline instances the first buffer holds.
const INITIAL: u64 = 16; // fixed: a selection is a few entities

/// One mesh to outline in the next frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Outline {
    /// Mesh id returned by [`crate::Renderer::add_mesh`].
    pub mesh: usize,
    /// World matrix (`f64`, made camera-relative before reaching the GPU).
    pub matrix: Mat4,
    /// Linear RGB colour of the outline (it is drawn opaque, its last pixel soft).
    pub color: [f32; 3],
    /// Width in pixels of the target, at most [`MAX_OUTLINE_WIDTH`].
    pub width: f32,
}

impl Outline {
    /// Whether every number is finite.
    pub(crate) fn is_finite(&self) -> bool {
        self.matrix.is_finite()
            && self.color.iter().all(|c| c.is_finite())
            && self.width.is_finite()
    }

    /// The instance floats seen from `camera`: the model matrix and `[r, g, b, width / max]`.
    fn floats(&self, camera: Vec3) -> [f32; INSTANCE_FLOATS] {
        let mut matrix = self.matrix;
        matrix.w_axis -= camera.extend(0.0);
        let mut out = [0.0; INSTANCE_FLOATS];
        out[..16].copy_from_slice(&matrix.to_gpu().to_cols_array());
        out[16..19].copy_from_slice(&self.color);
        out[19] = self.width.clamp(MIN_WIDTH, MAX_OUTLINE_WIDTH) / MAX_OUTLINE_WIDTH;
        out
    }
}

/// The pipelines of the two passes, the instances and the outlines queued for the next frame.
pub(crate) struct OutlineDrawer {
    mask: RenderPipeline,
    mask_group: BindGroup,
    edge: RenderPipeline,
    layout: BindLayout,
    instances: Buffer,
    capacity: u64,
    pub(crate) pending: Vec<Outline>,
    /// The outlines of the frame being drawn, in the order of their instances.
    pub(crate) drawn: Vec<Outline>,
}

fn instance_buffer(gpu: &Gpu, capacity: u64) -> Buffer {
    let size = usize::try_from(capacity * INSTANCE_STRIDE).unwrap_or(usize::MAX);
    gpu.create_buffer_with("outlines", BufferUsage::VERTEX, &vec![0; size])
}

impl OutlineDrawer {
    /// The mask pipeline and the edge pipeline drawing into `color_format` with `samples` beside
    /// the frame's depth (the attachments of the overlays).
    pub(crate) fn new(
        gpu: &Gpu,
        globals: &Buffer,
        color_format: TextureFormat,
        samples: u32,
    ) -> Result<Self> {
        let shader = gpu.create_shader("atlas-render outline", SHADER)?;
        let streams = [
            VertexLayout {
                stride: VERTEX_STRIDE,
                step: StepMode::Vertex,
                attributes: vec![attribute(0, 0, VertexFormat::Float32x3)],
            },
            VertexLayout {
                stride: INSTANCE_STRIDE,
                step: StepMode::Instance,
                attributes: (0..5_u32)
                    .map(|i| attribute(u64::from(i) * 16, 1 + i, VertexFormat::Float32x4))
                    .collect(),
            },
        ];
        let mask = reversed(
            gpu,
            &PipelineDesc {
                label: "atlas-render outline mask",
                shader: &shader,
                vertex_entry: "vs_mask",
                fragment_entry: "fs_mask",
                vertex_buffers: &streams,
                color_format: MASK_FORMAT,
                depth_format: None,
                topology: PrimitiveTopology::TriangleList,
                cull: CullMode::None,
                uniform_buffers: 1,
                bind_layout: None,
                blend: BlendMode::Opaque,
                samples: 1,
            },
            DepthMode::Off,
        )?;
        let mask_group = gpu.create_bind_group(&mask, &[globals]);
        let layout = gpu.create_bind_layout("atlas-render outline", &[Binding::texture(1)])?;
        let edge = reversed(
            gpu,
            &PipelineDesc {
                label: "atlas-render outline",
                shader: &shader,
                vertex_entry: "vs_full",
                fragment_entry: "fs_edge",
                vertex_buffers: &[],
                color_format,
                depth_format: Some(DEPTH_FORMAT),
                topology: PrimitiveTopology::TriangleList,
                cull: CullMode::None,
                uniform_buffers: 0,
                bind_layout: Some(&layout),
                blend: BlendMode::Alpha,
                samples,
            },
            DepthMode::Off,
        )?;
        Ok(Self {
            mask,
            mask_group,
            edge,
            layout,
            instances: instance_buffer(gpu, INITIAL),
            capacity: INITIAL,
            pending: Vec::new(),
            drawn: Vec::new(),
        })
    }

    /// Writes the queued outlines (camera-relative) and keeps them as the frame's; how many.
    pub(crate) fn upload(&mut self, gpu: &Gpu, camera: Vec3) -> u32 {
        self.drawn = std::mem::take(&mut self.pending);
        let count = self.drawn.len() as u64;
        if count > self.capacity {
            self.capacity = count.next_power_of_two();
            self.instances = instance_buffer(gpu, self.capacity);
        }
        let floats: Vec<f32> = self.drawn.iter().flat_map(|o| o.floats(camera)).collect();
        if !floats.is_empty() {
            gpu.write_buffer(&self.instances, 0, &bytes(&floats));
        }
        u32::try_from(count).unwrap_or(u32::MAX)
    }

    /// The bind group of the edge pass reading `mask`.
    ///
    /// # Errors
    /// The errors of the bind group (a mask that cannot be sampled).
    pub(crate) fn group(&self, gpu: &Gpu, mask: &Texture) -> Result<BindGroup> {
        gpu.create_bind_group_for(&self.layout, &[Resource::Texture(mask)])
    }

    /// Starts the mask pass: its pipeline, globals and instances; the caller draws each mesh.
    pub(crate) fn begin_mask(&self, pass: &mut atlas_rhi::RenderPass<'_>) {
        pass.set_pipeline(&self.mask);
        pass.set_bind_group(&self.mask_group);
        pass.set_vertex_buffer(1, &self.instances);
    }

    /// Draws the edge pass with `group` (from [`OutlineDrawer::group`]).
    pub(crate) fn draw_edge(&self, pass: &mut atlas_rhi::RenderPass<'_>, group: &BindGroup) {
        pass.set_pipeline(&self.edge);
        pass.set_bind_group(group);
        pass.draw(3, 0..1);
    }
}

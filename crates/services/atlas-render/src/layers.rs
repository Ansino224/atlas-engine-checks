//! The passes drawn over the scene: the debug lines, the ground grid (alpha blended, tested against the scene
//! depth, never written to it) and the overlay triangles (a faint pass that ignores depth, then
//! a tested one at full strength, so a part hidden behind geometry stays visible).

use atlas_core::Result;
use atlas_math::{Real, ToGpu, Vec3};
use atlas_rhi::{
    BindGroup, BlendMode, Buffer, BufferUsage, CullMode, DepthMode, Gpu, PipelineDesc,
    PrimitiveTopology, RenderPass, RenderPipeline, StepMode, TextureFormat, VertexFormat,
    VertexLayout,
};

use crate::grid::{Grid, PARAM_FLOATS};
use crate::plan::{reversed, DEPTH_FORMAT};
use crate::renderer::{
    attribute, bytes, line_buffer, INITIAL_LINE_VERTICES, LINE_VERTEX_FLOATS, LINE_VERTEX_STRIDE,
};
use crate::Camera;

const GRID_SHADER: &str = include_str!("grid.wgsl");
const DEBUG_SHADER: &str = include_str!("debug.wgsl");
/// The part of the far plane the grid quad may reach.
const GRID_REACH: Real = 0.9; // fixed: its corners stay inside the far plane

/// The pipeline and buffers that draw debug lines.
pub(crate) struct LineDrawer {
    pub(crate) pipeline: RenderPipeline,
    pub(crate) bind_group: BindGroup,
    pub(crate) vertices: Buffer,
    pub(crate) capacity: u64,
}

impl LineDrawer {
    /// The debug-line pipeline drawing into `color_format` with `samples`, and its first buffer.
    pub(crate) fn new(
        gpu: &Gpu,
        globals: &Buffer,
        color_format: TextureFormat,
        samples: u32,
    ) -> Result<Self> {
        let shader = gpu.create_shader("atlas-render debug lines", DEBUG_SHADER)?;
        let pipeline = reversed(
            gpu,
            &PipelineDesc {
                label: "atlas-render debug lines",
                shader: &shader,
                vertex_entry: "vs",
                fragment_entry: "fs",
                vertex_buffers: &[VertexLayout {
                    stride: LINE_VERTEX_STRIDE,
                    step: StepMode::Vertex,
                    attributes: vec![
                        attribute(0, 0, VertexFormat::Float32x3),
                        attribute(12, 1, VertexFormat::Float32x4),
                    ],
                }],
                color_format,
                depth_format: Some(DEPTH_FORMAT),
                topology: PrimitiveTopology::LineList,
                cull: CullMode::None,
                uniform_buffers: 1,
                bind_layout: None,
                blend: BlendMode::Opaque,
                samples,
            },
            DepthMode::Write,
        )?;
        let bind_group = gpu.create_bind_group(&pipeline, &[globals]);
        Ok(Self {
            pipeline,
            bind_group,
            vertices: line_buffer(gpu, INITIAL_LINE_VERTICES),
            capacity: INITIAL_LINE_VERTICES,
        })
    }
}

/// The grid pipeline and the grid queued for the next frame.
pub(crate) struct GridDrawer {
    pipeline: RenderPipeline,
    bind_group: BindGroup,
    params: Buffer,
    pub(crate) pending: Option<Grid>,
}

impl GridDrawer {
    pub(crate) fn new(
        gpu: &Gpu,
        globals: &Buffer,
        color_format: TextureFormat,
        samples: u32,
    ) -> Result<Self> {
        let shader = gpu.create_shader("atlas-render grid", GRID_SHADER)?;
        let pipeline = reversed(
            gpu,
            &PipelineDesc {
                label: "atlas-render grid",
                shader: &shader,
                vertex_entry: "vs",
                fragment_entry: "fs",
                vertex_buffers: &[],
                color_format,
                depth_format: Some(DEPTH_FORMAT),
                topology: PrimitiveTopology::TriangleList,
                cull: CullMode::None,
                uniform_buffers: 2,
                bind_layout: None,
                blend: BlendMode::Alpha,
                samples,
            },
            DepthMode::Read,
        )?;
        let params =
            gpu.create_buffer_with("grid params", BufferUsage::UNIFORM, &[0; PARAM_FLOATS * 4]);
        let bind_group = gpu.create_bind_group(&pipeline, &[globals, &params]);
        Ok(Self {
            pipeline,
            bind_group,
            params,
            pending: None,
        })
    }

    /// Writes the queued grid for a camera and forgets it; whether there is one to draw.
    pub(crate) fn upload(&mut self, gpu: &Gpu, camera: &Camera) -> bool {
        let Some(grid) = self.pending.take() else {
            return false;
        };
        let half = grid.fade_distance.min(camera.far * GRID_REACH);
        gpu.write_buffer(&self.params, 0, &bytes(&grid.params(camera, half)));
        true
    }

    pub(crate) fn draw(&self, pass: &mut RenderPass<'_>) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(&self.bind_group);
        pass.draw(6, 0..1);
    }
}

/// One triangle queued for the overlay, in world space.
#[derive(Clone, Copy, Debug)]
pub(crate) struct OverlayTriangle {
    pub(crate) points: [Vec3; 3],
    pub(crate) color: [f32; 4],
}

/// The overlay pipelines and the triangles queued for the next frame.
pub(crate) struct OverlayDrawer {
    hidden: RenderPipeline,
    front: RenderPipeline,
    hidden_group: BindGroup,
    front_group: BindGroup,
    vertices: Buffer,
    capacity: u64,
    pub(crate) pending: Vec<OverlayTriangle>,
}

impl OverlayDrawer {
    pub(crate) fn new(
        gpu: &Gpu,
        globals: &Buffer,
        color_format: TextureFormat,
        samples: u32,
    ) -> Result<Self> {
        let shader = gpu.create_shader("atlas-render overlay", DEBUG_SHADER)?;
        let layout = [VertexLayout {
            stride: LINE_VERTEX_STRIDE,
            step: StepMode::Vertex,
            attributes: vec![
                attribute(0, 0, VertexFormat::Float32x3),
                attribute(12, 1, VertexFormat::Float32x4),
            ],
        }];
        let make = |fragment, mode| {
            reversed(
                gpu,
                &PipelineDesc {
                    label: "atlas-render overlay",
                    shader: &shader,
                    vertex_entry: "vs",
                    fragment_entry: fragment,
                    vertex_buffers: &layout,
                    color_format,
                    depth_format: Some(DEPTH_FORMAT),
                    topology: PrimitiveTopology::TriangleList,
                    cull: CullMode::None,
                    uniform_buffers: 1,
                    bind_layout: None,
                    blend: BlendMode::Alpha,
                    samples,
                },
                mode,
            )
        };
        let hidden = make("fs_ghost", DepthMode::Off)?;
        let front = make("fs", DepthMode::Read)?;
        let hidden_group = gpu.create_bind_group(&hidden, &[globals]);
        let front_group = gpu.create_bind_group(&front, &[globals]);
        Ok(Self {
            hidden,
            front,
            hidden_group,
            front_group,
            vertices: line_buffer(gpu, INITIAL_LINE_VERTICES),
            capacity: INITIAL_LINE_VERTICES,
            pending: Vec::new(),
        })
    }

    /// Writes the queued triangles (camera-relative) and forgets them; the vertex count.
    pub(crate) fn upload(&mut self, gpu: &Gpu, camera: &Camera) -> u32 {
        let mut data = Vec::with_capacity(self.pending.len() * 3 * LINE_VERTEX_FLOATS);
        for triangle in self.pending.drain(..) {
            for point in triangle.points {
                let relative = (point - camera.position).to_gpu();
                data.extend([relative.x, relative.y, relative.z]);
                data.extend(triangle.color);
            }
        }
        let count = u64::try_from(data.len() / LINE_VERTEX_FLOATS).unwrap_or(0);
        if count > self.capacity {
            self.capacity = count.next_power_of_two();
            self.vertices = line_buffer(gpu, self.capacity);
        }
        if !data.is_empty() {
            gpu.write_buffer(&self.vertices, 0, &bytes(&data));
        }
        u32::try_from(count).unwrap_or(u32::MAX)
    }

    /// Draws the faint pass (`hidden`, no depth test) or the tested one.
    pub(crate) fn draw(&self, pass: &mut RenderPass<'_>, vertices: u32, hidden: bool) {
        let (pipeline, group) = if hidden {
            (&self.hidden, &self.hidden_group)
        } else {
            (&self.front, &self.front_group)
        };
        pass.set_pipeline(pipeline);
        pass.set_bind_group(group);
        pass.set_vertex_buffer(0, &self.vertices);
        pass.draw(vertices, 0..1);
    }
}

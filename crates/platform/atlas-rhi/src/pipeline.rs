//! Shaders, render pipelines and bind groups.

use std::borrow::Cow;

use atlas_core::{err, Result};

use crate::errors::{SHADER_INVALID, UNSUPPORTED};
use crate::{BindLayout, Buffer, ColorTarget, DepthState, Gpu, PipelineState, TextureFormat};

/// A compiled and validated WGSL shader module.
pub struct Shader {
    pub(crate) module: wgpu::ShaderModule,
}

/// Format of one vertex attribute.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VertexFormat {
    /// Two 32-bit floats.
    Float32x2,
    /// Three 32-bit floats.
    Float32x3,
    /// Four 32-bit floats.
    Float32x4,
    /// One 32-bit unsigned integer.
    Uint32,
}

impl VertexFormat {
    fn to_wgpu(self) -> wgpu::VertexFormat {
        match self {
            Self::Float32x2 => wgpu::VertexFormat::Float32x2,
            Self::Float32x3 => wgpu::VertexFormat::Float32x3,
            Self::Float32x4 => wgpu::VertexFormat::Float32x4,
            Self::Uint32 => wgpu::VertexFormat::Uint32,
        }
    }
}

/// Whether a vertex buffer advances per vertex or per instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepMode {
    /// One element per vertex.
    Vertex,
    /// One element per instance.
    Instance,
}

/// One attribute inside a vertex buffer element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VertexAttribute {
    /// Shader `@location`.
    pub location: u32,
    /// Byte offset inside the element.
    pub offset: u64,
    /// Data format.
    pub format: VertexFormat,
}

/// Layout of one vertex buffer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VertexLayout {
    /// Bytes between consecutive elements.
    pub stride: u64,
    /// Per-vertex or per-instance stepping.
    pub step: StepMode,
    /// Attributes of an element.
    pub attributes: Vec<VertexAttribute>,
}

/// How vertices form primitives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrimitiveTopology {
    /// Independent triangles.
    TriangleList,
    /// Independent lines.
    LineList,
    /// Points.
    PointList,
}

/// Which faces are discarded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CullMode {
    /// Draw both faces.
    None,
    /// Discard back faces (counter-clockwise is front).
    Back,
    /// Discard front faces: what a mirrored transform (negative determinant) needs, whose
    /// triangles reach the screen with their winding reversed.
    Front,
}

/// How a fragment's colour combines with what is already in the target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlendMode {
    /// Replace.
    Opaque,
    /// `source * alpha + target * (1 - alpha)`.
    Alpha,
    /// `source * alpha + target`.
    Additive,
}

impl BlendMode {
    fn to_wgpu(self) -> Option<wgpu::BlendState> {
        let over = |source| wgpu::BlendComponent {
            src_factor: source,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        };
        match self {
            Self::Opaque => None,
            Self::Alpha => Some(wgpu::BlendState {
                color: over(wgpu::BlendFactor::SrcAlpha),
                alpha: over(wgpu::BlendFactor::One),
            }),
            Self::Additive => Some(wgpu::BlendState {
                color: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::SrcAlpha,
                    dst_factor: wgpu::BlendFactor::One,
                    operation: wgpu::BlendOperation::Add,
                },
                alpha: wgpu::BlendComponent::OVER,
            }),
        }
    }
}

/// What a pipeline does with the depth buffer (when it has a depth format).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DepthMode {
    /// Test against the depth and write it: opaque geometry.
    #[default]
    Write,
    /// Test against the depth and leave it as it is: blended layers over the scene.
    Read,
    /// Neither test nor write: drawn over everything.
    Off,
}

impl DepthState {
    fn to_wgpu(self, format: TextureFormat) -> wgpu::DepthStencilState {
        wgpu::DepthStencilState {
            format: format.to_wgpu(),
            depth_write_enabled: Some(self.write),
            depth_compare: Some(self.compare.to_wgpu()),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState {
                constant: self.bias.constant,
                slope_scale: self.bias.slope_scale,
                clamp: self.bias.clamp,
            },
        }
    }
}

/// Description of a render pipeline.
pub struct PipelineDesc<'a> {
    /// Debug label.
    pub label: &'a str,
    /// Shader containing both entry points.
    pub shader: &'a Shader,
    /// Vertex entry point name.
    pub vertex_entry: &'a str,
    /// Fragment entry point name.
    pub fragment_entry: &'a str,
    /// Vertex buffer layouts, one per slot.
    pub vertex_buffers: &'a [VertexLayout],
    /// Format of the colour target.
    pub color_format: TextureFormat,
    /// Format of the depth target; `None` disables the depth test.
    pub depth_format: Option<TextureFormat>,
    /// Primitive topology.
    pub topology: PrimitiveTopology,
    /// Face culling.
    pub cull: CullMode,
    /// Number of uniform buffers in bind group 0 (bindings `0..n`, visible to both stages).
    /// Ignored when `bind_layout` is set.
    pub uniform_buffers: u32,
    /// An explicit layout for group 0 (textures, samplers, storage), instead of `uniform_buffers`.
    pub bind_layout: Option<&'a BindLayout>,
    /// How the colour combines with the target.
    pub blend: BlendMode,
    /// Samples per pixel of the targets (1, 2, 4 or 8); must match the textures drawn into.
    pub samples: u32,
}

/// A render pipeline.
pub struct RenderPipeline {
    pub(crate) pipeline: wgpu::RenderPipeline,
    pub(crate) layout: Option<wgpu::BindGroupLayout>,
}

/// Uniform buffers bound together, matching a pipeline's group 0.
pub struct BindGroup {
    pub(crate) group: wgpu::BindGroup,
}

impl Gpu {
    /// Compiles and validates a WGSL shader.
    ///
    /// # Errors
    /// `ATL-RHI-0003` with the compiler message and location if the source is invalid.
    pub fn create_shader(&self, label: &str, wgsl: &str) -> Result<Shader> {
        let scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = self
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(wgsl)),
            });
        match pollster::block_on(scope.pop()) {
            Some(error) => Err(err!(SHADER_INVALID, label = label, message = error)),
            None => Ok(Shader { module }),
        }
    }

    /// Creates a render pipeline.
    ///
    /// # Errors
    /// `ATL-RHI-0011` if the device refuses it.
    pub fn create_pipeline(&self, desc: &PipelineDesc<'_>) -> Result<RenderPipeline> {
        self.create_pipeline_depth(desc, DepthMode::Write)
    }

    /// Creates a render pipeline with a depth mode other than test and write, under the
    /// conventional depth (`Less`, cleared to 1.0).
    ///
    /// # Errors
    /// `ATL-RHI-0011` if the device refuses it.
    pub fn create_pipeline_depth(
        &self,
        desc: &PipelineDesc<'_>,
        depth: DepthMode,
    ) -> Result<RenderPipeline> {
        self.create_pipeline_with(
            desc,
            &PipelineState {
                depth: depth.forward(),
                targets: None,
            },
        )
    }

    /// Creates a render pipeline with its render state as data: the depth compare and write,
    /// and any number of colour targets (up to the device limit) each with its own blend.
    ///
    /// # Errors
    /// `ATL-RHI-0009` for more colour targets than the device allows, a blend on a format that
    /// cannot be blended, or a depth format that is not one; `ATL-RHI-0011` if the device
    /// rejects the description.
    pub fn create_pipeline_with(
        &self,
        desc: &PipelineDesc<'_>,
        state: &PipelineState<'_>,
    ) -> Result<RenderPipeline> {
        self.create_pipeline_with_constants(desc, state, &[])
    }

    /// As [`Gpu::create_pipeline_with`], with a value for the shader's `override` constants by
    /// name (0 and 1 for a `bool`); one that is not given keeps the shader's own.
    ///
    /// # Errors
    /// As [`Gpu::create_pipeline_with`]: a name the shader does not declare is refused with
    /// `ATL-RHI-0011`.
    pub fn create_pipeline_with_constants(
        &self,
        desc: &PipelineDesc<'_>,
        state: &PipelineState<'_>,
        constants: &[(&str, f64)],
    ) -> Result<RenderPipeline> {
        let options = wgpu::PipelineCompilationOptions {
            constants,
            ..wgpu::PipelineCompilationOptions::default()
        };
        let single = [ColorTarget {
            format: desc.color_format,
            blend: desc.blend,
        }];
        let wanted = state.targets.unwrap_or(&single);
        self.check_state(desc, wanted)?;
        self.pipeline(desc.label, || {
            let layout = desc
                .bind_layout
                .map(|l| l.layout.clone())
                .or_else(|| self.uniform_layout(desc));
            let groups: Vec<Option<&wgpu::BindGroupLayout>> = layout.iter().map(Some).collect();
            let pipeline_layout =
                self.device
                    .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                        label: Some(desc.label),
                        bind_group_layouts: &groups,
                        immediate_size: 0,
                    });
            let attributes = vertex_attributes(desc.vertex_buffers);
            let buffers = vertex_buffer_layouts(desc.vertex_buffers, &attributes);
            let targets: Vec<Option<wgpu::ColorTargetState>> = wanted
                .iter()
                .map(|t| {
                    Some(wgpu::ColorTargetState {
                        format: t.format.to_wgpu(),
                        blend: t.blend.to_wgpu(),
                        write_mask: wgpu::ColorWrites::ALL,
                    })
                })
                .collect();
            let turn = self.pipeline_turn();
            let pipeline = self
                .device
                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(desc.label),
                    layout: Some(&pipeline_layout),
                    vertex: wgpu::VertexState {
                        module: &desc.shader.module,
                        entry_point: Some(desc.vertex_entry),
                        compilation_options: options.clone(),
                        buffers: &buffers,
                    },
                    primitive: primitive_state(desc),
                    depth_stencil: desc.depth_format.map(|f| state.depth.to_wgpu(f)),
                    multisample: wgpu::MultisampleState {
                        count: desc.samples.max(1),
                        ..wgpu::MultisampleState::default()
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &desc.shader.module,
                        entry_point: Some(desc.fragment_entry),
                        compilation_options: options.clone(),
                        targets: &targets,
                    }),
                    multiview_mask: None,
                    cache: None,
                });
            drop(turn);
            RenderPipeline { pipeline, layout }
        })
    }

    /// The checks of [`Gpu::create_pipeline_with`] that the capability record answers.
    fn check_state(&self, desc: &PipelineDesc<'_>, targets: &[ColorTarget]) -> Result<()> {
        let caps = self.capabilities();
        let refuse = |detail: String| Err(err!(UNSUPPORTED, what = desc.label, detail = detail));
        let most = caps.limits.max_color_attachments;
        if u32::try_from(targets.len()).map_or(true, |n| n > most) {
            return refuse(format!(
                "{} colour targets (the device allows {most})",
                targets.len()
            ));
        }
        for target in targets {
            if target.blend != BlendMode::Opaque && !caps.format(target.format).blendable {
                return refuse(format!("blending into {:?}", target.format));
            }
            if target.format.is_depth() {
                return refuse(format!("{:?} as a colour target", target.format));
            }
        }
        if let Some(format) = desc.depth_format.filter(|f| !f.is_depth()) {
            return refuse(format!("{format:?} as a depth format"));
        }
        Ok(())
    }

    /// Layout of bind group 0: `uniform_buffers` uniform bindings visible to both stages.
    fn uniform_layout(&self, desc: &PipelineDesc<'_>) -> Option<wgpu::BindGroupLayout> {
        (desc.uniform_buffers > 0).then(|| {
            let entries: Vec<wgpu::BindGroupLayoutEntry> = (0..desc.uniform_buffers)
                .map(|binding| wgpu::BindGroupLayoutEntry {
                    binding,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                })
                .collect();
            self.device
                .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some(desc.label),
                    entries: &entries,
                })
        })
    }

    /// Binds uniform buffers to a pipeline's group 0, in binding order.
    ///
    /// # Panics
    /// Never; a pipeline without uniforms gets an empty group that is never bound.
    #[must_use]
    pub fn create_bind_group(&self, pipeline: &RenderPipeline, buffers: &[&Buffer]) -> BindGroup {
        let entries: Vec<wgpu::BindGroupEntry<'_>> = buffers
            .iter()
            .enumerate()
            .map(|(binding, buffer)| wgpu::BindGroupEntry {
                binding: u32::try_from(binding).unwrap_or(u32::MAX),
                resource: buffer.inner.as_entire_binding(),
            })
            .collect();
        let layout = pipeline.layout.as_ref().map_or_else(
            || {
                self.device
                    .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                        label: None,
                        entries: &[],
                    })
            },
            Clone::clone,
        );
        BindGroup {
            group: self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &layout,
                entries: &entries,
            }),
        }
    }
}

fn vertex_attributes(layouts: &[VertexLayout]) -> Vec<Vec<wgpu::VertexAttribute>> {
    layouts
        .iter()
        .map(|layout| {
            layout
                .attributes
                .iter()
                .map(|a| wgpu::VertexAttribute {
                    format: a.format.to_wgpu(),
                    offset: a.offset,
                    shader_location: a.location,
                })
                .collect()
        })
        .collect()
}

fn vertex_buffer_layouts<'a>(
    layouts: &[VertexLayout],
    attributes: &'a [Vec<wgpu::VertexAttribute>],
) -> Vec<Option<wgpu::VertexBufferLayout<'a>>> {
    layouts
        .iter()
        .zip(attributes)
        .map(|(layout, attrs)| {
            Some(wgpu::VertexBufferLayout {
                array_stride: layout.stride,
                step_mode: match layout.step {
                    StepMode::Vertex => wgpu::VertexStepMode::Vertex,
                    StepMode::Instance => wgpu::VertexStepMode::Instance,
                },
                attributes: attrs,
            })
        })
        .collect()
}

fn primitive_state(desc: &PipelineDesc<'_>) -> wgpu::PrimitiveState {
    wgpu::PrimitiveState {
        topology: match desc.topology {
            PrimitiveTopology::TriangleList => wgpu::PrimitiveTopology::TriangleList,
            PrimitiveTopology::LineList => wgpu::PrimitiveTopology::LineList,
            PrimitiveTopology::PointList => wgpu::PrimitiveTopology::PointList,
        },
        cull_mode: match desc.cull {
            CullMode::None => None,
            CullMode::Back => Some(wgpu::Face::Back),
            CullMode::Front => Some(wgpu::Face::Front),
        },
        ..wgpu::PrimitiveState::default()
    }
}

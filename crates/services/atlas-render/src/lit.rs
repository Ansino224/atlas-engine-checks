//! The lit pipelines and what they draw with: one pipeline per facing for the opaque and
//! masked meshes (depth tested and written) and one per facing for the blended ones (alpha
//! blended, depth tested, never written), the vertex and instance layouts, and the textures with
//! their bind groups. The standard PBR material's pipelines are the same set with other entry
//! points and the tangent stream (`pbr.rs`).

use atlas_core::Result;
use atlas_rhi::{
    BindGroup, BindLayout, BlendMode, Buffer, CullMode, DepthMode, Gpu, PipelineDesc,
    PrimitiveTopology, RenderPipeline, Resource, Sampler, SamplerDesc, Shader, StepMode, Texture,
    TextureFormat, VertexFormat, VertexLayout,
};

use crate::instances::Facing;
use crate::plan::{reversed_with, DEPTH_FORMAT};
use crate::renderer::attribute;

/// Bytes of one vertex: position, normal, texture coordinates and tangent.
// fixed: GPU vertex layout
pub(crate) const VERTEX_STRIDE: u64 = 48;
/// Bytes of one instance: model matrix, colour and normal matrix.
// fixed: GPU instance layout
const INSTANCE_STRIDE: u64 = 128;

/// The bytes of `capacity` instances.
pub(crate) fn instance_bytes(capacity: u64) -> u64 {
    capacity * INSTANCE_STRIDE
}

/// The pipelines of one blend state, one per [`Facing`]: cull back faces, cull front faces
/// (mirrored instances), cull nothing (double-sided meshes).
struct ByFacing {
    front: RenderPipeline,
    mirrored: RenderPipeline,
    both: RenderPipeline,
}

/// How many pipelines a set of [`LitPipelines`] has: a blend state times a facing.
pub(crate) const PIPELINE_SET: u32 = 6; // fixed: the fields of LitPipelines

/// The lit pipelines: opaque and masked meshes, and blended ones.
pub(crate) struct LitPipelines {
    opaque: ByFacing,
    blend: ByFacing,
}

/// The entry points of a set of pipelines and whether its vertices carry tangents.
#[derive(Clone, Copy)]
pub(crate) struct Entries {
    pub(crate) label: &'static str,
    pub(crate) vertex: &'static str,
    pub(crate) fragment: &'static str,
    pub(crate) tangents: bool,
}

/// The plain lit model of `shader.wgsl`.
pub(crate) const PLAIN: Entries = Entries {
    label: "atlas-render lit",
    vertex: "vs",
    fragment: "fs",
    tangents: false,
};

impl LitPipelines {
    pub(crate) fn new(
        gpu: &Gpu,
        source: &str,
        color_format: TextureFormat,
        samples: u32,
        layout: &BindLayout,
    ) -> Result<Self> {
        let shader = gpu.create_shader(PLAIN.label, source)?;
        Self::with_entries(gpu, (&shader, &[]), PLAIN, (color_format, samples), layout)
    }

    /// The set of `shader` with these constants of it.
    pub(crate) fn with_entries(
        gpu: &Gpu,
        (shader, constants): (&Shader, &[(&str, f64)]),
        entries: Entries,
        (color_format, samples): (TextureFormat, u32),
        layout: &BindLayout,
    ) -> Result<Self> {
        let make = |cull, blend, depth| {
            reversed_with(
                gpu,
                &PipelineDesc {
                    label: entries.label,
                    shader,
                    vertex_entry: entries.vertex,
                    fragment_entry: entries.fragment,
                    vertex_buffers: &vertex_layouts(entries.tangents),
                    color_format,
                    depth_format: Some(DEPTH_FORMAT),
                    topology: PrimitiveTopology::TriangleList,
                    cull,
                    uniform_buffers: 0,
                    bind_layout: Some(layout),
                    blend,
                    samples,
                },
                depth,
                constants,
            )
        };
        let facings = |blend, depth| -> Result<ByFacing> {
            Ok(ByFacing {
                front: make(CullMode::Back, blend, depth)?,
                mirrored: make(CullMode::Front, blend, depth)?,
                both: make(CullMode::None, blend, depth)?,
            })
        };
        Ok(Self {
            opaque: facings(BlendMode::Opaque, DepthMode::Write)?,
            blend: facings(BlendMode::Alpha, DepthMode::Read)?,
        })
    }

    pub(crate) fn get(&self, facing: Facing, blend: bool) -> &RenderPipeline {
        let set = if blend { &self.blend } else { &self.opaque };
        match facing {
            Facing::Front => &set.front,
            Facing::Mirrored => &set.mirrored,
            Facing::Both => &set.both,
        }
    }
}

/// The mesh stream (with the tangent at location 11 when `tangents`) and the instance stream.
pub(crate) fn vertex_layouts(tangents: bool) -> [VertexLayout; 2] {
    let mut mesh = vec![
        attribute(0, 0, VertexFormat::Float32x3),
        attribute(12, 1, VertexFormat::Float32x3),
        attribute(24, 7, VertexFormat::Float32x2),
    ];
    if tangents {
        mesh.push(attribute(32, 11, VertexFormat::Float32x4));
    }
    [
        VertexLayout {
            stride: VERTEX_STRIDE,
            step: StepMode::Vertex,
            attributes: mesh,
        },
        VertexLayout {
            stride: INSTANCE_STRIDE,
            step: StepMode::Instance,
            // Model matrix and colour at locations 2 to 6, the normal matrix at 8 to 10.
            attributes: (0..8_u32)
                .map(|i| {
                    let location = if i < 5 { 2 + i } else { 3 + i };
                    attribute(u64::from(i) * 16, location, VertexFormat::Float32x4)
                })
                .collect(),
        },
    ]
}

/// A texture the renderer owns, with the sampler it draws with and the bind group of the plain
/// lit model.
pub(crate) struct GpuTexture {
    pub(crate) texture: Texture,
    pub(crate) sampler: SamplerDesc,
    pub(crate) bind_group: BindGroup,
}

/// What every bind group of the lit shader shares: the globals, the sun's shadow map with its
/// comparison sampler and the contact shadows' depth prepass.
#[derive(Clone, Copy)]
pub(crate) struct Shared<'a> {
    pub(crate) globals: &'a Buffer,
    pub(crate) shadow_map: &'a Texture,
    pub(crate) shadow_sampler: &'a Sampler,
    pub(crate) contact_depth: &'a Texture,
}

/// The bind group of the plain lit model that draws with `texture` and `sampler`.
pub(crate) fn texture_group(
    gpu: &Gpu,
    layout: &BindLayout,
    shared: Shared<'_>,
    texture: &Texture,
    sampler: &Sampler,
) -> Result<BindGroup> {
    gpu.create_bind_group_for(
        layout,
        &[
            Resource::Buffer(shared.globals),
            Resource::Texture(texture),
            Resource::Sampler(sampler),
            Resource::Texture(shared.shadow_map),
            Resource::Sampler(shared.shadow_sampler),
            Resource::Texture(shared.contact_depth),
        ],
    )
}

/// A texture with its plain lit bind group.
pub(crate) fn gpu_texture(
    gpu: &Gpu,
    layout: &BindLayout,
    shared: Shared<'_>,
    (sampler_desc, sampler): (SamplerDesc, &Sampler),
    texture: Texture,
) -> Result<GpuTexture> {
    let bind_group = texture_group(gpu, layout, shared, &texture, sampler)?;
    Ok(GpuTexture {
        texture,
        sampler: sampler_desc,
        bind_group,
    })
}

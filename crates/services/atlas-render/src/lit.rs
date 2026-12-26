//! The lit pipelines and what they draw with: one pipeline per facing for the opaque and
//! masked meshes (depth tested and written) and one per facing for the blended ones (alpha
//! blended, depth tested, never written), the vertex and instance layouts, and the textures with
//! their bind groups. The standard PBR material's pipelines are the same set with other entry
//! points and the tangent stream (`pbr.rs`).

use std::sync::OnceLock;

use atlas_core::Result;
use atlas_rhi::{
    BindGroup, BindLayout, Binding, BlendMode, Buffer, CullMode, DepthMode, Gpu, PipelineDesc,
    PrimitiveTopology, RenderPipeline, Resource, Sampler, SamplerDesc, Shader, Stages, StepMode,
    Texture, TextureFormat, VertexFormat, VertexLayout,
};

use crate::instances::Facing;
use crate::plan::{reversed_with, DEPTH_FORMAT};
use crate::renderer::attribute;
use crate::shaders::for_device;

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
#[derive(Default)]
struct ByFacing<P> {
    front: P,
    mirrored: P,
    both: P,
}

impl<P> ByFacing<P> {
    fn of(&self, facing: Facing) -> &P {
        match facing {
            Facing::Front => &self.front,
            Facing::Mirrored => &self.mirrored,
            Facing::Both => &self.both,
        }
    }
}

/// How many pipelines a set of [`LitPipelines`] has: a blend state times a facing.
pub(crate) const PIPELINE_SET: u32 = 6; // fixed: the fields of LitPipelines

/// The lit pipelines: opaque and masked meshes, and blended ones.
pub(crate) struct LitPipelines {
    opaque: ByFacing<RenderPipeline>,
    blend: ByFacing<RenderPipeline>,
}

/// The same pipelines, each made when it is asked for: what is drawn first need not wait for the
/// others ([`crate::Surface::first_look`]).
#[derive(Default)]
pub(crate) struct LitSet {
    opaque: ByFacing<OnceLock<RenderPipeline>>,
    blend: ByFacing<OnceLock<RenderPipeline>>,
}

/// Every pipeline of a set: its facing and whether it blends.
pub(crate) const WHOLE_SET: [(Facing, bool); PIPELINE_SET as usize] = [
    (Facing::Front, false),
    (Facing::Mirrored, false),
    (Facing::Both, false),
    (Facing::Front, true),
    (Facing::Mirrored, true),
    (Facing::Both, true),
]; // fixed: the fields of LitSet
/// The one a closed, opaque and not mirrored shape is drawn with.
pub(crate) const SOLID: [(Facing, bool); 1] = [(Facing::Front, false)]; // fixed: what the preview draws

impl LitSet {
    fn slot(&self, facing: Facing, blend: bool) -> &OnceLock<RenderPipeline> {
        let set = if blend { &self.blend } else { &self.opaque };
        set.of(facing)
    }

    /// The pipeline, once it was made.
    pub(crate) fn get(&self, facing: Facing, blend: bool) -> Option<&RenderPipeline> {
        self.slot(facing, blend).get()
    }

    /// Makes those of `which` that are not there, in order, until the device refuses one.
    pub(crate) fn make(
        &self,
        which: &[(Facing, bool)],
        make: impl Fn(Facing, bool) -> Result<RenderPipeline>,
    ) -> Result<()> {
        for (facing, blend) in which {
            let slot = self.slot(*facing, *blend);
            if slot.get().is_none() {
                // Another thread may have been first: that one stays.
                let _ = slot.set(make(*facing, *blend)?);
            }
        }
        Ok(())
    }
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
        let shader = gpu.create_shader(PLAIN.label, &for_device(gpu, source))?;
        let target = (color_format, samples);
        let make = |facing, blend| {
            lit_pipeline(gpu, (&shader, &[]), PLAIN, target, layout, (facing, blend))
        };
        let facings = |blend| -> Result<ByFacing<RenderPipeline>> {
            Ok(ByFacing {
                front: make(Facing::Front, blend)?,
                mirrored: make(Facing::Mirrored, blend)?,
                both: make(Facing::Both, blend)?,
            })
        };
        Ok(Self {
            opaque: facings(false)?,
            blend: facings(true)?,
        })
    }

    pub(crate) fn get(&self, facing: Facing, blend: bool) -> &RenderPipeline {
        let set = if blend { &self.blend } else { &self.opaque };
        set.of(facing)
    }
}

/// The pipeline of `shader`, with these constants of it, for one facing, blended or not.
pub(crate) fn lit_pipeline(
    gpu: &Gpu,
    (shader, constants): (&Shader, &[(&str, f64)]),
    entries: Entries,
    (color_format, samples): (TextureFormat, u32),
    layout: &BindLayout,
    (facing, blend): (Facing, bool),
) -> Result<RenderPipeline> {
    let (blend, depth) = if blend {
        (BlendMode::Alpha, DepthMode::Read)
    } else {
        (BlendMode::Opaque, DepthMode::Write)
    };
    let cull = match facing {
        Facing::Front => CullMode::Back,
        Facing::Mirrored => CullMode::Front,
        Facing::Both => CullMode::None,
    };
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
/// comparison sampler, the depth prepass and the ambient occlusion's texture.
#[derive(Clone, Copy)]
pub(crate) struct Shared<'a> {
    pub(crate) globals: &'a Buffer,
    /// The offsets of the blocks of still instances.
    pub(crate) offsets: &'a Buffer,
    pub(crate) shadow_map: &'a Texture,
    pub(crate) shadow_sampler: &'a Sampler,
    pub(crate) contact_depth: &'a Texture,
    /// `None` while no frame draws the ambient occlusion: a group then binds its own base texture
    /// in its place, which the shaders do not read there.
    pub(crate) occlusion: Option<&'a Texture>,
}

/// The bind group of the plain lit model that draws with `texture` and `sampler`.
pub(crate) fn texture_group(
    gpu: &Gpu,
    layout: &BindLayout,
    shared: Shared<'_>,
    texture: &Texture,
    sampler: &Sampler,
) -> Result<BindGroup> {
    gpu.create_bind_group_for(layout, &shared.resources(gpu, texture, sampler))
}

impl<'a> Shared<'a> {
    /// The resources of [`lit_bindings`] for this device, with this base texture.
    pub(crate) fn resources(
        &self,
        gpu: &Gpu,
        texture: &'a Texture,
        sampler: &'a Sampler,
    ) -> Vec<Resource<'a>> {
        let mut all = vec![
            Resource::Buffer(self.globals),
            Resource::Texture(texture),
            Resource::Sampler(sampler),
            Resource::Texture(self.shadow_map),
            Resource::Sampler(self.shadow_sampler),
            Resource::Texture(self.contact_depth),
            Resource::Texture(self.occlusion.unwrap_or(texture)),
        ];
        if gpu.capabilities().features.vertex_storage {
            all.push(Resource::Buffer(self.offsets));
        }
        all
    }
}

/// The bindings every lit shader may use, whatever its surface: a type adds its own. The last,
/// the offsets of the blocks, only where the vertex stage reads a storage buffer.
pub(crate) fn lit_bindings(vertex_storage: bool) -> Vec<Binding> {
    let mut all = vec![
        Binding::uniform(0),
        Binding::texture(1),
        Binding::sampler(2),
        Binding::depth_texture(3),
        Binding::comparison_sampler(4),
        Binding::depth_texture(14),
        Binding::texture(30),
    ];
    all.extend(vertex_storage.then(block_offsets));
    all
}

/// The binding of the offsets of the blocks.
fn block_offsets() -> Binding {
    Binding {
        stages: Stages::VERTEX,
        ..Binding::storage(31, true)
    }
}

/// The layout of the passes that only write depth: the globals and the offsets of the blocks.
pub(crate) fn depth_layout(gpu: &Gpu) -> Result<BindLayout> {
    let mut all = vec![Binding::uniform(0)];
    let reads = gpu.capabilities().features.vertex_storage;
    all.extend(reads.then(block_offsets));
    gpu.create_bind_layout("atlas-render depth", &all)
}

/// The bind group of a pass of [`depth_layout`].
pub(crate) fn depth_group(
    gpu: &Gpu,
    layout: &BindLayout,
    globals: &Buffer,
    offsets: &Buffer,
) -> Result<BindGroup> {
    let mut all = vec![Resource::Buffer(globals)];
    if gpu.capabilities().features.vertex_storage {
        all.push(Resource::Buffer(offsets));
    }
    gpu.create_bind_group_for(layout, &all)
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

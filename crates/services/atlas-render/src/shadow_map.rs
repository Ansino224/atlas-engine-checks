//! The GPU side of the sun's shadow: the atlas of its cascades and the depth-only pass that fills
//! it (`shadow.rs` finds the cascades).

use std::ops::Range;

use atlas_core::{AtlasError, Result};
use atlas_math::{Real, Vec3};
use atlas_rhi::{
    BindGroup, BindLayout, BlendMode, Buffer, BufferUsage, Compare, CullMode, DepthAttachment,
    DepthBias, DepthLoad, DepthMode, Frame, Gpu, PassTiming, PipelineDesc, PipelineState,
    PrimitiveTopology, RenderPassDesc, RenderPipeline, Sampler, Texture, TextureFormat,
    TextureUsage,
};

use crate::contact::UNIFORM_FLOATS;
use crate::instances::{Instances, INSTANCE_BYTES};
use crate::lighting::GLOBALS_FLOATS;
use crate::lit::{depth_group, depth_layout, vertex_layouts};
use crate::pass_off::PassesOff;
use crate::plan::DEPTH_FORMAT;
use crate::renderer::bytes;
use crate::shaders::{self, Program};
use crate::shadow::{cascade_matrix, covers, touches, Cascades, MAX_CASCADES, SHADOW_FLOATS};

/// The instances of one mesh drawn into one cascade: a range of the shadow instance buffer, or of
/// the buffer of the still ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CascadeDraw {
    cascade: usize,
    still: bool,
    mesh: usize,
    first: u32,
    count: u32,
}

/// The sun's shadow atlas, its comparison sampler and the depth-only pass that fills it, with the
/// slope bias its pipeline was made with; the casters of each cascade (copies of their instances,
/// one range per cascade and mesh) and the uniform block of each cascade after the first.
pub(crate) struct ShadowMap {
    pub(crate) map: Texture,
    pub(crate) sampler: Sampler,
    /// `None` when the device refused the pass: no shadow is drawn.
    pass: Option<ShadowPass>,
    slope_bias: f32,
    instances: Buffer,
    capacity: u64,
    bytes: Vec<u8>,
    draws: Vec<CascadeDraw>,
    /// The cascades of the last frame that drew the shadow.
    pub(crate) last: Option<Cascades>,
    /// The instances drawn into each cascade in the last frame.
    pub(crate) counts: [u32; MAX_CASCADES],
    /// Off only in the flicker test: the cascades follow the camera without the texel snap.
    pub(crate) snap: bool,
    /// The warnings of the settings last set, until taken.
    pub(crate) warnings: Vec<AtlasError>,
}

/// What the depth-only pass is drawn with.
struct ShadowPass {
    pipeline: RenderPipeline,
    layout: BindLayout,
    /// The pass's group over the frame's globals: the first cascade's matrix is the first.
    group: BindGroup,
    /// Per later cascade, a block of the globals' size holding its matrix, and its group.
    blocks: Vec<(Buffer, BindGroup)>,
}

/// The depth-only pipeline of the shadow pass, each caster pushed away from the light by
/// `slope_bias` times its depth slope (reverse-Z: away is smaller).
fn shadow_pass(
    gpu: &Gpu,
    (globals, offsets): (&Buffer, &Buffer),
    slope_bias: f32,
) -> Result<ShadowPass> {
    let source = shaders::source(Program::Casters)?;
    let source = shaders::for_device(gpu, &source);
    let shader = gpu.create_shader("atlas-render shadow", &source)?;
    let layout = depth_layout(gpu)?;
    let pipeline = gpu.create_pipeline_with(
        &PipelineDesc {
            label: "atlas-render shadow",
            shader: &shader,
            vertex_entry: "vs_shadow",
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
            depth: DepthMode::Write.reversed().with_bias(DepthBias {
                slope_scale: -slope_bias,
                ..DepthBias::default()
            }),
            targets: Some(&[]),
        },
    )?;
    Ok(ShadowPass {
        group: depth_group(gpu, &layout, globals, offsets)?,
        blocks: cascade_blocks(gpu, &layout, offsets)?,
        pipeline,
        layout,
    })
}

fn depth_map(gpu: &Gpu, side: u32) -> Result<Texture> {
    gpu.create_texture(
        "sun shadow",
        side,
        side,
        DEPTH_FORMAT,
        TextureUsage::RENDER_TARGET | TextureUsage::SAMPLED,
    )
}

/// The byte offset of the first shadow matrix in the globals block.
const SHADOW_MATRIX_OFFSET: u64 = ((GLOBALS_FLOATS - SHADOW_FLOATS) * 4) as u64; // fixed: the globals layout, shadow last
/// What the warning of a refused pass calls it.
const SHADOWS: &str = "the sun's shadows"; // fixed: the words of a message
/// The cascade instance buffer's first size, in instances.
const FIRST_CAPACITY: u64 = 64; // fixed: grows to the next power of two of the frame's casters

/// One uniform block of the globals' size per cascade after the first, and its group.
fn cascade_blocks(
    gpu: &Gpu,
    layout: &BindLayout,
    offsets: &Buffer,
) -> Result<Vec<(Buffer, BindGroup)>> {
    (1..MAX_CASCADES)
        .map(|_| {
            let block = gpu.create_buffer_with(
                "shadow cascade",
                BufferUsage::UNIFORM,
                &[0; UNIFORM_FLOATS * 4],
            );
            let group = depth_group(gpu, layout, &block, offsets)?;
            Ok((block, group))
        })
        .collect()
}

fn instance_buffer(gpu: &Gpu, capacity: u64) -> Buffer {
    let size = usize::try_from(capacity).unwrap_or(0) * INSTANCE_BYTES;
    gpu.create_buffer_with("shadow instances", BufferUsage::VERTEX, &vec![0; size])
}

impl ShadowMap {
    /// A one-texel map (bound while no shadow is drawn) and the pass's pipeline with the default
    /// slope bias, `off` when the device refuses it.
    pub(crate) fn new(gpu: &Gpu, buffers: (&Buffer, &Buffer), off: &mut PassesOff) -> Result<Self> {
        let slope_bias = crate::SunShadow::default().slope_bias;
        Ok(Self {
            map: depth_map(gpu, 1)?,
            sampler: gpu.create_comparison_sampler(Compare::GreaterEqual),
            pass: off.optional(SHADOWS, shadow_pass(gpu, buffers, slope_bias))?,
            slope_bias,
            instances: instance_buffer(gpu, FIRST_CAPACITY),
            capacity: FIRST_CAPACITY,
            bytes: Vec::new(),
            draws: Vec::new(),
            last: None,
            counts: [0; MAX_CASCADES],
            snap: true,
            warnings: Vec::new(),
        })
    }

    /// Whether the device took the pass.
    pub(crate) fn works(&self) -> bool {
        self.pass.is_some()
    }

    /// Binds the globals and the offsets of the blocks again: one of them was replaced.
    pub(crate) fn rebind(
        &mut self,
        gpu: &Gpu,
        (globals, offsets): (&Buffer, &Buffer),
    ) -> Result<()> {
        if let Some(pass) = &mut self.pass {
            pass.group = depth_group(gpu, &pass.layout, globals, offsets)?;
            pass.blocks = cascade_blocks(gpu, &pass.layout, offsets)?;
        }
        Ok(())
    }

    /// Makes the pass's pipeline again when `slope_bias` is not the one it has; `off` when the
    /// device refuses it now. `buffers` are the globals and the offsets of the blocks.
    pub(crate) fn set_slope_bias(
        &mut self,
        gpu: &Gpu,
        buffers: (&Buffer, &Buffer),
        slope_bias: f32,
        off: &mut PassesOff,
    ) -> Result<()> {
        if self.slope_bias.to_bits() != slope_bias.to_bits() {
            self.pass = off.optional(SHADOWS, shadow_pass(gpu, buffers, slope_bias))?;
            self.slope_bias = slope_bias;
        }
        Ok(())
    }

    /// Makes the atlas `side` texels wide if it is not; `true` when it was replaced (every bind
    /// group that samples it must be made again).
    pub(crate) fn resize(&mut self, gpu: &Gpu, side: u32) -> Result<bool> {
        if self.map.width() == side {
            return Ok(false);
        }
        self.map = depth_map(gpu, side)?;
        Ok(true)
    }

    /// Keeps `cascades` for the frame: writes each later cascade's camera-relative matrix (for a
    /// camera at `camera`) into its block, and copies into the cascade instance buffer, cascade
    /// by cascade and run by run, the instances of `batch`'s opaque and masked runs whose
    /// bounding sphere (`casters`, one per instance in run order) touches the cascade. The
    /// still ones are drawn from where they are.
    pub(crate) fn collect(
        &mut self,
        gpu: &Gpu,
        (batch, casters): (&Instances, &[(Vec3, Real)]),
        cascades: &Cascades,
        camera: Vec3,
    ) {
        let blocks = self.pass.iter().flat_map(|pass| &pass.blocks);
        for (k, (block, _)) in blocks.enumerate() {
            if k + 1 < cascades.views().len() {
                let matrix = cascade_matrix(cascades, k + 1, camera);
                gpu.write_buffer(block, SHADOW_MATRIX_OFFSET, &bytes(&matrix));
            }
        }
        self.bytes.clear();
        self.draws.clear();
        self.counts = [0; MAX_CASCADES];
        let all = batch.bytes();
        let mut written = 0_u32;
        for (k, view) in cascades.views().iter().enumerate() {
            let mut caster = 0;
            for run in batch.runs().iter().filter(|r| !r.blend && !r.still) {
                let first = written;
                for i in run.first..run.first + run.count {
                    let touched = casters
                        .get(caster)
                        .is_some_and(|(at, r)| touches(view, *at, *r));
                    caster += 1;
                    let start = i as usize * INSTANCE_BYTES;
                    let Some(instance) = all.get(start..start + INSTANCE_BYTES) else {
                        continue;
                    };
                    if touched {
                        self.bytes.extend_from_slice(instance);
                        written += 1;
                    }
                }
                if written > first {
                    self.draws.push(CascadeDraw {
                        cascade: k,
                        still: false,
                        mesh: run.mesh,
                        first,
                        count: written - first,
                    });
                    self.counts[k] += written - first;
                }
            }
            let own = self.draws.len();
            let (draws, count) = (&mut self.draws, &mut self.counts[k]);
            let sees = |anchor, (centre, r)| touches(view, anchor + centre, r);
            let holds = |anchor, (centre, r)| covers(view, anchor + centre, r);
            batch.still.walk(batch.mask(), &sees, &holds, &mut |piece| {
                let mesh = piece.bucket.1;
                *count += piece.count;
                let last = draws.get_mut(own..).and_then(<[CascadeDraw]>::last_mut);
                match last.filter(|l| l.mesh == mesh && l.first + l.count == piece.first) {
                    Some(last) => last.count += piece.count,
                    None => draws.push(CascadeDraw {
                        cascade: k,
                        still: true,
                        mesh,
                        first: piece.first,
                        count: piece.count,
                    }),
                }
            });
        }
        if u64::from(written) > self.capacity {
            self.capacity = u64::from(written).next_power_of_two();
            self.instances = instance_buffer(gpu, self.capacity);
        }
        if !self.bytes.is_empty() {
            gpu.write_buffer(&self.instances, 0, &self.bytes);
        }
        self.last = Some(*cascades);
    }

    /// Draws each cascade's casters into its tile of the atlas (cleared to the far end, 0),
    /// timed into `timing` when given. `draw` binds a mesh and issues its draw for a range of
    /// the cascade instances, or of those of the blocks (`still`).
    pub(crate) fn render(
        &self,
        (gpu, still): (&Gpu, &Buffer),
        frame: &mut Frame,
        timing: Option<&PassTiming<'_>>,
        draw: &dyn Fn(&mut atlas_rhi::RenderPass<'_>, usize, Range<u32>),
    ) -> Result<()> {
        let desc = RenderPassDesc {
            colors: &[],
            depth: Some(DepthAttachment {
                texture: &self.map,
                load: DepthLoad::Clear(0.0),
            }),
        };
        let mut pass = match timing {
            Some(timing) => frame.begin_pass_timed(gpu, &desc, timing)?,
            None => frame.begin_pass(gpu, &desc)?,
        };
        let (Some(cascades), Some(shadow)) = (&self.last, &self.pass) else {
            return Ok(());
        };
        pass.set_pipeline(&shadow.pipeline);
        let mut bound = None;
        let tile = cascades.tile();
        for k in 0..cascades.views().len() {
            let (x, y) = cascades.tile_origin(k);
            pass.set_viewport(x, y, tile, tile);
            let group = match k.checked_sub(1) {
                Some(later) => shadow.blocks.get(later).map(|(_, g)| g),
                None => Some(&shadow.group),
            };
            let Some(group) = group else { continue };
            pass.set_bind_group(group);
            for d in self.draws.iter().filter(|d| d.cascade == k) {
                if bound != Some(d.still) {
                    bound = Some(d.still);
                    pass.set_vertex_buffer(1, if d.still { still } else { &self.instances });
                }
                draw(&mut pass, d.mesh, d.first..d.first + d.count);
            }
        }
        Ok(())
    }
}

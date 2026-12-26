//! The GPU side of materials and of the sun's shadow: the pipelines of each material type
//! (`surface.rs`), one uniform block per material, the bind groups of each (material, base
//! texture) pair a frame uses, and the shadow map with its depth-only pass.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::{Arc, Weak};

use atlas_core::{err, AtlasError, Result};
use atlas_math::{Real, Vec3};
use atlas_rhi::{
    BindGroup, BindLayout, Binding, BlendMode, Buffer, BufferUsage, Compare, CullMode,
    DepthAttachment, DepthBias, DepthLoad, DepthMode, DeviceId, Frame, Gpu, PassTiming,
    PipelineDesc, PipelineState, PrimitiveTopology, RenderPassDesc, RenderPipeline, Resource,
    Sampler, Shader, Texture, TextureFormat, TextureUsage,
};

use crate::behind::{Behind, Pending};
use crate::contact::UNIFORM_FLOATS;
use crate::errors::UNKNOWN_MATERIAL;
use crate::instances::{Facing, Instances, Run, INSTANCE_BYTES};
use crate::lighting::GLOBALS_FLOATS;
use crate::lit::{lit_pipeline, vertex_layouts, Entries, GpuTexture, LitSet, Shared, WHOLE_SET};
use crate::pass_off::PassesOff;
use crate::plan::DEPTH_FORMAT;
use crate::renderer::bytes;
use crate::shaders::{self, Program};
use crate::shadow::{cascade_matrix, touches, Cascades, MAX_CASCADES, SHADOW_FLOATS};
use crate::surface::{Surface, SurfaceMaterial, Variant, VariantKey};
use crate::textures::SamplerCache;
use crate::Slots;

/// The lit template of the material types.
pub(crate) const PBR: Entries = Entries {
    label: "atlas-render pbr",
    vertex: "vs_pbr",
    fragment: "fs_pbr",
    tangents: true,
};

/// The bindings of the plain lit model: globals, base texture and sampler, shadow map and
/// comparison sampler, the depth prepass (14) and the ambient occlusion (30, past the material's).
pub(crate) fn lit_bindings() -> Vec<Binding> {
    vec![
        Binding::uniform(0),
        Binding::texture(1),
        Binding::sampler(2),
        Binding::depth_texture(3),
        Binding::comparison_sampler(4),
        Binding::depth_texture(14),
        Binding::texture(30),
    ]
}

/// What every material of one variant draws with: the bindings and the pipelines.
pub(crate) struct Kind {
    pub(crate) key: VariantKey,
    layout: BindLayout,
    pipelines: LitSet,
    /// Kept for the next variant of the type with the same text, and for the pipelines not made
    /// yet.
    _shader: Option<Arc<Shader>>,
}

impl Kind {
    /// With every pipeline of the set.
    pub(crate) fn new(
        gpu: &Gpu,
        surface: &Surface,
        variant: &Variant,
        target: (TextureFormat, u32),
    ) -> Result<Arc<Self>> {
        Self::with(gpu, surface, variant, target, &WHOLE_SET)
    }

    /// With the pipelines `which` alone; [`Kind::complete`] makes the others.
    pub(crate) fn with(
        gpu: &Gpu,
        surface: &Surface,
        variant: &Variant,
        target: (TextureFormat, u32),
        which: &[(Facing, bool)],
    ) -> Result<Arc<Self>> {
        let mut bindings = lit_bindings();
        for (at, kind) in surface.material_type().bindings() {
            bindings.push(match kind {
                atlas_shader::BindingKind::Uniform => Binding::uniform(at.binding),
                atlas_shader::BindingKind::Texture => Binding::texture(at.binding),
                _ => Binding::sampler(at.binding),
            });
        }
        let layout = gpu.create_bind_layout(PBR.label, &bindings)?;
        let shader = surface.shader(gpu, variant)?;
        let kept = surface.has_variants() || which.len() < WHOLE_SET.len();
        let kind = Self {
            key: variant.key,
            layout,
            pipelines: LitSet::default(),
            _shader: kept.then(|| Arc::clone(&shader)),
        };
        kind.make(gpu, &shader, variant, target, which)?;
        Ok(Arc::new(kind))
    }

    /// Makes the pipelines of the set that are not there.
    pub(crate) fn complete(
        &self,
        gpu: &Gpu,
        surface: &Surface,
        variant: &Variant,
        target: (TextureFormat, u32),
    ) -> Result<()> {
        let shader = surface.shader(gpu, variant)?;
        self.make(gpu, &shader, variant, target, &WHOLE_SET)
    }

    fn make(
        &self,
        gpu: &Gpu,
        shader: &Shader,
        variant: &Variant,
        target: (TextureFormat, u32),
        which: &[(Facing, bool)],
    ) -> Result<()> {
        let constants = variant.constants.iter();
        let constants: Vec<(&str, f64)> = constants.map(|(name, v)| (&**name, *v)).collect();
        let program = (shader, &*constants);
        self.pipelines.make(which, |facing, blend| {
            lit_pipeline(gpu, program, PBR, target, &self.layout, (facing, blend))
        })
    }
}

/// The pipelines of a type and what they are for. One made ahead is kept until a renderer takes
/// it; after that the renderers that draw with it keep it.
pub(crate) struct Made {
    device: DeviceId,
    target: (TextureFormat, u32),
    kind: Weak<Kind>,
    ahead: Option<Arc<Kind>>,
}

impl Made {
    /// Pipelines a renderer draws with.
    pub(crate) fn of(gpu: &Gpu, target: (TextureFormat, u32), kind: &Arc<Kind>) -> Self {
        Self {
            device: gpu.device_id(),
            target,
            kind: Arc::downgrade(kind),
            ahead: None,
        }
    }

    /// Pipelines no renderer draws with yet.
    pub(crate) fn ahead(gpu: &Gpu, target: (TextureFormat, u32), kind: &Arc<Kind>) -> Self {
        Self {
            ahead: Some(Arc::clone(kind)),
            ..Self::of(gpu, target, kind)
        }
    }

    /// Whether a renderer of `target` on the device of `gpu` can draw with them.
    pub(crate) fn serves(&self, gpu: &Gpu, target: (TextureFormat, u32)) -> bool {
        self.target == target && self.device == gpu.device_id() && self.kind.strong_count() > 0
    }

    /// The pipelines, which stay for the renderer that takes them.
    pub(crate) fn look(&self, gpu: &Gpu, target: (TextureFormat, u32)) -> Option<Arc<Kind>> {
        self.kind.upgrade().filter(|_| self.serves(gpu, target))
    }

    /// The pipelines, for a renderer that keeps them from now on.
    pub(crate) fn take(&mut self, gpu: &Gpu, target: (TextureFormat, u32)) -> Option<Arc<Kind>> {
        if !self.serves(gpu, target) {
            return None;
        }
        self.ahead.take().or_else(|| self.kind.upgrade())
    }
}

impl std::fmt::Debug for Made {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Made")
            .field("target", &self.target)
            .field("ahead", &self.ahead.is_some())
            .finish_non_exhaustive()
    }
}

/// A material: its uniform block (`None` for a type that declares nothing), the textures it
/// samples and the slot a draw's texture replaces.
pub(crate) struct Entry {
    /// The variant it is drawn with.
    key: VariantKey,
    /// The root variant, which may draw it until its own is there.
    root: Option<VariantKey>,
    /// What draws it now: its own, the root, or nothing yet.
    kind: Option<Arc<Kind>>,
    block: Option<Buffer>,
    textures: Vec<Option<usize>>,
    base: Option<usize>,
}

/// The materials added to a renderer and what draws them.
pub(crate) struct Materials {
    /// The colour format and the samples of the scene.
    target: (TextureFormat, u32),
    standard: Arc<Surface>,
    /// The pipelines by the key of their variant: the standard type's always, another's while a
    /// material uses it.
    kinds: BTreeMap<VariantKey, Arc<Kind>>,
    /// How many materials use the pipelines of each key.
    users: BTreeMap<VariantKey, usize>,
    all: Slots<Entry>,
    groups: BTreeMap<(usize, Option<usize>), BindGroup>,
    /// Sets of pipelines made here, on the frame.
    made: usize,
    /// Makes the pipelines away from the frame; `None` makes them with the first material.
    pub(crate) behind: Option<Behind>,
}

impl Materials {
    pub(crate) fn new(gpu: &Gpu, color_format: TextureFormat, samples: u32) -> Result<Self> {
        let target = (color_format, samples);
        let standard = Surface::standard()?;
        let kind = Kind::new(gpu, &standard, standard.root(), target)?;
        Ok(Self {
            target,
            kinds: BTreeMap::from([(kind.key, kind)]),
            users: BTreeMap::new(),
            standard,
            all: Slots::default(),
            groups: BTreeMap::new(),
            made: 1,
            behind: None,
        })
    }

    /// Makes the pipelines of a variant of `surface` now.
    fn make(&mut self, gpu: &Gpu, surface: &Surface, variant: &Variant) -> Result<Arc<Kind>> {
        self.made += 1;
        let kind = Kind::new(gpu, surface, variant, self.target)?;
        surface.share(gpu, self.target, &kind);
        self.kinds.insert(kind.key, Arc::clone(&kind));
        Ok(kind)
    }

    /// The pipelines of the variant `key` of `surface`, when there are some.
    fn find(&mut self, gpu: &Gpu, surface: &Surface, key: VariantKey) -> Option<Arc<Kind>> {
        if let Some(kind) = self.kinds.get(&key) {
            return Some(Arc::clone(kind));
        }
        let kind = surface.take_made(gpu, self.target, key)?;
        self.kinds.insert(key, Arc::clone(&kind));
        Some(kind)
    }

    /// Asks for the pipelines of `variant` away from the frame, and before them for those of the
    /// root when there are none and it is of use: the type has another variant, or the device
    /// refused this one. The root, when it may draw the material until then.
    fn ask(
        &mut self,
        gpu: &Gpu,
        surface: &Arc<Surface>,
        variant: &Arc<Variant>,
    ) -> Option<VariantKey> {
        let pending = self.behind.as_ref()?.pending;
        let root = surface.root();
        let stands_in = pending == Pending::Ubershader && root.key != variant.key;
        let there = stands_in && self.find(gpu, surface, root.key).is_some();
        let behind = self.behind.as_mut()?;
        if !behind.waits(variant.key) {
            let of_use = self.users.contains_key(&root.key) || behind.refused(variant.key);
            if stands_in && of_use && !there {
                behind.ask(surface, root);
            }
            behind.ask(surface, variant);
        }
        stands_in.then_some(root.key)
    }

    /// Takes the pipelines that are ready and starts those asked for since the last frame. The
    /// materials they draw get them, whole, with the next bind groups.
    ///
    /// # Errors
    /// `Internal` when the worker cannot be started.
    fn settle(&mut self, gpu: &Gpu) -> Result<()> {
        let Some(behind) = self.behind.as_mut() else {
            return Ok(());
        };
        let kinds = &self.kinds;
        for (surface, variant) in behind.frame(|key| kinds.contains_key(&key))? {
            let key = variant.key;
            if !self.users.contains_key(&key) {
                continue;
            }
            let Some(kind) = self.find(gpu, &surface, key) else {
                // Let go of in between ([`Surface::forget_made`]).
                self.ask(gpu, &surface, &variant);
                continue;
            };
            let stands_in = |e: &Entry| e.root == Some(key) && e.kind.is_none();
            let waiting = self.all.iter();
            let waiting = waiting.filter(|(_, e)| e.key == key || stands_in(e));
            let ids: BTreeSet<usize> = waiting.map(|(id, _)| id).collect();
            for id in &ids {
                if let Some(entry) = self.all.get_mut(*id) {
                    entry.kind = Some(Arc::clone(&kind));
                }
            }
            self.groups.retain(|(m, _), _| !ids.contains(m));
        }
        Ok(())
    }

    /// Whether `material` is drawn as an item without one until its pipelines are there.
    pub(crate) fn placeholder(&self, material: usize) -> bool {
        let shows = |b: &Behind| b.pending == Pending::Placeholder;
        self.behind.as_ref().is_some_and(shows)
            && (self.all.get(material)).is_some_and(|entry| entry.kind.is_none())
    }

    /// The colour format and the samples its pipelines are made for.
    pub(crate) fn target(&self) -> (TextureFormat, u32) {
        self.target
    }

    /// How many sets of pipelines this renderer made itself, the standard type's with them.
    pub(crate) fn made(&self) -> usize {
        self.made
    }

    /// The type a [`crate::Material`] is one of.
    pub(crate) fn standard(&self) -> &Arc<Surface> {
        &self.standard
    }

    /// How many variants there are pipelines of.
    pub(crate) fn kind_count(&self) -> usize {
        self.kinds.len()
    }

    /// Draws the standard type with `source` from now on, a shader with the same bindings.
    #[cfg(test)]
    pub(crate) fn draw_standard_with(&mut self, gpu: &Gpu, source: &str) -> Result<()> {
        let other = self.standard.root().with_source(source);
        let kind = Kind::new(gpu, &self.standard, &other, self.target)?;
        self.kinds.insert(kind.key, kind);
        Ok(())
    }

    /// Adds a material already validated and returns its id. The pipelines of a variant are made
    /// with its first material, unless they were made ahead ([`Surface::prepare`]) or are made
    /// away from the frame ([`crate::behind`]).
    pub(crate) fn add(&mut self, gpu: &Gpu, material: &SurfaceMaterial) -> Result<usize> {
        let surface = &material.surface;
        let variant = surface.variant(material.options)?;
        let (key, mut root) = (variant.key, None);
        let mut kind = self.find(gpu, surface, key);
        if kind.is_none() && self.behind.is_some() {
            root = self.ask(gpu, surface, &variant);
            kind = root.and_then(|root| self.find(gpu, surface, root));
        } else if kind.is_none() {
            kind = Some(self.make(gpu, surface, &variant)?);
        }
        let block = Some(material.block())
            .filter(|bytes| !bytes.is_empty())
            .map(|bytes| gpu.create_buffer_with("material", BufferUsage::UNIFORM, &bytes));
        for key in [Some(key), root].into_iter().flatten() {
            *self.users.entry(key).or_default() += 1;
        }
        Ok(self.all.insert(Entry {
            key,
            root,
            kind,
            block,
            textures: material.textures.clone(),
            base: surface.material_type().base_slot(),
        }))
    }

    /// Frees `material` with its bind groups, and the pipelines of its variant when it was the
    /// last of it; whether it was there.
    pub(crate) fn remove(&mut self, material: usize) -> bool {
        self.groups.retain(|(m, _), _| *m != material);
        let Some(entry) = self.all.remove(material) else {
            return false;
        };
        for key in [Some(entry.key), entry.root].into_iter().flatten() {
            let left = self.users.get(&key).map_or(0, |n| n.saturating_sub(1));
            if left > 0 {
                self.users.insert(key, left);
            } else {
                self.users.remove(&key);
                if key != self.standard.root().key {
                    self.kinds.remove(&key);
                }
            }
        }
        true
    }

    /// Frees the bind groups that show `texture` as the base colour of an item.
    pub(crate) fn forget_texture(&mut self, texture: usize) {
        self.groups.retain(|(_, t), _| *t != Some(texture));
    }

    /// A material that samples `texture`, if there is one.
    pub(crate) fn user_of(&self, texture: usize) -> Option<usize> {
        let mut all = self.all.iter();
        all.find(|(_, entry)| entry.textures.contains(&Some(texture)))
            .map(|(id, _)| id)
    }

    pub(crate) fn len(&self) -> usize {
        self.all.len()
    }

    /// The materials by id.
    pub(crate) fn all(&self) -> &Slots<Entry> {
        &self.all
    }

    /// How many bind groups are held.
    #[cfg(test)]
    pub(crate) fn group_count(&self) -> usize {
        self.groups.len()
    }

    /// Forgets every bind group (the shadow map they bind was replaced).
    pub(crate) fn clear_groups(&mut self) {
        self.groups.clear();
    }

    /// Whether `material` names the texture id `texture`.
    pub(crate) fn uses(&self, material: usize, texture: usize) -> bool {
        let material = self.all.get(material);
        material.is_some_and(|entry| entry.textures.contains(&Some(texture)))
    }

    /// Takes the pipelines that are ready, then makes the bind group of every (material, base
    /// texture) pair of `runs` that has none.
    ///
    /// # Errors
    /// `ATL-RENDER-0015` for an unknown material; the errors of the bind group.
    pub(crate) fn prepare(
        &mut self,
        gpu: &Gpu,
        runs: &[Run],
        shared: Shared<'_>,
        (textures, white, samplers): (&Slots<GpuTexture>, &GpuTexture, &SamplerCache),
    ) -> Result<()> {
        self.settle(gpu)?;
        for run in runs {
            let Some(material) = run.material else {
                continue;
            };
            let key = (material, run.texture);
            let Some(entry) = self.all.get(material) else {
                return Err(err!(
                    UNKNOWN_MATERIAL,
                    material = material,
                    count = self.all.len()
                ));
            };
            if let Some(behind) = self.behind.as_mut() {
                let own = entry.kind.as_ref().is_some_and(|k| k.key == entry.key);
                if !own && !run.shadow_only && behind.waits(entry.key) {
                    behind.miss_draws += u64::from(run.count);
                }
            }
            let Some(kind) = entry.kind.as_ref() else {
                continue;
            };
            if self.groups.contains_key(&key) {
                continue;
            }
            let pick = |id: Option<usize>| -> Result<(&Texture, &Sampler)> {
                let t = id.and_then(|i| textures.get(i)).unwrap_or(white);
                let sampler = samplers.existing(t.sampler).ok_or_else(|| {
                    atlas_core::AtlasError::Internal("a texture's sampler was not made".into())
                })?;
                Ok((&t.texture, sampler))
            };
            let own = entry
                .base
                .and_then(|slot| entry.textures.get(slot).copied().flatten());
            let base = pick(run.texture.or(own))?;
            let mut resources = vec![
                Resource::Buffer(shared.globals),
                Resource::Texture(base.0),
                Resource::Sampler(base.1),
                Resource::Texture(shared.shadow_map),
                Resource::Sampler(shared.shadow_sampler),
                Resource::Texture(shared.contact_depth),
                Resource::Texture(shared.occlusion.unwrap_or(base.0)),
            ];
            resources.extend(entry.block.as_ref().map(Resource::Buffer));
            for (index, slot) in entry.textures.iter().enumerate() {
                if entry.base == Some(index) {
                    continue;
                }
                let (texture, sampler) = pick(*slot)?;
                resources.push(Resource::Texture(texture));
                resources.push(Resource::Sampler(sampler));
            }
            let group = gpu.create_bind_group_for(&kind.layout, &resources)?;
            self.groups.insert(key, group);
        }
        Ok(())
    }

    pub(crate) fn group(&self, material: usize, texture: Option<usize>) -> Option<&BindGroup> {
        self.groups.get(&(material, texture))
    }

    /// The pipeline `material` is drawn with, and the key of its set.
    pub(crate) fn pipeline(
        &self,
        material: usize,
        facing: Facing,
        blend: bool,
    ) -> Option<(&RenderPipeline, VariantKey)> {
        let kind = self.all.get(material)?.kind.as_ref()?;
        Some((kind.pipelines.get(facing, blend)?, kind.key))
    }
}

/// The instances of one mesh drawn into one cascade: a range of the shadow instance buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CascadeDraw {
    cascade: usize,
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
    /// The pass's group over the frame's globals: the first cascade's matrix is the first.
    group: BindGroup,
    /// Per later cascade, a block of the globals' size holding its matrix, and its group.
    blocks: Vec<(Buffer, BindGroup)>,
}

/// The depth-only pipeline of the shadow pass, each caster pushed away from the light by
/// `slope_bias` times its depth slope (reverse-Z: away is smaller).
fn shadow_pass(gpu: &Gpu, globals: &Buffer, slope_bias: f32) -> Result<ShadowPass> {
    let source = shaders::source(Program::Casters)?;
    let shader = gpu.create_shader("atlas-render shadow", &source)?;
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
            uniform_buffers: 1,
            bind_layout: None,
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
        group: gpu.create_bind_group(&pipeline, &[globals]),
        blocks: cascade_blocks(gpu, &pipeline),
        pipeline,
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
fn cascade_blocks(gpu: &Gpu, pipeline: &RenderPipeline) -> Vec<(Buffer, BindGroup)> {
    (1..MAX_CASCADES)
        .map(|_| {
            let block = gpu.create_buffer_with(
                "shadow cascade",
                BufferUsage::UNIFORM,
                &[0; UNIFORM_FLOATS * 4],
            );
            let group = gpu.create_bind_group(pipeline, &[&block]);
            (block, group)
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
    pub(crate) fn new(gpu: &Gpu, globals: &Buffer, off: &mut PassesOff) -> Result<Self> {
        let slope_bias = crate::SunShadow::default().slope_bias;
        Ok(Self {
            map: depth_map(gpu, 1)?,
            sampler: gpu.create_comparison_sampler(Compare::GreaterEqual),
            pass: off.optional(SHADOWS, shadow_pass(gpu, globals, slope_bias))?,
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

    /// Makes the pass's pipeline again when `slope_bias` is not the one it has; `off` when the
    /// device refuses it now.
    pub(crate) fn set_slope_bias(
        &mut self,
        gpu: &Gpu,
        globals: &Buffer,
        slope_bias: f32,
        off: &mut PassesOff,
    ) -> Result<()> {
        if self.slope_bias.to_bits() != slope_bias.to_bits() {
            self.pass = off.optional(SHADOWS, shadow_pass(gpu, globals, slope_bias))?;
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
    /// bounding sphere (`casters`, one per instance in run order) touches the cascade.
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
            for run in batch.runs().iter().filter(|r| !r.blend) {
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
                        mesh: run.mesh,
                        first,
                        count: written - first,
                    });
                    self.counts[k] += written - first;
                }
            }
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
    /// the cascade instances.
    pub(crate) fn render(
        &self,
        gpu: &Gpu,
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
        pass.set_vertex_buffer(1, &self.instances);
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
                draw(&mut pass, d.mesh, d.first..d.first + d.count);
            }
        }
        Ok(())
    }
}

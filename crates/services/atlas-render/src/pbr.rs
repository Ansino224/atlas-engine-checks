//! The GPU side of materials: the pipelines of each material type
//! (`surface.rs`), one uniform block per material, the bind groups of each (material, base
//! texture) pair a frame uses.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Weak};

use atlas_core::{err, Result};
use atlas_rhi::{
    BindGroup, BindLayout, Binding, Buffer, BufferUsage, DeviceId, Gpu, RenderPipeline, Resource,
    Sampler, Shader, Texture, TextureFormat,
};

use crate::behind::{Behind, Pending};
use crate::errors::UNKNOWN_MATERIAL;
use crate::instances::{Facing, Run};
use crate::lit::{lit_bindings, lit_pipeline, Entries, GpuTexture, LitSet, Shared, WHOLE_SET};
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
        let mut bindings = lit_bindings(gpu.capabilities().features.vertex_storage);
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
            let mut resources = shared.resources(gpu, base.0, base.1);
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

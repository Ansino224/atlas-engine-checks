//! A material type ready to draw with (shader-system SH-4): the lit template of the engine
//! (`pbr.wgsl`) joined with the type's `surface` function and its generated declarations,
//! validated and checked against the pass without a graphics card, and a material of such a type.
//!
//! A type with options (SH-5) is drawn as one [`Variant`] per choice its materials make, each
//! composed when the first of them needs it and never otherwise; past the budget of the project
//! the root variant, which reads every choice from the material, draws the rest.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};

use atlas_core::{err, Result};
use atlas_math::fnv1a64;
use atlas_rhi::{BindingKind as Bound, DeviceId, Gpu, Shader, TextureFormat};
use atlas_shader::{
    compile_kept, Binding, BindingKind, Budget, Library, MaterialType, OptionMode, PassContract,
    ShaderCache, ShaderRules, Stage,
};

use crate::aa::ResolvedAa;
use crate::errors::INVALID_MATERIAL;
use crate::lit::{lit_bindings, PIPELINE_SET, SOLID};
use crate::pbr::{Kind, Made, PBR};
use crate::shaders::{for_device, library};

/// The module that calls the `surface` function.
const TEMPLATE: &str = "atlas::pbr"; // fixed: the lit template of shaders.rs

/// What the pipelines of a variant are kept by: the hash of its shader and the choices that are
/// constants of the pipeline. Two types with one shader share them, and a value never asks for
/// another.
pub(crate) type VariantKey = (u64, u32);

/// One way a type is drawn: its composed shader and the constants its pipelines give it.
#[derive(Clone, Debug)]
pub(crate) struct Variant {
    pub(crate) key: VariantKey,
    source: Arc<str>,
    /// The hash of `source`.
    text: u64,
    pub(crate) constants: Vec<(String, f64)>,
}

impl Variant {
    /// The variant of `source`, whose choices `options` are the `constants`.
    fn new(source: &str, options: u32, constants: Vec<(String, f64)>) -> Self {
        let text = fnv1a64(source.as_bytes());
        Self {
            key: (text, options),
            source: source.into(),
            text,
            constants,
        }
    }

    /// The same variant drawn with another text.
    #[cfg(test)]
    pub(crate) fn with_source(&self, source: &str) -> Self {
        Self {
            key: self.key,
            ..Self::new(source, self.key.1, self.constants.clone())
        }
    }
}

/// A material type composed and checked. Making one needs no graphics card, so a broken surface
/// is an error at its file and line before anything is drawn.
#[derive(Debug)]
pub struct Surface {
    ty: MaterialType,
    /// The variant that reads every option from the material: the only one of a type without.
    root: Arc<Variant>,
    /// What the other variants are composed from; empty for a type without options.
    library: Library,
    budget: Budget,
    unread: Vec<String>,
    /// Where its composed shaders are kept between runs.
    cache: Option<Arc<dyn ShaderCache>>,
    /// The variants the materials needed, by the choices built into them.
    variants: Mutex<BTreeMap<u32, Arc<Variant>>>,
    /// The pipelines last made of each: renderers of one device and target share them.
    made: Mutex<BTreeMap<VariantKey, Made>>,
    /// The sets of [`Surface::first_look`] that are not whole: no renderer of this surface takes
    /// one before [`Surface::prepare`] made the rest of it.
    begun: Mutex<BTreeMap<VariantKey, Made>>,
    /// The compiled modules that a variant draws with, by the hash of their text.
    shaders: Mutex<BTreeMap<u64, (DeviceId, Weak<Shader>)>>,
}

fn lock<T>(table: &Mutex<T>) -> MutexGuard<'_, T> {
    table.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the lit pass calls and sets, the type's own bindings aside.
fn lit_contract() -> PassContract {
    PassContract {
        name: "lit".to_owned(),
        entry_points: vec![
            (Stage::Vertex, PBR.vertex.to_owned()),
            (Stage::Fragment, PBR.fragment.to_owned()),
        ],
        bindings: lit_bindings(true)
            .iter()
            .map(|b| {
                let kind = match b.kind {
                    Bound::Uniform => BindingKind::Uniform,
                    Bound::Texture | Bound::DepthTexture => BindingKind::Texture,
                    Bound::Sampler | Bound::ComparisonSampler => BindingKind::Sampler,
                    Bound::Storage { read_only: true } => BindingKind::Storage,
                    Bound::Storage { read_only: false } => BindingKind::StorageWritable,
                };
                (Binding::new(0, b.binding), kind)
            })
            .collect(),
    }
}

/// What the scenes of a renderer with `color_format` and `samples` are drawn into.
fn scene_target(color_format: TextureFormat, samples: u32) -> (TextureFormat, u32) {
    let aa = ResolvedAa {
        samples,
        ..ResolvedAa::OFF
    };
    (aa.scene_format(color_format), samples)
}

impl Surface {
    /// Joins `ty` with the engine's template. `modules` are the shader modules of the project,
    /// each an import name (`project::rock`), its file and its text; the type's template and
    /// what it imports are among them.
    ///
    /// # Errors
    /// `ATL-SHADER-0001` to `0004` at the file and line the author wrote: a module or a
    /// `surface` function that is not there, WGSL that does not validate, a binding the pass
    /// does not set.
    pub fn compile(ty: MaterialType, modules: &[(String, String, String)]) -> Result<Arc<Self>> {
        Self::compile_with(ty, modules, &ShaderRules::default())
    }

    /// As [`Surface::compile`], in a project with these rules: the options whose feature it
    /// leaves out are no part of the type, and its variants stay inside the budget.
    ///
    /// # Errors
    /// As [`Surface::compile`]; the variant that is checked here is the one that can draw every
    /// material of the type.
    pub fn compile_with(
        ty: MaterialType,
        modules: &[(String, String, String)],
        rules: &ShaderRules,
    ) -> Result<Arc<Self>> {
        Self::compile_kept(ty, modules, rules, None)
    }

    /// As [`Surface::compile_with`], taking from `cache` the shaders composed before from the
    /// same type, modules, options and engine, and keeping the new ones there.
    ///
    /// # Errors
    /// As [`Surface::compile_with`].
    pub fn compile_kept(
        ty: MaterialType,
        modules: &[(String, String, String)],
        rules: &ShaderRules,
        cache: Option<Arc<dyn ShaderCache>>,
    ) -> Result<Arc<Self>> {
        let ty = ty.stripped(&rules.features);
        let mut library = library();
        for (name, file, text) in modules {
            library.add(name, file, text);
        }
        let (modes, contract) = (ty.root_modes(), lit_contract());
        let kept = cache.as_deref();
        let root = compile_kept(&library, TEMPLATE, &ty, &contract, (&*modes, 0), kept)?;
        if ty.options().is_empty() {
            library = Library::new();
        }
        Ok(Arc::new(Self {
            root: Arc::new(Variant::new(&root.text, 0, Vec::new())),
            ty,
            library,
            budget: rules.budget,
            unread: root.unread,
            cache,
            variants: Mutex::default(),
            made: Mutex::default(),
            begun: Mutex::default(),
            shaders: Mutex::default(),
        }))
    }

    /// Composes and checks the variant that draws a material whose choices are `options`
    /// ([`MaterialType::option_bits`]), when it is not there yet. The first material of the
    /// variant does it otherwise, on the thread that draws.
    ///
    /// # Errors
    /// As [`Surface::compile`]: an `@if` may leave out what the rest of the surface needs.
    pub fn compose(&self, options: u32) -> Result<()> {
        self.variant(options).map(|_| ())
    }

    /// How many pipelines a variant has: a blend state times the faces it leaves out.
    pub const PIPELINES: u32 = PIPELINE_SET; // fixed: what the renderer makes of each

    /// The hash of the composed shader that draws a material whose choices are `options`.
    ///
    /// # Errors
    /// As [`Surface::compose`].
    pub fn shader_hash(&self, options: u32) -> Result<u64> {
        Ok(self.variant(options)?.text)
    }

    /// The ids of the options that no module of the surface reads.
    #[must_use]
    pub fn unread_options(&self) -> &[String] {
        &self.unread
    }

    /// The variant that draws a material whose choices are `options`.
    pub(crate) fn variant(&self, options: u32) -> Result<Arc<Variant>> {
        use OptionMode::{Specialize, Static};
        let (ty, modes) = (&self.ty, self.ty.option_modes());
        let (text, baked) = (
            ty.mode_mask(&modes, &[Static]),
            ty.mode_mask(&modes, &[Static, Specialize]),
        );
        if baked == 0 {
            return Ok(Arc::clone(&self.root));
        }
        let bits = options & baked;
        // Held while composing: two loads never compose one variant twice.
        let mut variants = lock(&self.variants);
        if let Some(variant) = variants.get(&bits) {
            return Ok(Arc::clone(variant));
        }
        let same_text = variants
            .iter()
            .find(|(other, _)| (*other ^ bits) & text == 0)
            .map(|(_, variant)| Arc::clone(&variant.source));
        let mut texts: Vec<u32> = variants.keys().map(|bits| bits & text).collect();
        texts.sort_unstable();
        texts.dedup();
        let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
        let pipelines = count(variants.len() + 1).saturating_mul(PIPELINE_SET);
        let modules = count(texts.len()).saturating_add(u32::from(same_text.is_none()));
        if pipelines > self.budget.pipelines || modules > self.budget.variants {
            return Ok(Arc::clone(&self.root));
        }
        let source = if let Some(source) = same_text {
            source
        } else {
            let contract = lit_contract();
            let choice = (&*modes, bits);
            let kept = self.cache.as_deref();
            compile_kept(&self.library, TEMPLATE, ty, &contract, choice, kept)?
                .text
                .into()
        };
        let constants = ty.option_constants(&modes, bits);
        let variant = Arc::new(Variant::new(&source, bits & !text, constants));
        variants.insert(bits, Arc::clone(&variant));
        Ok(variant)
    }

    /// Whether the type may have more variants than its root.
    pub(crate) fn has_variants(&self) -> bool {
        !self.ty.options().is_empty()
    }

    /// How many variants its materials needed, the root aside.
    #[must_use]
    pub fn variant_count(&self) -> usize {
        lock(&self.variants).len()
    }

    /// The compiled module of `variant`, shared by the variants with the same text.
    pub(crate) fn shader(&self, gpu: &Gpu, variant: &Variant) -> Result<Arc<Shader>> {
        let known = lock(&self.shaders)
            .get(&variant.text)
            .filter(|(device, _)| *device == gpu.device_id())
            .and_then(|(_, shader)| shader.upgrade());
        if let Some(shader) = known {
            return Ok(shader);
        }
        let shader = Arc::new(gpu.create_shader(PBR.label, &for_device(gpu, &variant.source))?);
        let entry = (gpu.device_id(), Arc::downgrade(&shader));
        lock(&self.shaders).insert(variant.text, entry);
        Ok(shader)
    }

    /// The engine's own type ([`MaterialType::standard`]), made once.
    ///
    /// # Errors
    /// As [`Surface::compile`], if the engine's own modules were broken (a test keeps them
    /// whole).
    pub fn standard() -> Result<Arc<Self>> {
        static STANDARD: OnceLock<Arc<Surface>> = OnceLock::new();
        if let Some(made) = STANDARD.get() {
            return Ok(Arc::clone(made));
        }
        let made = Self::compile(MaterialType::standard(), &[])?;
        Ok(Arc::clone(STANDARD.get_or_init(|| made)))
    }

    /// Makes the pipelines of a material of the type whose choices are `options`, for the
    /// renderers of [`crate::Renderer::with_samples`] with `color_format` and `samples` on the
    /// device of `gpu`, on the thread that calls it ([`Gpu::for_worker`]): the first
    /// [`crate::Renderer::add_surface_material`] there takes them instead of making its own, which
    /// costs the frame milliseconds. Does nothing when there are some; those no renderer takes go
    /// with the surface.
    ///
    /// # Errors
    /// The errors of [`Surface::compose`] and of making the pipelines; the surface is as before.
    pub fn prepare(
        &self,
        gpu: &Gpu,
        (color_format, samples): (TextureFormat, u32),
        options: u32,
    ) -> Result<()> {
        let target = scene_target(color_format, samples);
        let variant = self.variant(options)?;
        self.make_ahead(gpu, target, &variant)
    }

    /// The surface as a preview draws it: with the one pipeline of closed, opaque shapes that are
    /// not mirrored, so the picture of an edited shader need not wait for the whole set. A shape
    /// of another kind is not drawn with it. [`Surface::prepare`] of this surface then makes the
    /// others of the set, and gives its renderers nothing before.
    ///
    /// # Errors
    /// As [`Surface::prepare`], of that pipeline.
    pub fn first_look(
        &self,
        gpu: &Gpu,
        (color_format, samples): (TextureFormat, u32),
        options: u32,
    ) -> Result<Arc<Self>> {
        let target = scene_target(color_format, samples);
        let variant = self.variant(options)?;
        let there = |table: &Mutex<BTreeMap<VariantKey, Made>>| {
            let table = lock(table);
            table.get(&variant.key).and_then(|m| m.look(gpu, target))
        };
        let known = there(&self.made).or_else(|| there(&self.begun));
        let kind = if let Some(kind) = known {
            kind
        } else {
            let kind = Kind::with(gpu, self, &variant, target, &SOLID)?;
            lock(&self.begun).insert(kind.key, Made::ahead(gpu, target, &kind));
            kind
        };
        let made = BTreeMap::from([(kind.key, Made::ahead(gpu, target, &kind))]);
        let variants = lock(&self.variants).clone();
        Ok(Arc::new(Self {
            ty: self.ty.clone(),
            root: Arc::clone(&self.root),
            library: self.library.clone(),
            budget: self.budget,
            unread: self.unread.clone(),
            cache: self.cache.clone(),
            variants: Mutex::new(variants),
            made: Mutex::new(made),
            begun: Mutex::default(),
            shaders: Mutex::default(),
        }))
    }

    /// [`Surface::prepare`] of `variant` for the scenes of `target`.
    pub(crate) fn make_ahead(
        &self,
        gpu: &Gpu,
        target: (TextureFormat, u32),
        variant: &Variant,
    ) -> Result<()> {
        let made = lock(&self.made)
            .get(&variant.key)
            .is_some_and(|m| m.serves(gpu, target));
        if !made {
            let begun = lock(&self.begun).remove(&variant.key);
            let kind = if let Some(kind) = begun.and_then(|mut m| m.take(gpu, target)) {
                kind.complete(gpu, self, variant, target)?;
                kind
            } else {
                Kind::new(gpu, self, variant, target)?
            };
            lock(&self.made).insert(kind.key, Made::ahead(gpu, target, &kind));
        }
        Ok(())
    }

    /// Lets go of the pipelines made ahead that no renderer took.
    pub fn forget_made(&self) {
        lock(&self.made).clear();
        lock(&self.begun).clear();
    }

    /// The pipelines of the variant for this device and target, made ahead or by another
    /// renderer.
    pub(crate) fn take_made(
        &self,
        gpu: &Gpu,
        target: (TextureFormat, u32),
        variant: VariantKey,
    ) -> Option<Arc<Kind>> {
        lock(&self.made).get_mut(&variant)?.take(gpu, target)
    }

    /// Lets other renderers of the device and target use `kind` while it lives.
    pub(crate) fn share(&self, gpu: &Gpu, target: (TextureFormat, u32), kind: &Arc<Kind>) {
        lock(&self.made).insert(kind.key, Made::of(gpu, target, kind));
    }

    /// The type, without the options the project left out.
    #[must_use]
    pub fn material_type(&self) -> &MaterialType {
        &self.ty
    }

    /// The variant that can draw every material of the type.
    pub(crate) fn root(&self) -> &Arc<Variant> {
        &self.root
    }

    /// The hash of the composed shader of the root variant: two types with one shader have one
    /// key, and a value never changes it.
    #[must_use]
    pub fn key(&self) -> u64 {
        self.root.text
    }
}

/// A material of a type: its values and textures, in the order the type declares them.
#[derive(Clone, Debug)]
pub struct SurfaceMaterial {
    /// The type.
    pub surface: Arc<Surface>,
    /// One value per parameter; a kind of fewer than four numbers uses the first ones.
    pub params: Vec<[f64; 4]>,
    /// The texture id of each slot (from [`crate::Renderer::add_texture`]); `None` is white, and
    /// the flat normal in a normal map.
    pub textures: Vec<Option<usize>>,
    /// The choices of its options ([`MaterialType::option_bits`]); 0 for a type without.
    pub options: u32,
}

impl SurfaceMaterial {
    /// Checks that there is one finite value per parameter and one entry per slot, and that
    /// every texture is `known`.
    ///
    /// # Errors
    /// `ATL-RENDER-0014` for the first that is not.
    pub fn validate(&self, known: &dyn Fn(usize) -> bool) -> Result<()> {
        let invalid = |reason: String| err!(INVALID_MATERIAL, reason = reason);
        let ty = self.surface.material_type();
        for (what, given, declared) in [
            ("parameters", self.params.len(), ty.params().len()),
            ("textures", self.textures.len(), ty.textures().len()),
        ] {
            if given != declared {
                return Err(invalid(format!(
                    "it has {given} {what}, and its type declares {declared}"
                )));
            }
        }
        for (param, value) in ty.params().iter().zip(&self.params) {
            if !value.iter().all(|v| v.is_finite()) {
                return Err(invalid(format!("`{}` is not finite", param.name)));
            }
        }
        if let Some(t) = self.textures.iter().flatten().find(|t| !known(**t)) {
            return Err(invalid(format!(
                "it names texture {t}, which is not in the renderer"
            )));
        }
        Ok(())
    }

    /// The bytes of its block.
    pub(crate) fn block(&self) -> Vec<u8> {
        let bound: Vec<bool> = self.textures.iter().map(Option::is_some).collect();
        let ty = self.surface.material_type();
        ty.block(&self.params, &bound, self.options)
    }
}

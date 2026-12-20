//! A material type ready to draw with (shader-system SH-4): the lit template of the engine
//! (`pbr.wgsl`) joined with the type's `surface` function and its generated declarations,
//! validated and checked against the pass without a graphics card, and a material of such a type.

use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use atlas_core::{err, Result};
use atlas_math::fnv1a64;
use atlas_rhi::{BindingKind as Bound, Gpu, TextureFormat};
use atlas_shader::{compile_material, Binding, BindingKind, MaterialType, PassContract, Stage};

use crate::aa::ResolvedAa;
use crate::errors::INVALID_MATERIAL;
use crate::pbr::{lit_bindings, Kind, Made, PBR};
use crate::shaders::library;

/// The module that calls the `surface` function.
const TEMPLATE: &str = "atlas::pbr"; // fixed: the lit template of shaders.rs

/// A material type composed and checked. Making one needs no graphics card, so a broken surface
/// is an error at its file and line before anything is drawn.
#[derive(Debug)]
pub struct Surface {
    ty: MaterialType,
    source: String,
    key: u64,
    /// The pipelines of the type last made: renderers of one device and target share them.
    made: Mutex<Option<Made>>,
}

/// What the lit pass calls and sets, the type's own bindings aside.
fn lit_contract() -> PassContract {
    PassContract {
        name: "lit".to_owned(),
        entry_points: vec![
            (Stage::Vertex, PBR.vertex.to_owned()),
            (Stage::Fragment, PBR.fragment.to_owned()),
        ],
        bindings: lit_bindings()
            .iter()
            .map(|b| {
                let kind = match b.kind {
                    Bound::Uniform => BindingKind::Uniform,
                    Bound::Texture | Bound::DepthTexture => BindingKind::Texture,
                    Bound::Sampler | Bound::ComparisonSampler => BindingKind::Sampler,
                    Bound::Storage { .. } => BindingKind::Other,
                };
                (Binding::new(0, b.binding), kind)
            })
            .collect(),
    }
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
        let mut library = library();
        for (name, file, text) in modules {
            library.add(name, file, text);
        }
        let composed = compile_material(&library, TEMPLATE, &ty, &lit_contract())?;
        let source = composed.text().to_owned();
        Ok(Arc::new(Self {
            key: fnv1a64(source.as_bytes()),
            ty,
            source,
            made: Mutex::default(),
        }))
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

    /// Makes the pipelines of the type for the renderers of [`crate::Renderer::with_samples`] with
    /// `color_format` and `samples` on the device of `gpu`, on the thread that calls it ([`Gpu::for_worker`]): the first
    /// [`crate::Renderer::add_surface_material`] there takes them instead of making its own, which
    /// costs the frame milliseconds. Does nothing when there are some; those no renderer takes go
    /// with the surface.
    ///
    /// # Errors
    /// The errors of making the pipelines; the surface is as before.
    pub fn prepare(&self, gpu: &Gpu, color_format: TextureFormat, samples: u32) -> Result<()> {
        let aa = ResolvedAa {
            samples,
            ..ResolvedAa::OFF
        };
        let target = (aa.scene_format(color_format), samples);
        if self.made().as_ref().is_some_and(|m| m.serves(gpu, target)) {
            return Ok(());
        }
        let kind = Kind::new(gpu, self, &self.source, target)?;
        *self.made() = Some(Made::ahead(gpu, target, &kind));
        Ok(())
    }

    /// Lets go of the pipelines made ahead that no renderer took.
    pub fn forget_made(&self) {
        *self.made() = None;
    }

    /// The pipelines for this device and target, made ahead or by another renderer.
    pub(crate) fn take_made(&self, gpu: &Gpu, target: (TextureFormat, u32)) -> Option<Arc<Kind>> {
        self.made().as_mut()?.take(gpu, target)
    }

    /// Lets other renderers of the device and target use `kind` while it lives.
    pub(crate) fn share(&self, gpu: &Gpu, target: (TextureFormat, u32), kind: &Arc<Kind>) {
        *self.made() = Some(Made::of(gpu, target, kind));
    }

    fn made(&self) -> MutexGuard<'_, Option<Made>> {
        self.made.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The type.
    #[must_use]
    pub fn material_type(&self) -> &MaterialType {
        &self.ty
    }

    /// The composed WGSL.
    pub(crate) fn source(&self) -> &str {
        &self.source
    }

    /// What the pipelines of the type are kept by: the hash of the composed shader, so two
    /// types with one shader share them and a value never asks for another.
    #[must_use]
    pub fn key(&self) -> u64 {
        self.key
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
        self.surface.material_type().block(&self.params, &bound)
    }
}

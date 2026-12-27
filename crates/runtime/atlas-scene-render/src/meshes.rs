//! The CPU meshes, textures and materials a scene draws (and the editor picks against): the built-in unit cuboid
//! and sphere, and the parts of converted models with their textures, by name.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use atlas_math::{Aabb, Mat4, Real, Vec3};
use atlas_render::{Material, MeshData, Mips, SamplerDesc, Surface, SurfaceMaterial, WarmUp};

use crate::items::Shape;

/// Segments of the built-in sphere.
pub const SPHERE_SEGMENTS: u32 = 24; // fixed: round at viewport sizes, 1 152 triangles

/// One drawable part of a model: a mesh with its base colour, base-colour texture and, when
/// the file gives it one, its PBR material.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelPart {
    /// The mesh, in the model's frame (the node matrix is already applied).
    pub mesh: MeshData,
    /// The matrix of the part's node in the model's frame, composed in `Real`.
    pub matrix: Mat4,
    /// Linear RGBA base colour.
    pub color: [f32; 4],
    /// The texture name in the library, if any.
    pub texture: Option<String>,
    /// The material name in the library: the part is shaded with the standard PBR model.
    pub material: Option<String>,
}

/// A standard PBR material with its textures by library name. The base colour and its texture
/// travel with the items (`color`, `texture`, which a `Mesh` component may override), so
/// `material.base_colour` is white and the material names no base texture of its own.
#[derive(Clone, Debug, PartialEq)]
pub struct MaterialData {
    /// The parameters; its texture ids are unused (see [`MaterialData::resolve`]).
    pub material: Material,
    /// Roughness in green, metallic in blue (linear).
    pub metallic_roughness_texture: Option<String>,
    /// The normal map (linear).
    pub normal_texture: Option<String>,
    /// Ambient occlusion in red (linear).
    pub occlusion_texture: Option<String>,
    /// The emissive texture (sRGB).
    pub emissive_texture: Option<String>,
}

impl MaterialData {
    /// The renderer's material with each texture name turned into an id by `id`; a name `id`
    /// does not know is no texture.
    pub fn resolve(&self, id: &mut dyn FnMut(&str) -> Option<usize>) -> Material {
        let mut look = |name: &Option<String>| name.as_deref().and_then(&mut *id);
        Material {
            base_colour_texture: None,
            metallic_roughness_texture: look(&self.metallic_roughness_texture),
            normal_texture: look(&self.normal_texture),
            occlusion_texture: look(&self.occlusion_texture),
            emissive_texture: look(&self.emissive_texture),
            ..self.material
        }
    }

    /// The texture names it uses, in slot order.
    pub fn texture_names(&self) -> impl Iterator<Item = &str> {
        [
            &self.metallic_roughness_texture,
            &self.normal_texture,
            &self.occlusion_texture,
            &self.emissive_texture,
        ]
        .into_iter()
        .filter_map(|t| t.as_deref())
    }
}

/// A material of a type with its own surface (a `material` document, SH-4), its textures by
/// library name. It says the whole look of what it is on: the colour and the texture of the
/// model are not used, only those the `Mesh` component gives.
#[derive(Clone, Debug)]
pub struct SurfaceData {
    /// The type.
    pub surface: Arc<Surface>,
    /// One value per parameter of the type.
    pub params: Vec<[f64; 4]>,
    /// The texture in each slot of the type.
    pub textures: Vec<Option<String>>,
    /// The choices of its options ([`atlas_render::SurfaceMaterial::options`]).
    pub options: u32,
}

impl SurfaceData {
    /// The renderer's material with each texture name turned into an id by `id`; a name `id`
    /// does not know is no texture.
    pub fn resolve(&self, id: &mut dyn FnMut(&str) -> Option<usize>) -> SurfaceMaterial {
        let look = |name: &Option<String>| name.as_deref().and_then(&mut *id);
        SurfaceMaterial {
            surface: Arc::clone(&self.surface),
            params: self.params.clone(),
            textures: self.textures.iter().map(look).collect(),
            options: self.options,
        }
    }
}

/// An RGBA8 picture and how it is sampled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextureData {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Row-major RGBA, top row first; empty once a host has uploaded it and released the
    /// pixels ([`MeshLibrary::release_pixels`]).
    pub rgba: Vec<u8>,
    /// The colour channels are sRGB (else linear).
    pub srgb: bool,
    /// The filters, wrapping and anisotropy it is drawn with.
    pub sampler: SamplerDesc,
}

impl TextureData {
    /// Whether the pixels are still held (they are dropped after the first upload).
    #[must_use]
    pub fn has_pixels(&self) -> bool {
        !self.rgba.is_empty()
    }
}

/// The variants of the materials a library was given ([`MeshLibrary::record_variants`]), in the
/// order they came; clones share the list.
#[derive(Clone, Debug, Default)]
pub struct VariantLog(Arc<Mutex<WarmUp>>);

impl VariantLog {
    fn add(&self, material: &SurfaceData) {
        let ty = material.surface.material_type();
        // The engine's own type is no file, and every renderer has it.
        if ty.file() != atlas_assets::STANDARD {
            let options = ty.describe_options(material.options);
            let mut list = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            list.add(ty.file(), &options);
        }
    }

    /// The list until now.
    #[must_use]
    pub fn list(&self) -> WarmUp {
        let list = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        list.clone()
    }
}

/// The meshes and textures of a scene, by name.
#[derive(Clone, Debug)]
pub struct MeshLibrary {
    cuboid: MeshData,
    sphere: MeshData,
    models: BTreeMap<String, Vec<(ModelPart, Aabb)>>,
    textures: BTreeMap<String, TextureData>,
    materials: BTreeMap<String, MaterialData>,
    surfaces: BTreeMap<String, SurfaceData>,
    /// The mips of the textures loaded on a worker (BL-1), by texture name.
    mips: BTreeMap<String, Arc<Mips>>,
    /// How many times something was forgotten.
    removals: u64,
    /// The variants of the materials it is given, when a host asked for them.
    seen: Option<VariantLog>,
}

impl Default for MeshLibrary {
    fn default() -> Self {
        Self {
            cuboid: MeshData::cuboid([0.5; 3]),
            sphere: MeshData::uv_sphere(0.5, SPHERE_SEGMENTS),
            models: BTreeMap::new(),
            textures: BTreeMap::new(),
            materials: BTreeMap::new(),
            surfaces: BTreeMap::new(),
            mips: BTreeMap::new(),
            removals: 0,
            seen: None,
        }
    }
}

/// The box around a mesh's positions (an empty mesh is a point at the origin).
#[must_use]
pub fn mesh_bounds(mesh: &MeshData) -> Aabb {
    let mut points = mesh
        .positions
        .iter()
        .map(|p| Vec3::new(Real::from(p[0]), Real::from(p[1]), Real::from(p[2])));
    let Some(first) = points.next() else {
        return Aabb::new(Vec3::ZERO, Vec3::ZERO);
    };
    points.fold(Aabb::new(first, first), |b, p| {
        Aabb::new(b.min.min(p), b.max.max(p))
    })
}

/// A part and the box around its mesh.
pub(crate) type Bounded = (ModelPart, Aabb);

/// `parts` with the box around each mesh.
pub(crate) fn bounded(parts: Vec<ModelPart>) -> Vec<Bounded> {
    let boxed = parts.into_iter().map(|p| {
        let b = mesh_bounds(&p.mesh);
        (p, b)
    });
    boxed.collect()
}

impl MeshLibrary {
    /// The mesh of a shape.
    #[must_use]
    pub fn mesh(&self, shape: &Shape) -> Option<&MeshData> {
        match shape {
            Shape::Cuboid => Some(&self.cuboid),
            Shape::Sphere => Some(&self.sphere),
            Shape::Model { model, part } => self.models.get(model)?.get(*part).map(|p| &p.0.mesh),
        }
    }

    /// The box around a shape's mesh, in its own frame.
    #[must_use]
    pub fn bounds(&self, shape: &Shape) -> Option<Aabb> {
        match shape {
            Shape::Cuboid | Shape::Sphere => Some(Aabb::new(Vec3::splat(-0.5), Vec3::splat(0.5))),
            Shape::Model { model, part } => self.models.get(model)?.get(*part).map(|p| p.1),
        }
    }

    /// Adds (or replaces) a model's parts.
    pub fn add_model(&mut self, name: &str, parts: Vec<ModelPart>) {
        self.add_bounded(name, bounded(parts));
    }

    /// Adds (or replaces) a model's parts with their boxes, which a worker found.
    pub(crate) fn add_bounded(&mut self, name: &str, parts: Vec<Bounded>) {
        self.models.insert(name.to_owned(), parts);
    }

    /// Forgets everything that was added.
    pub fn clear(&mut self) {
        *self = Self {
            removals: self.removals + 1,
            ..Self::default()
        };
    }

    /// The bytes the model, material or picture `name` takes, its own pictures counted at their
    /// size on the graphics card (also the ones whose pixels were released).
    #[must_use]
    pub fn bytes_of(&self, name: &str) -> usize {
        let own = format!("{name}/");
        let pictures = self.textures.iter();
        let pictures = pictures.filter(|(t, _)| *t == name || t.starts_with(&own));
        let texels = pictures.map(|(_, t)| t.width as usize * t.height as usize);
        let meshes = self.model(name).map(|p| crate::table::mesh_bytes(&p.mesh));
        // Four bytes a texel and a third more of mips.
        meshes.chain(texels.map(|t| t * 16 / 3)).sum()
    }

    /// Whether a model of this name was added.
    #[must_use]
    pub fn has_model(&self, name: &str) -> bool {
        self.models.contains_key(name)
    }

    /// The parts of a model.
    pub fn model(&self, name: &str) -> impl Iterator<Item = &ModelPart> {
        self.models.get(name).into_iter().flatten().map(|p| &p.0)
    }

    /// Adds (or replaces) a texture.
    pub fn add_texture(&mut self, name: &str, texture: TextureData) {
        self.mips.remove(name);
        self.textures.insert(name.to_owned(), texture);
    }

    /// Adds (or replaces) a texture with the mips a worker made for it (BL-1): a renderer
    /// uploads them instead of making them on the frame.
    pub fn add_texture_with_mips(&mut self, name: &str, texture: TextureData, mips: Arc<Mips>) {
        self.textures.insert(name.to_owned(), texture);
        self.mips.insert(name.to_owned(), mips);
    }

    /// The mips made ahead for texture `name`, if a worker made them.
    #[must_use]
    pub fn mips(&self, name: &str) -> Option<&Arc<Mips>> {
        self.mips.get(name)
    }

    /// Adds (or replaces) a material.
    pub fn add_material(&mut self, name: &str, material: MaterialData) {
        self.materials.insert(name.to_owned(), material);
    }

    /// A material by name.
    #[must_use]
    pub fn material(&self, name: &str) -> Option<&MaterialData> {
        self.materials.get(name)
    }

    /// Writes down the variant of each material with its own surface it has and is given from
    /// now on, for the list a run makes ahead ([`WarmUp`]).
    pub fn record_variants(&mut self) -> VariantLog {
        let log = VariantLog::default();
        for material in self.surfaces.values() {
            log.add(material);
        }
        self.seen = Some(log.clone());
        log
    }

    /// Goes on writing down the variants where `before`, the library of the scene before this one,
    /// did ([`MeshLibrary::record_variants`]), with those it has already.
    pub fn go_on_recording(&mut self, before: &Self) {
        self.seen.clone_from(&before.seen);
        if let Some(log) = &self.seen {
            self.surfaces
                .values()
                .for_each(|material| log.add(material));
        }
    }

    /// Adds (or replaces) a material with its own surface.
    pub fn add_surface(&mut self, name: &str, material: SurfaceData) {
        if let Some(seen) = &self.seen {
            seen.add(&material);
        }
        self.surfaces.insert(name.to_owned(), material);
    }

    /// A material with its own surface by name.
    #[must_use]
    pub fn surface(&self, name: &str) -> Option<&SurfaceData> {
        self.surfaces.get(name)
    }

    /// Lets go of the pipelines made ahead for its surfaces ([`atlas_render::Surface::prepare`]):
    /// a lost device closes only when nothing holds an object of it.
    pub fn forget_pipelines(&self) {
        for data in self.surfaces.values() {
            data.surface.forget_made();
        }
    }

    /// The textures the material `name` samples, of either sort; `None` when there is none of
    /// that name.
    #[must_use]
    pub fn material_textures(&self, name: &str) -> Option<Vec<&str>> {
        if let Some(surface) = self.surfaces.get(name) {
            return Some(surface.textures.iter().flatten().map(|t| &**t).collect());
        }
        Some(self.materials.get(name)?.texture_names().collect())
    }

    /// Whether what a file was loaded as is here: a model, a picture or a material.
    #[must_use]
    pub fn holds(&self, name: &str) -> bool {
        self.models.contains_key(name)
            || self.textures.contains_key(name)
            || self.surfaces.contains_key(name)
    }

    /// A texture by name.
    #[must_use]
    pub fn texture(&self, name: &str) -> Option<&TextureData> {
        self.textures.get(name)
    }

    /// Drops the pixels of texture `name` and keeps its size, colour space and sampler: a host
    /// calls it once the texture is on the GPU, which needs no CPU copy (audit AT-08). They come
    /// back with [`crate::ModelLoader::restore`] (a lost device). Returns whether pixels were
    /// dropped.
    pub fn release_pixels(&mut self, name: &str) -> bool {
        match self.textures.get_mut(name) {
            Some(t) if t.has_pixels() => {
                t.rgba = Vec::new();
                self.mips.remove(name);
                true
            }
            _ => false,
        }
    }

    /// The bytes of decoded pixels the library holds.
    #[must_use]
    pub fn pixel_bytes(&self) -> usize {
        self.textures.values().map(|t| t.rgba.len()).sum()
    }

    /// Forgets a model, or a material with its own surface, with its own textures and materials
    /// (the ones named `<model>/...`).
    pub fn remove_model(&mut self, name: &str) {
        self.models.remove(name);
        self.surfaces.remove(name);
        let own = format!("{name}/");
        self.textures.retain(|t, _| !t.starts_with(&own));
        self.mips.retain(|t, _| !t.starts_with(&own));
        self.materials.retain(|m, _| !m.starts_with(&own));
        self.removals += 1;
    }

    /// Forgets the model, the material or the picture `name`.
    pub(crate) fn remove(&mut self, name: &str) {
        if self.textures.contains_key(name) {
            self.remove_texture(name);
        } else {
            self.remove_model(name);
        }
    }

    /// Forgets a texture.
    pub fn remove_texture(&mut self, name: &str) {
        self.textures.remove(name);
        self.mips.remove(name);
        self.removals += 1;
    }

    /// Moves every time something is forgotten: a host that keeps something by name looks for
    /// what is gone when it moved.
    #[must_use]
    pub fn removals(&self) -> u64 {
        self.removals
    }

    /// The model names, sorted.
    pub fn model_names(&self) -> impl Iterator<Item = &str> {
        self.models.keys().map(String::as_str)
    }

    /// The material names, sorted.
    pub fn material_names(&self) -> impl Iterator<Item = &str> {
        self.materials.keys().map(String::as_str)
    }

    /// The texture names, sorted.
    pub fn texture_names(&self) -> impl Iterator<Item = &str> {
        self.textures.keys().map(String::as_str)
    }
}

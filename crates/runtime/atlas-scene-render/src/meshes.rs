//! The CPU meshes, textures and materials a scene draws (and the editor picks against): the built-in unit cuboid
//! and sphere, and the parts of converted models with their textures, by name.

use std::collections::BTreeMap;

use atlas_math::{Aabb, Mat4, Vec3};
use atlas_render::{Material, MeshData, SamplerDesc};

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

/// The meshes and textures of a scene, by name.
#[derive(Clone, Debug)]
pub struct MeshLibrary {
    cuboid: MeshData,
    sphere: MeshData,
    models: BTreeMap<String, Vec<(ModelPart, Aabb)>>,
    textures: BTreeMap<String, TextureData>,
    materials: BTreeMap<String, MaterialData>,
}

impl Default for MeshLibrary {
    fn default() -> Self {
        Self {
            cuboid: MeshData::cuboid([0.5; 3]),
            sphere: MeshData::uv_sphere(0.5, SPHERE_SEGMENTS),
            models: BTreeMap::new(),
            textures: BTreeMap::new(),
            materials: BTreeMap::new(),
        }
    }
}

/// The box around a mesh's positions (an empty mesh is a point at the origin).
#[must_use]
pub fn mesh_bounds(mesh: &MeshData) -> Aabb {
    let mut points = mesh
        .positions
        .iter()
        .map(|p| Vec3::new(f64::from(p[0]), f64::from(p[1]), f64::from(p[2])));
    let Some(first) = points.next() else {
        return Aabb::new(Vec3::ZERO, Vec3::ZERO);
    };
    points.fold(Aabb::new(first, first), |b, p| {
        Aabb::new(b.min.min(p), b.max.max(p))
    })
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
        let parts = parts
            .into_iter()
            .map(|p| {
                let b = mesh_bounds(&p.mesh);
                (p, b)
            })
            .collect();
        self.models.insert(name.to_owned(), parts);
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
        self.textures.insert(name.to_owned(), texture);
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

    /// Forgets a model (its textures stay).
    pub fn remove_model(&mut self, name: &str) {
        self.models.remove(name);
    }

    /// The model names, sorted.
    pub fn model_names(&self) -> impl Iterator<Item = &str> {
        self.models.keys().map(String::as_str)
    }

    /// The texture names, sorted.
    pub fn texture_names(&self) -> impl Iterator<Item = &str> {
        self.textures.keys().map(String::as_str)
    }
}

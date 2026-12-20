//! Renderer ids for a host that uploads everything once (the runtime at load): every shape,
//! texture and material the items use gets a dense id in first-use order (a material's textures
//! before it), and the meshes, pictures and materials are listed in that order, so uploading
//! them in order (meshes, textures, then materials) to a fresh renderer gives the same ids. A
//! skinned mesh is one deformable copy per entity (each entity has its own pose), so its shape
//! gets an id per entity that draws it; any other shape is shared by every entity.

use std::collections::BTreeMap;

use atlas_math::Mat4;
use atlas_render::{Material, MeshData};

use crate::items::{Shape, ViewItem};
use crate::meshes::{MeshLibrary, TextureData};

/// One resolved item: renderer ids instead of names.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    /// Mesh id (an index of [`DrawTable::meshes`]).
    pub mesh: usize,
    /// Texture id (an index of [`DrawTable::textures`]), if any.
    pub texture: Option<usize>,
    /// The matrix (relative to the entity when the items were built at the identity).
    pub matrix: Mat4,
    /// Linear RGBA colour.
    pub color: [f32; 4],
    /// Material id (an index of [`DrawTable::materials`]), if any.
    pub material: Option<usize>,
}

/// Dense ids for shapes and textures, by first use.
#[derive(Clone, Debug, Default)]
pub struct DrawTable {
    shapes: Vec<Shape>,
    /// By shape, and by entity for a skinned shape (`None` for a shared one).
    shape_ids: BTreeMap<(Shape, Option<String>), usize>,
    /// The ids of the skinned copies.
    skinned: Vec<bool>,
    textures: Vec<String>,
    texture_ids: BTreeMap<String, usize>,
    materials: Vec<String>,
    material_ids: BTreeMap<String, usize>,
}

impl DrawTable {
    fn shape_id(&mut self, library: &MeshLibrary, shape: &Shape, entity: &str) -> usize {
        let skinned = library.mesh(shape).is_some_and(|m| m.skin.is_some());
        let key = (shape.clone(), skinned.then(|| entity.to_owned()));
        if let Some(id) = self.shape_ids.get(&key) {
            return *id;
        }
        let id = self.shapes.len();
        self.shapes.push(shape.clone());
        self.skinned.push(skinned);
        self.shape_ids.insert(key, id);
        id
    }

    /// Whether mesh id `id` is a skinned copy (its entity sets its palette).
    #[must_use]
    pub fn is_skinned(&self, id: usize) -> bool {
        self.skinned.get(id).copied().unwrap_or(false)
    }

    fn texture_id(&mut self, name: &str) -> usize {
        if let Some(id) = self.texture_ids.get(name) {
            return *id;
        }
        let id = self.textures.len();
        self.textures.push(name.to_owned());
        self.texture_ids.insert(name.to_owned(), id);
        id
    }

    fn material_id(&mut self, library: &MeshLibrary, name: &str) -> Option<usize> {
        if let Some(id) = self.material_ids.get(name) {
            return Some(*id);
        }
        let data = library.material(name)?;
        for texture in data.texture_names() {
            if library.texture(texture).is_some() {
                self.texture_id(texture);
            }
        }
        let id = self.materials.len();
        self.materials.push(name.to_owned());
        self.material_ids.insert(name.to_owned(), id);
        Some(id)
    }

    /// The parts of `items`, with ids given to new shapes, textures and materials. An item whose
    /// mesh is not in `library` is left out; a texture or material the library does not hold is
    /// dropped.
    pub fn resolve(&mut self, library: &MeshLibrary, items: &[ViewItem]) -> Vec<Part> {
        items
            .iter()
            .filter(|item| library.mesh(&item.shape).is_some())
            .map(|item| Part {
                mesh: self.shape_id(library, &item.shape, &item.entity),
                texture: item
                    .texture
                    .as_deref()
                    .filter(|t| library.texture(t).is_some())
                    .map(|t| self.texture_id(t)),
                matrix: item.matrix,
                color: item.color,
                material: item
                    .material
                    .as_deref()
                    .and_then(|m| self.material_id(library, m)),
            })
            .collect()
    }

    /// The id of texture `name`, if an item uses it.
    #[must_use]
    pub fn texture_id_of(&self, name: &str) -> Option<usize> {
        self.texture_ids.get(name).copied()
    }

    /// The material name of a material id.
    #[must_use]
    pub fn material(&self, id: usize) -> Option<&str> {
        self.materials.get(id).map(String::as_str)
    }

    /// The materials in id order, their textures as ids of this table (one `library` no
    /// longer holds is the default material).
    #[must_use]
    pub fn materials(&self, library: &MeshLibrary) -> Vec<Material> {
        self.materials
            .iter()
            .map(|m| {
                library.material(m).map_or_else(Material::default, |data| {
                    data.resolve(&mut |t: &str| self.texture_id_of(t))
                })
            })
            .collect()
    }

    /// The shape of a mesh id.
    #[must_use]
    pub fn shape(&self, id: usize) -> Option<&Shape> {
        self.shapes.get(id)
    }

    /// The texture name of a texture id.
    #[must_use]
    pub fn texture(&self, id: usize) -> Option<&str> {
        self.textures.get(id).map(String::as_str)
    }

    /// The meshes in id order (a shape `library` no longer holds is the unit cuboid, so the ids
    /// stay dense).
    #[must_use]
    pub fn meshes(&self, library: &MeshLibrary) -> Vec<MeshData> {
        self.shapes
            .iter()
            .map(|s| {
                library
                    .mesh(s)
                    .cloned()
                    .unwrap_or_else(|| MeshData::cuboid([0.5; 3]))
            })
            .collect()
    }

    /// The pictures in id order (one `library` no longer holds is a 1 by 1 white picture).
    #[must_use]
    pub fn textures(&self, library: &MeshLibrary) -> Vec<TextureData> {
        self.textures
            .iter()
            .map(|t| {
                library.texture(t).cloned().unwrap_or(TextureData {
                    width: 1,
                    height: 1,
                    rgba: vec![255; 4],
                    srgb: true,
                    sampler: atlas_render::SamplerDesc::default(),
                })
            })
            .collect()
    }
}

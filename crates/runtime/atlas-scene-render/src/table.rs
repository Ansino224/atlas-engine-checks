//! Renderer ids for a host: every shape, texture and material the items use gets an id in
//! first-use order (a material's textures before it). A skinned mesh is one deformable copy per
//! entity (each entity has its own pose), so its shape gets an id per entity that draws it; any
//! other shape is shared by every entity.
//!
//! An id of the table is never used again for another object ([`atlas_render::Slots`]). The
//! host sends a renderer what the table holds ([`DrawTable::uploads`]) and later what changed
//! ([`DrawTable::changes`]); [`GpuObjects`] uploads and frees it, and knows the renderer's id of
//! each id of the table. Until something is removed the two are the same.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use atlas_core::{AtlasError, Result};
use atlas_math::Mat4;
use atlas_render::{
    slot_of, DrawItem, Gpu, Material, MeshData, Mips, Renderer, Slots, SurfaceMaterial,
};

use crate::items::{Shape, ViewItem};
use crate::meshes::{MeshLibrary, TextureData};

/// One resolved item: ids of a [`DrawTable`] instead of names.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    /// Mesh id (one of [`DrawTable::meshes`]).
    pub mesh: usize,
    /// Texture id (one of [`DrawTable::textures`]), if any.
    pub texture: Option<usize>,
    /// The matrix (relative to the entity when the items were built at the identity).
    pub matrix: Mat4,
    /// Linear RGBA colour.
    pub color: [f32; 4],
    /// Material id (one of [`DrawTable::materials`]), if any.
    pub material: Option<usize>,
}

/// A shape, with the entity for a skinned one (`None` for a shared one).
type Drawn = (Shape, Option<String>);

/// Ids for shapes, textures and materials, by first use.
#[derive(Clone, Debug, Default)]
pub struct DrawTable {
    shapes: Slots<Drawn>,
    shape_ids: BTreeMap<Drawn, usize>,
    textures: Slots<String>,
    texture_ids: BTreeMap<String, usize>,
    materials: Slots<String>,
    material_ids: BTreeMap<String, usize>,
    /// Textures given an id ahead of the parts that use them ([`DrawTable::stage_texture`]):
    /// kept by [`DrawTable::keep_used`] until [`DrawTable::unhold`].
    held: BTreeSet<String>,
}

/// The ids of a table at one moment.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ids {
    /// The mesh ids.
    pub meshes: BTreeSet<usize>,
    /// The texture ids.
    pub textures: BTreeSet<usize>,
    /// The material ids.
    pub materials: BTreeSet<usize>,
}

/// A material of a table: one of a model, or one with its own surface.
#[derive(Clone, Debug)]
pub enum MaterialUpload {
    /// The standard PBR model.
    Standard(Material),
    /// A material of a type.
    Surface(SurfaceMaterial),
}

impl From<Material> for MaterialUpload {
    fn from(material: Material) -> Self {
        Self::Standard(material)
    }
}

/// What a renderer uploads and frees to hold what a table holds, by the ids of the table.
#[derive(Clone, Debug, Default)]
pub struct Uploads {
    /// The meshes to add.
    pub meshes: Vec<(usize, MeshData)>,
    /// The pictures to add.
    pub textures: Vec<(usize, TextureData)>,
    /// The materials to add, after the textures (their texture ids are the table's).
    pub materials: Vec<(usize, MaterialUpload)>,
    /// The mips made ahead of some of the pictures to add, by texture id (BL-1).
    pub mips: BTreeMap<usize, Arc<Mips>>,
    /// What to free first.
    pub gone: Ids,
}

impl Uploads {
    /// The objects of a host that numbers them itself: each has its place in its list as id.
    #[must_use]
    pub fn in_order(
        meshes: Vec<MeshData>,
        textures: Vec<TextureData>,
        materials: Vec<MaterialUpload>,
    ) -> Self {
        Self {
            meshes: meshes.into_iter().enumerate().collect(),
            textures: textures.into_iter().enumerate().collect(),
            materials: materials.into_iter().enumerate().collect(),
            mips: BTreeMap::new(),
            gone: Ids::default(),
        }
    }

    /// Adds the changes `next`, made after these: what came here and goes there is in neither.
    pub fn add(&mut self, next: Self) {
        fn put<T>(
            new: &mut Vec<(usize, T)>,
            gone: &mut BTreeSet<usize>,
            next: Vec<(usize, T)>,
            next_gone: BTreeSet<usize>,
        ) {
            for id in next_gone {
                let before = new.len();
                new.retain(|(n, _)| *n != id);
                if new.len() == before {
                    gone.insert(id);
                }
            }
            new.extend(next);
        }
        let gone = next.gone;
        // The id of a texture that is gone may be given again to one without mips.
        self.mips.retain(|id, _| !gone.textures.contains(id));
        self.mips.extend(next.mips);
        put(
            &mut self.meshes,
            &mut self.gone.meshes,
            next.meshes,
            gone.meshes,
        );
        put(
            &mut self.textures,
            &mut self.gone.textures,
            next.textures,
            gone.textures,
        );
        put(
            &mut self.materials,
            &mut self.gone.materials,
            next.materials,
            gone.materials,
        );
        let textures = &self.textures;
        self.mips
            .retain(|id, _| textures.iter().any(|(t, _)| t == id));
    }

    /// The bytes these changes upload: the vertices, indices and pictures (with their mips)
    /// they add.
    #[must_use]
    pub fn bytes(&self) -> usize {
        let meshes = self.meshes.iter().map(|(_, m)| mesh_bytes(m));
        let pictures = self.textures.iter().map(|(id, t)| {
            let made = self.mips.get(id).map_or(t.rgba.len() / 3, |m| m.bytes());
            t.rgba.len() + made
        });
        meshes.chain(pictures).sum()
    }
}

/// The bytes a renderer uploads for `mesh`.
#[must_use]
pub fn mesh_bytes(mesh: &MeshData) -> usize {
    let size = std::mem::size_of::<f32>();
    let vertex = mesh.positions.len() * 3 + mesh.normals.len() * 3;
    let more = mesh.uvs.len() * 2 + mesh.tangents.len() * 4;
    // Four joints of two bytes and four weights of four bytes a vertex.
    let skin = mesh.skin.as_ref().map_or(0, |s| s.joints.len() * 24);
    (vertex + more) * size + skin + mesh.indices.len() * std::mem::size_of::<u32>()
}

impl DrawTable {
    fn shape_id(&mut self, library: &MeshLibrary, shape: &Shape, entity: &str) -> usize {
        let skinned = library.mesh(shape).is_some_and(|m| m.skin.is_some());
        let key = (shape.clone(), skinned.then(|| entity.to_owned()));
        if let Some(id) = self.shape_ids.get(&key) {
            return *id;
        }
        let id = self.shapes.insert(key.clone());
        self.shape_ids.insert(key, id);
        id
    }

    /// Whether the mesh of `shape` drawn by `entity` has an id already.
    #[must_use]
    pub fn has_shape(&self, library: &MeshLibrary, shape: &Shape, entity: &str) -> bool {
        let skinned = library.mesh(shape).is_some_and(|m| m.skin.is_some());
        let key = (shape.clone(), skinned.then(|| entity.to_owned()));
        self.shape_ids.contains_key(&key)
    }

    /// Whether mesh id `id` is a skinned copy (its entity sets its palette).
    #[must_use]
    pub fn is_skinned(&self, id: usize) -> bool {
        self.shapes
            .get(id)
            .is_some_and(|(_, entity)| entity.is_some())
    }

    fn texture_id(&mut self, name: &str) -> usize {
        if let Some(id) = self.texture_ids.get(name) {
            return *id;
        }
        let id = self.textures.insert(name.to_owned());
        self.texture_ids.insert(name.to_owned(), id);
        id
    }

    /// Gives texture `name` an id before a part uses it, so it is uploaded on its own (BL-1:
    /// the pictures of a model reach the renderer one by one, within a budget a frame, and the
    /// model is drawn when the last arrives). It is kept until [`DrawTable::unhold`]. Returns
    /// whether it is new to the table; a texture `library` does not hold gets no id.
    pub fn stage_texture(&mut self, library: &MeshLibrary, name: &str) -> bool {
        if library.texture(name).is_none() || self.texture_ids.contains_key(name) {
            return false;
        }
        self.texture_id(name);
        self.held.insert(name.to_owned());
        true
    }

    /// Lets go of textures staged with [`DrawTable::stage_texture`]: from now on they stay only
    /// while a part uses them.
    pub fn unhold<'a>(&mut self, names: impl IntoIterator<Item = &'a str>) {
        for name in names {
            self.held.remove(name);
        }
    }

    fn material_id(&mut self, library: &MeshLibrary, name: &str) -> Option<usize> {
        if let Some(id) = self.material_ids.get(name) {
            return Some(*id);
        }
        for texture in library.material_textures(name)? {
            if library.texture(texture).is_some() {
                self.texture_id(texture);
            }
        }
        let id = self.materials.insert(name.to_owned());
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

    /// Forgets what `library` no longer holds: its ids name nothing from now on.
    pub fn forget_missing(&mut self, library: &MeshLibrary) {
        let shapes = &mut self.shapes;
        self.shape_ids
            .retain(|(shape, _), id| library.mesh(shape).is_some() || shapes.remove(*id).is_none());
        let textures = &mut self.textures;
        self.texture_ids
            .retain(|name, id| library.texture(name).is_some() || textures.remove(*id).is_none());
        let materials = &mut self.materials;
        self.material_ids.retain(|name, id| {
            library.material_textures(name).is_some() || materials.remove(*id).is_none()
        });
    }

    /// Forgets the shapes, textures and materials no part of `parts` uses (the textures of a
    /// material that stays stay with it): their ids name nothing from now on, and
    /// [`DrawTable::changes`] frees them.
    pub fn keep_used<'a>(
        &mut self,
        library: &MeshLibrary,
        parts: impl IntoIterator<Item = &'a Part>,
    ) {
        let mut used = Ids::default();
        let held = self.held.iter().filter_map(|t| self.texture_ids.get(t));
        used.textures.extend(held);
        for part in parts {
            used.meshes.insert(part.mesh);
            used.textures.extend(part.texture);
            used.materials.extend(part.material);
        }
        for id in &used.materials {
            let name = self.materials.get(*id);
            let named = name
                .and_then(|m| library.material_textures(m))
                .unwrap_or_default();
            let named = named.into_iter();
            used.textures
                .extend(named.filter_map(|t| self.texture_ids.get(t).copied()));
        }
        // A texture whose pixels a host released has its only copy on the renderer: it stays
        // while `library` holds it (RO-2; the Studio releases them, L-scene-render-06).
        let released = self
            .texture_ids
            .iter()
            .filter(|(name, _)| library.texture(name).is_some_and(|t| !t.has_pixels()));
        used.textures.extend(released.map(|(_, id)| *id));
        let shapes = &mut self.shapes;
        self.shape_ids
            .retain(|_, id| used.meshes.contains(id) || shapes.remove(*id).is_none());
        let textures = &mut self.textures;
        self.texture_ids
            .retain(|_, id| used.textures.contains(id) || textures.remove(*id).is_none());
        let materials = &mut self.materials;
        self.material_ids
            .retain(|_, id| used.materials.contains(id) || materials.remove(*id).is_none());
    }

    /// Whether something of the model, material or picture `name` of a library has an id.
    #[must_use]
    pub fn holds(&self, name: &str) -> bool {
        let model =
            |(shape, _): &Drawn| matches!(shape, Shape::Model { model, .. } if model == name);
        self.texture_ids.contains_key(name)
            || self.material_ids.contains_key(name)
            || self.shape_ids.keys().any(model)
    }

    /// The ids in use.
    #[must_use]
    pub fn ids(&self) -> Ids {
        Ids {
            meshes: self.shape_ids.values().copied().collect(),
            textures: self.texture_ids.values().copied().collect(),
            materials: self.material_ids.values().copied().collect(),
        }
    }

    /// Everything the table holds, for a renderer that has nothing of it.
    #[must_use]
    pub fn uploads(&self, library: &MeshLibrary) -> Uploads {
        self.changes(&Ids::default(), library)
    }

    /// What a renderer that holds the objects of `before` ([`DrawTable::ids`]) adds and frees to
    /// hold those of now.
    #[must_use]
    pub fn changes(&self, before: &Ids, library: &MeshLibrary) -> Uploads {
        fn new<'a, T, U>(
            slots: &'a Slots<T>,
            before: &'a BTreeSet<usize>,
            data: impl Fn(&T) -> U + 'a,
        ) -> Vec<(usize, U)> {
            let new = slots.iter().filter(|(id, _)| !before.contains(id));
            new.map(|(id, named)| (id, data(named))).collect()
        }
        let now = self.ids();
        Uploads {
            meshes: new(&self.shapes, &before.meshes, |(s, _)| mesh_of(library, s)),
            textures: new(&self.textures, &before.textures, |t| picture(library, t)),
            mips: self
                .textures
                .iter()
                .filter(|(id, _)| !before.textures.contains(id))
                .filter_map(|(id, t)| Some((id, Arc::clone(library.mips(t)?))))
                .collect(),
            materials: new(&self.materials, &before.materials, |m| {
                self.material_data(library, m)
            }),
            gone: Ids {
                meshes: &before.meshes - &now.meshes,
                textures: &before.textures - &now.textures,
                materials: &before.materials - &now.materials,
            },
        }
    }

    /// The id of texture `name`, if an item uses it.
    #[must_use]
    pub fn texture_id_of(&self, name: &str) -> Option<usize> {
        self.texture_ids.get(name).copied()
    }

    /// The textures in use: name and id, by name.
    pub fn texture_ids(&self) -> impl Iterator<Item = (&str, usize)> {
        self.texture_ids
            .iter()
            .map(|(name, id)| (name.as_str(), *id))
    }

    /// The material name of a material id.
    #[must_use]
    pub fn material(&self, id: usize) -> Option<&str> {
        self.materials.get(id).map(String::as_str)
    }

    /// Material `name`, its textures as ids of this table (one `library` no longer holds is the
    /// default material).
    fn material_data(&self, library: &MeshLibrary, name: &str) -> MaterialUpload {
        let id = &mut |t: &str| self.texture_id_of(t);
        if let Some(surface) = library.surface(name) {
            return MaterialUpload::Surface(surface.resolve(id));
        }
        let data = library.material(name);
        MaterialUpload::Standard(data.map_or_else(Material::default, |data| data.resolve(id)))
    }

    /// The materials in id order, their textures as ids of this table (one `library` no
    /// longer holds is the default material).
    #[must_use]
    pub fn materials(&self, library: &MeshLibrary) -> Vec<MaterialUpload> {
        let all = self.materials.iter();
        all.map(|(_, m)| self.material_data(library, m)).collect()
    }

    /// The shape of a mesh id.
    #[must_use]
    pub fn shape(&self, id: usize) -> Option<&Shape> {
        self.shapes.get(id).map(|(shape, _)| shape)
    }

    /// The texture name of a texture id.
    #[must_use]
    pub fn texture(&self, id: usize) -> Option<&str> {
        self.textures.get(id).map(String::as_str)
    }

    /// The meshes in id order (a shape `library` no longer holds is the unit cuboid, so every id
    /// has one).
    #[must_use]
    pub fn meshes(&self, library: &MeshLibrary) -> Vec<MeshData> {
        let all = self.shapes.iter();
        all.map(|(_, (s, _))| mesh_of(library, s)).collect()
    }

    /// The pictures in id order (one `library` no longer holds is a 1 by 1 white picture).
    #[must_use]
    pub fn textures(&self, library: &MeshLibrary) -> Vec<TextureData> {
        let all = self.textures.iter();
        all.map(|(_, t)| picture(library, t)).collect()
    }
}

fn mesh_of(library: &MeshLibrary, shape: &Shape) -> MeshData {
    let mesh = library.mesh(shape).cloned();
    mesh.unwrap_or_else(|| MeshData::cuboid([0.5; 3]))
}

fn picture(library: &MeshLibrary, name: &str) -> TextureData {
    library.texture(name).cloned().unwrap_or(TextureData {
        width: 1,
        height: 1,
        rgba: vec![255; 4],
        srgb: true,
        sampler: atlas_render::SamplerDesc::default(),
    })
}

/// The renderer's id of each id of a table, by the place of the table's id.
#[derive(Clone, Debug, Default)]
struct IdMap(Vec<Option<(usize, usize)>>);

impl IdMap {
    fn get(&self, id: usize) -> Option<usize> {
        let (of, gpu) = (*self.0.get(slot_of(id))?)?;
        (of == id).then_some(gpu)
    }

    fn set(&mut self, id: usize, gpu: usize) {
        let at = slot_of(id);
        if self.0.len() <= at {
            self.0.resize(at + 1, None);
        }
        if let Some(place) = self.0.get_mut(at) {
            *place = Some((id, gpu));
        }
    }

    fn remove(&mut self, id: usize) -> Option<usize> {
        let gpu = self.get(id)?;
        *self.0.get_mut(slot_of(id))? = None;
        Some(gpu)
    }
}

/// The objects of a table on one renderer.
#[derive(Clone, Debug, Default)]
pub struct GpuObjects {
    meshes: IdMap,
    textures: IdMap,
    materials: IdMap,
    /// An id of the table is not the renderer's: the items are translated.
    differ: bool,
}

impl GpuObjects {
    /// Frees what `uploads` says is gone, then uploads what is new. An object that is there
    /// already is left as it is, so changes a full upload already has do nothing.
    ///
    /// # Errors
    /// The first object the renderer refused; the others are uploaded, and an item that uses a
    /// refused one is left out by [`GpuObjects::map`].
    pub fn apply(&mut self, gpu: &Gpu, renderer: &mut Renderer, uploads: &Uploads) -> Result<()> {
        // An id a renderer never had may be gone too: from now on every item is checked.
        self.differ |= uploads.gone != Ids::default();
        let mut first: Option<AtlasError> = None;
        let mut note = |done: Result<()>| first = first.take().or(done.err());
        // The materials first: a texture one of them samples cannot go.
        for id in &uploads.gone.materials {
            if let Some(gpu_id) = self.materials.remove(*id) {
                self.differ = true;
                note(renderer.remove_material(gpu_id));
            }
        }
        for id in &uploads.gone.textures {
            if let Some(gpu_id) = self.textures.remove(*id) {
                self.differ = true;
                note(renderer.remove_texture(gpu_id));
            }
        }
        for id in &uploads.gone.meshes {
            if let Some(gpu_id) = self.meshes.remove(*id) {
                self.differ = true;
                note(renderer.remove_mesh(gpu_id));
            }
        }
        let differ = &mut self.differ;
        let mut keep = |map: &mut IdMap, id: usize, made: Result<usize>| {
            *differ |= made.as_ref().ok() != Some(&id);
            note(made.map(|gpu_id| map.set(id, gpu_id)));
        };
        for (id, mesh) in &uploads.meshes {
            if self.meshes.get(*id).is_none() {
                keep(&mut self.meshes, *id, renderer.add_mesh(gpu, mesh));
            }
        }
        for (id, t) in &uploads.textures {
            if self.textures.get(*id).is_none() {
                let picture = (t.width, t.height, t.rgba.as_slice(), t.srgb);
                let mips = uploads.mips.get(id).map(Arc::as_ref);
                let made = renderer.add_texture_ready(gpu, picture, t.sampler, mips);
                keep(&mut self.textures, *id, made);
            }
        }
        for (id, material) in &uploads.materials {
            if self.materials.get(*id).is_none() {
                let of = |texture: Option<usize>| texture.and_then(|t| self.textures.get(t));
                let made = match material {
                    MaterialUpload::Standard(m) => renderer.add_material(
                        gpu,
                        &Material {
                            base_colour_texture: of(m.base_colour_texture),
                            metallic_roughness_texture: of(m.metallic_roughness_texture),
                            normal_texture: of(m.normal_texture),
                            occlusion_texture: of(m.occlusion_texture),
                            emissive_texture: of(m.emissive_texture),
                            ..*m
                        },
                    ),
                    MaterialUpload::Surface(m) => {
                        let mut own = m.clone();
                        for texture in &mut own.textures {
                            *texture = of(*texture);
                        }
                        renderer.add_surface_material(gpu, &own)
                    }
                };
                keep(&mut self.materials, *id, made);
            }
        }
        first.map_or(Ok(()), Err)
    }

    /// The renderer's id of mesh `id` of the table; `None` when it is not there.
    #[must_use]
    pub fn mesh(&self, id: usize) -> Option<usize> {
        if self.differ {
            self.meshes.get(id)
        } else {
            Some(id)
        }
    }

    /// The renderer's id of texture `id` of the table; `None` when it is not there.
    #[must_use]
    pub fn texture(&self, id: usize) -> Option<usize> {
        if self.differ {
            self.textures.get(id)
        } else {
            Some(id)
        }
    }

    /// The renderer's id of material `id` of the table; `None` when it is not there.
    #[must_use]
    pub fn material(&self, id: usize) -> Option<usize> {
        if self.differ {
            self.materials.get(id)
        } else {
            Some(id)
        }
    }

    /// Turns the ids of `items` from the table's into the renderer's. An item with an id that is
    /// no longer there draws nothing: it is left out. While the ids are the same (nothing was
    /// removed) the items are not touched, and the renderer refuses an unknown id.
    pub fn map(&self, items: &mut Vec<DrawItem>) {
        if !self.differ {
            return;
        }
        items.retain_mut(|item| {
            let ids = (
                self.meshes.get(item.mesh),
                item.texture.map(|t| self.textures.get(t)),
                item.material.map(|m| self.materials.get(m)),
            );
            let (Some(mesh), None | Some(Some(_)), None | Some(Some(_))) = ids else {
                return false;
            };
            *item = DrawItem {
                mesh,
                texture: ids.1.flatten(),
                material: ids.2.flatten(),
                ..*item
            };
            true
        });
    }
}

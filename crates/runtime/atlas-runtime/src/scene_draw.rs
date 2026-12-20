//! What a project's scene draws, resolved once at load: the `Look` and `Mesh` fields of every
//! entity become items through `atlas-scene-render` (the path the Studio viewport uses), the
//! items get dense renderer mesh, texture and material ids, and each entity that draws something gets a
//! [`Drawable`] with its parts. A model that cannot be shown is a grey marker and one warning
//! line with its code; the load does not fail. A skinned mesh is one copy per entity, and with
//! the feature `anim` each picture carries the palette of every copy an animator poses
//! ([`skin_palettes`], AN-5).

use std::collections::BTreeMap;
use std::sync::Arc;

use atlas_core::Result;
use atlas_ecs::{Entity, World};
use atlas_math::Mat4;
use atlas_reflect::Value;
use atlas_render::{Material, MeshData};
use atlas_scene_render::{entity_items, DrawTable, MeshLibrary, ModelLoader, Models, TextureData};

use crate::content::ContentSource;
use crate::project::SceneId;
use crate::Drawable;

/// The meshes and textures of a loaded scene, and the ids its parts use.
#[derive(Clone, Debug, Default)]
pub struct SceneMeshes {
    library: MeshLibrary,
    table: DrawTable,
    /// The loader, kept for live reload (it knows which models read which pictures).
    #[cfg(feature = "live-reload")]
    loader: ModelLoader,
    /// The entities with a `Mesh`, by scene id: the entity and its scene fields.
    #[cfg(feature = "live-reload")]
    meshed: BTreeMap<String, (Entity, Vec<(String, Value)>)>,
}

impl SceneMeshes {
    /// The ids the [`Drawable`] parts use.
    #[must_use]
    pub fn table(&self) -> &DrawTable {
        &self.table
    }

    /// The meshes and textures to upload, in id order (uploaded in this order to a fresh
    /// renderer, the ids match).
    #[must_use]
    pub fn uploads(&self) -> (Vec<MeshData>, Vec<TextureData>) {
        (
            self.table.meshes(&self.library),
            self.table.textures(&self.library),
        )
    }

    /// The materials to upload after the textures, in id order (their texture ids are those of
    /// [`SceneMeshes::uploads`]).
    #[must_use]
    pub fn materials(&self) -> Vec<Material> {
        self.table.materials(&self.library)
    }
}

/// The palette of every skinned part of `world` whose entity has an animator that plays, by
/// mesh id, in id order: the pose of the last tick ([`crate::Animations::palette`]) of the
/// entity's skeleton. A skinned part without one is left out and keeps its last shape.
#[cfg(feature = "anim")]
pub(crate) fn skin_palettes(
    world: &World,
    meshes: &SceneMeshes,
    animations: &crate::Animations,
) -> Vec<(usize, Vec<[f32; 16]>)> {
    let (mut model, mut palette) = (Vec::new(), Vec::new());
    let mut out = Vec::new();
    world.for_each_chunk_view(|chunk| {
        let Some(drawables) = chunk
            .column(std::any::TypeId::of::<Drawable>())
            .and_then(|c| c.downcast_ref::<Vec<Drawable>>())
        else {
            return;
        };
        for (entity, drawable) in chunk.entities().iter().zip(drawables) {
            let skinned = drawable
                .0
                .iter()
                .filter(|p| meshes.table.is_skinned(p.mesh));
            let mut posed = None;
            for part in skinned {
                // A pose that does not fit its skeleton leaves the part as it was.
                let ready = *posed.get_or_insert_with(|| {
                    animations
                        .palette(*entity, &mut model, &mut palette)
                        .unwrap_or(false)
                });
                if ready {
                    out.push((part.mesh, palette.clone()));
                }
            }
        }
    });
    out.sort_by_key(|(mesh, _)| *mesh);
    out
}

/// The fields of every entity of the scene document, by id.
pub(crate) fn fields_by_id(scene: &Value) -> BTreeMap<&str, &[(String, Value)]> {
    let Some(Value::List(entities)) = scene.field("entities") else {
        return BTreeMap::new();
    };
    entities
        .iter()
        .filter_map(|e| match (e, e.field("id")) {
            (Value::Struct(fields), Some(Value::Str(id))) => Some((id.as_str(), fields.as_slice())),
            _ => None,
        })
        .collect()
}

/// Gives every entity of `world` whose scene entity (in `scene`, the document as read) has a
/// `Look` or a `Mesh` its [`Drawable`]; models and pictures are read from `source`: imported from
/// its project folder, or the imported products of a pack, which has none.
/// Returns the meshes and one warning line per entity whose model cannot be shown, in id order.
///
/// # Errors
/// A failed query of the scene ids.
pub fn load(
    source: &Arc<dyn ContentSource>,
    scene: &Value,
    world: &mut World,
) -> Result<(SceneMeshes, Vec<String>)> {
    let mut entities: BTreeMap<String, Entity> = BTreeMap::new();
    world.for_each::<(&SceneId,)>(|entity, (id,)| {
        entities.insert(id.0.clone(), entity);
    })?;
    let mut loader = ModelLoader::default();
    if let Some(dir) = source.folder() {
        loader.set_root(dir);
    } else {
        let source = Arc::clone(source);
        loader.set_products(Arc::new(move |entry: &str| source.read(entry)));
    }
    let mut meshes = SceneMeshes::default();
    let mut problems = Vec::new();
    for (id, fields) in fields_by_id(scene) {
        let Some(entity) = entities.get(id) else {
            continue;
        };
        #[cfg(feature = "live-reload")]
        if atlas_scene_render::field(fields, atlas_scene_render::MESH).is_some() {
            meshes
                .meshed
                .insert(id.to_owned(), (*entity, fields.to_vec()));
        }
        let items = entity_items(
            id,
            fields,
            Mat4::IDENTITY,
            &mut Models::new(&mut loader, &mut meshes.library),
            &mut problems,
        );
        if !items.is_empty() {
            let parts = meshes.table.resolve(&meshes.library, &items);
            world.insert(*entity, Drawable(parts));
        }
    }
    let lines = problems
        .into_iter()
        .map(|(_, error)| format!("atlas run: warning: {error}"))
        .collect();
    #[cfg(feature = "live-reload")]
    {
        meshes.loader = loader;
    }
    Ok((meshes, lines))
}

#[cfg(feature = "live-reload")]
impl SceneMeshes {
    /// The `Mesh` paths (model and texture) of an entity's fields.
    fn paths(fields: &[(String, Value)]) -> [Option<&str>; 2] {
        let mesh = atlas_scene_render::field(fields, atlas_scene_render::MESH);
        ["path", "texture"].map(|part| match mesh.and_then(|m| m.field(part)) {
            Some(Value::Str(p)) if !p.is_empty() => Some(p.as_str()),
            _ => None,
        })
    }

    /// Whether a `Mesh` of the scene reads the file at `path` (its model, its texture, or a
    /// picture its model names).
    pub(crate) fn uses(&self, path: &str) -> bool {
        !self.loader.dependents(path).is_empty()
            || self
                .meshed
                .values()
                .any(|(_, fields)| Self::paths(fields).contains(&Some(path)))
    }

    /// Live reload of the file at `path`: the models that read it are imported again and the
    /// picture is read again, then every entity whose `Mesh` uses one of them gets its new
    /// [`Drawable`]. On an error nothing changes (the old version stays drawn).
    ///
    /// # Errors
    /// The loader's error for the file (it does not read, import or decode).
    pub(crate) fn reload(&mut self, path: &str, world: &mut World) -> Result<()> {
        let mut changed = self.loader.dependents(path);
        let textured = self
            .meshed
            .values()
            .any(|(_, fields)| Self::paths(fields)[1] == Some(path));
        if textured {
            changed.push(path.to_owned());
        }
        // Import everything first: a failure leaves every entity as it was.
        for file in &changed {
            self.loader.reload(&mut self.library, file)?;
        }
        let mut problems = Vec::new();
        for (id, (entity, fields)) in &self.meshed {
            if !Self::paths(fields)
                .iter()
                .flatten()
                .any(|p| changed.iter().any(|c| c == p))
            {
                continue;
            }
            let items = entity_items(
                id,
                fields,
                Mat4::IDENTITY,
                &mut Models::new(&mut self.loader, &mut self.library),
                &mut problems,
            );
            let parts = self.table.resolve(&self.library, &items);
            world.insert(*entity, Drawable(parts));
        }
        match problems.into_iter().next() {
            Some((_, error)) => Err(error),
            None => Ok(()),
        }
    }
}

//! What a `Mesh` value asks for: the files it names, the colour, picture and material over the
//! model's own, and the source that reads them in place ([`Models`]).

use atlas_core::{AtlasError, Result};
use atlas_math::Mat4;
use atlas_reflect::Value;

use crate::items::{ModelSource, ViewItem};
use crate::loader::{model_load, ModelLoader};
use crate::meshes::MeshLibrary;
use crate::model;

/// What a `Mesh` value changes in the items of its model: a material says their whole look, then
/// the colour and the texture of the component go over it.
pub(crate) fn dress(
    items: &mut [ViewItem],
    mesh: &Value,
    material: Option<&str>,
    texture: Option<&str>,
) {
    let rgba = color(mesh);
    for item in items {
        if let Some(material) = material {
            item.material = Some(material.to_owned());
            (item.color, item.texture) = ([1.0; 4], None);
        }
        if let Some(rgba) = rgba {
            item.color = rgba;
        }
        if let Some(texture) = texture {
            item.texture = Some(texture.to_owned());
        }
    }
}

/// The file the field `name` of a `Mesh` value names, if it names one.
pub(crate) fn named<'a>(mesh: &'a Value, name: &str) -> Option<&'a str> {
    match mesh.field(name) {
        Some(Value::Str(path)) if !path.is_empty() => Some(path),
        _ => None,
    }
}

/// A loader and the library it fills, as the source of models of [`crate::entity_items`].
pub struct Models<'a> {
    loader: &'a mut ModelLoader,
    library: &'a mut MeshLibrary,
}

impl<'a> Models<'a> {
    /// Models read by `loader` into `library`.
    pub fn new(loader: &'a mut ModelLoader, library: &'a mut MeshLibrary) -> Self {
        Self { loader, library }
    }
}

/// The override colour of a `Mesh` value: `r g b` or `r g b a`, each clamped to 0..1; empty or
/// any other length means no override.
#[expect(
    clippy::cast_possible_truncation,
    reason = "colours are stored as f32 for the GPU"
)]
fn color(mesh: &Value) -> Option<[f32; 4]> {
    let Some(Value::List(list)) = mesh.field("color") else {
        return None;
    };
    if list.len() != 3 && list.len() != 4 {
        return None;
    }
    let mut out = [1.0_f32; 4];
    for (slot, v) in out.iter_mut().zip(list) {
        *slot = match v {
            Value::Float(f) if f.is_finite() => f.clamp(0.0, 1.0) as f32,
            _ => return None,
        };
    }
    Some(out)
}

impl ModelSource for Models<'_> {
    fn items(&mut self, entity: &str, mesh: &Value, world: Mat4) -> Result<Vec<ViewItem>> {
        let path = named(mesh, "path").unwrap_or_default();
        let codes = self.loader.codes;
        let fail = |file: &str, reason: &AtlasError| model_load(&codes, entity, file, reason);
        let model = self.loader.load(self.library, path);
        let name = model.map_err(|reason| fail(path, &reason))?;
        let mut items = model::items(self.library, entity, &name, world);
        let material = match named(mesh, "material") {
            Some(file) => {
                let made = self.loader.material(self.library, file);
                Some(made.map_err(|reason| fail(file, &reason))?)
            }
            None => None,
        };
        let texture = match named(mesh, "texture") {
            Some(file) => {
                let made = self.loader.texture(self.library, file);
                Some(made.map_err(|reason| fail(file, &reason))?)
            }
            None => None,
        };
        dress(&mut items, mesh, material.as_deref(), texture.as_deref());
        Ok(items)
    }
}

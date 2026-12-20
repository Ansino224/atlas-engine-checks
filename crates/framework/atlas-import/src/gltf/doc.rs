//! The typed glTF document: the JSON checked into plain structures, every index inside its
//! array, every count inside its limit. Nothing here reads buffer data.

use std::collections::BTreeSet;

use atlas_core::{err, Result};

use super::animations::{parse_animations, AnimationDef};
use super::json::{parse, Json, JsonError, JsonLimits};
use super::samplers::parse_samplers;
use super::skins::{parse_skins, SkinDef};
use super::{bounds, damaged, limit, within, GltfLimits};
use crate::errors::{MODEL_COMPRESSED, MODEL_EXTENSION};
use crate::TextureSampler;

/// Extensions the importer reads.
const SUPPORTED: [&str; 2] = ["KHR_texture_transform", "KHR_materials_emissive_strength"]; // fixed: the extensions of the design slice
/// Extensions that pack geometry the importer does not unpack.
const COMPRESSION: [&str; 2] = ["KHR_draco_mesh_compression", "EXT_meshopt_compression"]; // fixed: refused with the fix
const MAX_STRIDE: usize = 252; // fixed: the glTF maximum of byteStride

/// What was left out of a model on purpose, as (what, detail), reported once each.
#[derive(Default)]
pub(super) struct Notes(BTreeSet<(String, String)>);

impl Notes {
    pub(super) fn add(&mut self, what: impl Into<String>, detail: impl Into<String>) {
        self.0.insert((what.into(), detail.into()));
    }

    pub(super) fn into_sorted(self) -> Vec<(String, String)> {
        self.0.into_iter().collect()
    }
}

/// The type of one component of an accessor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Component {
    I8,
    U8,
    I16,
    U16,
    U32,
    F32,
}

impl Component {
    fn from_code(code: usize) -> Option<Self> {
        Some(match code {
            5120 => Self::I8,
            5121 => Self::U8,
            5122 => Self::I16,
            5123 => Self::U16,
            5125 => Self::U32,
            5126 => Self::F32,
            _ => return None,
        })
    }

    pub(super) fn size(self) -> usize {
        match self {
            Self::I8 | Self::U8 => 1,
            Self::I16 | Self::U16 => 2,
            Self::U32 | Self::F32 => 4,
        }
    }
}

/// The element shape of an accessor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Shape {
    Scalar,
    Vec2,
    Vec3,
    Vec4,
    Mat4,
    Other,
}

impl Shape {
    fn from_name(name: &str) -> Option<(Self, usize)> {
        Some(match name {
            "SCALAR" => (Self::Scalar, 1),
            "VEC2" => (Self::Vec2, 2),
            "VEC3" => (Self::Vec3, 3),
            "VEC4" => (Self::Vec4, 4),
            "MAT2" => (Self::Other, 4),
            "MAT3" => (Self::Other, 9),
            "MAT4" => (Self::Mat4, 16),
            _ => return None,
        })
    }
}

pub(super) struct BufferDef {
    pub(super) length: usize,
    pub(super) uri: Option<String>,
}

pub(super) struct ViewDef {
    pub(super) buffer: usize,
    pub(super) offset: usize,
    pub(super) length: usize,
    pub(super) stride: Option<usize>,
}

pub(super) struct AccessorDef {
    pub(super) view: Option<usize>,
    pub(super) offset: usize,
    pub(super) component: Component,
    pub(super) count: usize,
    pub(super) shape: Shape,
    /// Components per element.
    pub(super) width: usize,
    pub(super) normalized: bool,
}

pub(super) struct ImageDef {
    pub(super) name: Option<String>,
    pub(super) uri: Option<String>,
    pub(super) view: Option<usize>,
}

pub(super) struct PrimitiveDef {
    pub(super) attributes: Vec<(String, usize)>,
    pub(super) indices: Option<usize>,
    pub(super) material: Option<usize>,
    pub(super) mode: usize,
}

/// A glTF texture: an image and, optionally, a sampler (both indices checked).
#[derive(Clone, Copy)]
pub(super) struct TextureDef {
    pub(super) source: Option<usize>,
    pub(super) sampler: Option<usize>,
}

pub(super) struct MeshDef {
    pub(super) name: Option<String>,
    pub(super) primitives: Vec<PrimitiveDef>,
}

/// A glTF document with its references checked. The JSON stays for the stages that read their
/// own part of it (materials and nodes).
pub(super) struct GltfDoc {
    pub(super) root: Json,
    pub(super) buffers: Vec<BufferDef>,
    pub(super) views: Vec<ViewDef>,
    pub(super) accessors: Vec<AccessorDef>,
    pub(super) images: Vec<ImageDef>,
    /// The image and the sampler of each glTF texture.
    pub(super) textures: Vec<TextureDef>,
    /// The samplers the textures name.
    pub(super) samplers: Vec<TextureSampler>,
    pub(super) meshes: Vec<MeshDef>,
    pub(super) material_count: usize,
    /// The skins, their joints checked to be nodes.
    pub(super) skins: Vec<SkinDef>,
    /// The animations, their samplers checked and their target nodes checked to exist.
    pub(super) animations: Vec<AnimationDef>,
    pub(super) notes: Notes,
}

pub(super) fn array<'a>(object: &'a Json, key: &str) -> Result<&'a [Json]> {
    match object.get(key) {
        None => Ok(&[]),
        Some(Json::Arr(items)) => Ok(items),
        Some(_) => Err(damaged(format!("`{key}` is not an array"))),
    }
}

pub(super) fn opt_usize(object: &Json, key: &str, what: &str) -> Result<Option<usize>> {
    match object.get(key) {
        None => Ok(None),
        Some(value) => value
            .as_usize()
            .map(Some)
            .ok_or_else(|| damaged(format!("`{key}` of {what} is not a whole number"))),
    }
}

fn required_usize(object: &Json, key: &str, what: &str) -> Result<usize> {
    opt_usize(object, key, what)?.ok_or_else(|| damaged(format!("{what} has no `{key}`")))
}

pub(super) fn opt_text(object: &Json, key: &str, what: &str) -> Result<Option<String>> {
    match object.get(key) {
        None => Ok(None),
        Some(Json::Str(text)) => Ok(Some(text.clone())),
        Some(_) => Err(damaged(format!("`{key}` of {what} is not a text"))),
    }
}

/// An index into an array of `len` things.
pub(super) fn index_in(object: &Json, key: &str, what: &str, len: usize) -> Result<Option<usize>> {
    match opt_usize(object, key, what)? {
        Some(index) if index >= len => Err(damaged(format!(
            "`{key}` of {what} is {index}, but there are {len}"
        ))),
        other => Ok(other),
    }
}

fn json_error(error: &JsonError) -> atlas_core::AtlasError {
    match error {
        JsonError::Syntax { at, reason } => {
            damaged(format!("the JSON is not valid at byte {at}: {reason}"))
        }
        JsonError::Limit {
            what,
            value,
            limit: max,
        } => limit(what, value, max),
    }
}

fn check_extensions(root: &Json, notes: &mut Notes) -> Result<()> {
    let names = |key: &str| -> Result<Vec<&str>> {
        array(root, key)?
            .iter()
            .map(|item| {
                item.as_str()
                    .ok_or_else(|| damaged(format!("`{key}` holds a value that is not a text")))
            })
            .collect()
    };
    let (required, used) = (names("extensionsRequired")?, names("extensionsUsed")?);
    for name in required.iter().chain(&used) {
        if COMPRESSION.contains(name) {
            return Err(err!(MODEL_COMPRESSED, extension = name));
        }
    }
    for name in &required {
        if !SUPPORTED.contains(name) {
            return Err(err!(MODEL_EXTENSION, extension = name));
        }
    }
    for name in used {
        if !SUPPORTED.contains(&name) {
            notes.add(
                format!("the extension `{name}`"),
                "it is not supported, so what it adds is left out",
            );
        }
    }
    Ok(())
}

fn parse_buffers(root: &Json, limits: &GltfLimits) -> Result<Vec<BufferDef>> {
    let items = array(root, "buffers")?;
    within("buffer_count", items.len(), limits.buffer_count)?;
    let mut buffers = Vec::with_capacity(items.len());
    for (at, item) in items.iter().enumerate() {
        let what = format!("buffer {at}");
        let length = required_usize(item, "byteLength", &what)?;
        within("buffer_bytes", length, limits.buffer_bytes)?;
        buffers.push(BufferDef {
            length,
            uri: opt_text(item, "uri", &what)?,
        });
    }
    Ok(buffers)
}

fn parse_views(root: &Json, buffers: &[BufferDef]) -> Result<Vec<ViewDef>> {
    let mut views = Vec::new();
    for (at, item) in array(root, "bufferViews")?.iter().enumerate() {
        let what = format!("buffer view {at}");
        let buffer = index_in(item, "buffer", &what, buffers.len())?
            .ok_or_else(|| damaged(format!("{what} has no `buffer`")))?;
        let offset = opt_usize(item, "byteOffset", &what)?.unwrap_or(0);
        let length = required_usize(item, "byteLength", &what)?;
        offset
            .checked_add(length)
            .filter(|end| *end <= buffers[buffer].length)
            .ok_or_else(|| {
                bounds(format!(
                    "{what} reaches past the {} bytes of buffer {buffer}",
                    buffers[buffer].length
                ))
            })?;
        let stride = opt_usize(item, "byteStride", &what)?;
        if let Some(stride) = stride {
            if !(4..=MAX_STRIDE).contains(&stride) || !stride.is_multiple_of(4) {
                return Err(bounds(format!(
                    "{what} has a byteStride of {stride}, which is not a multiple of 4 from 4 to {MAX_STRIDE}"
                )));
            }
        }
        views.push(ViewDef {
            buffer,
            offset,
            length,
            stride,
        });
    }
    Ok(views)
}

fn parse_accessors(
    root: &Json,
    views: &[ViewDef],
    limits: &GltfLimits,
    notes: &mut Notes,
) -> Result<Vec<AccessorDef>> {
    let items = array(root, "accessors")?;
    within("accessor_count", items.len(), limits.accessor_count)?;
    let mut accessors = Vec::with_capacity(items.len());
    for (at, item) in items.iter().enumerate() {
        let what = format!("accessor {at}");
        let code = required_usize(item, "componentType", &what)?;
        let component = Component::from_code(code).ok_or_else(|| {
            damaged(format!(
                "{what} has the component type {code}, which glTF does not allow"
            ))
        })?;
        let name = item
            .get("type")
            .and_then(Json::as_str)
            .ok_or_else(|| damaged(format!("{what} has no `type`")))?;
        let (shape, width) = Shape::from_name(name).ok_or_else(|| {
            damaged(format!(
                "{what} has the type `{name}`, which glTF does not have"
            ))
        })?;
        let count = required_usize(item, "count", &what)?;
        if count == 0 {
            return Err(damaged(format!("{what} has no elements")));
        }
        if item.get("sparse").is_some() {
            notes.add(
                "sparse accessors",
                "the sparse part is left out and the plain data is read",
            );
        }
        accessors.push(AccessorDef {
            view: index_in(item, "bufferView", &what, views.len())?,
            offset: opt_usize(item, "byteOffset", &what)?.unwrap_or(0),
            component,
            count,
            shape,
            width,
            normalized: item
                .get("normalized")
                .and_then(Json::as_bool)
                .unwrap_or(false),
        });
    }
    Ok(accessors)
}

fn parse_meshes(
    root: &Json,
    accessors: usize,
    materials: usize,
    limits: &GltfLimits,
    notes: &mut Notes,
) -> Result<Vec<MeshDef>> {
    let mut total = 0;
    let mut meshes = Vec::new();
    for (at, item) in array(root, "meshes")?.iter().enumerate() {
        let what = format!("mesh {at}");
        let mut primitives = Vec::new();
        for (p, primitive) in array(item, "primitives")?.iter().enumerate() {
            total += 1;
            within("primitive_count", total, limits.primitive_count)?;
            let what = format!("primitive {p} of {what}");
            let mut attributes = Vec::new();
            for (name, value) in primitive
                .get("attributes")
                .and_then(Json::as_obj)
                .unwrap_or(&[])
            {
                let index = value.as_usize().filter(|i| *i < accessors).ok_or_else(|| {
                    damaged(format!(
                        "attribute `{name}` of {what} does not name an accessor"
                    ))
                })?;
                attributes.push((name.clone(), index));
            }
            let mode = opt_usize(primitive, "mode", &what)?.unwrap_or(4);
            if mode > 6 {
                return Err(damaged(format!(
                    "{what} has the mode {mode}, which glTF does not have"
                )));
            }
            if primitive.get("targets").is_some() {
                notes.add(
                    "morph targets",
                    "they are left out and the base shape is imported",
                );
            }
            primitives.push(PrimitiveDef {
                attributes,
                indices: index_in(primitive, "indices", &what, accessors)?,
                material: index_in(primitive, "material", &what, materials)?,
                mode,
            });
        }
        meshes.push(MeshDef {
            name: opt_text(item, "name", &what)?,
            primitives,
        });
    }
    Ok(meshes)
}

fn parse_images(
    root: &Json,
    views: usize,
    samplers: usize,
    limits: &GltfLimits,
) -> Result<(Vec<ImageDef>, Vec<TextureDef>)> {
    let items = array(root, "images")?;
    within("texture_count", items.len(), limits.texture_count)?;
    let mut images = Vec::with_capacity(items.len());
    for (at, item) in items.iter().enumerate() {
        let what = format!("image {at}");
        let (uri, view) = (
            opt_text(item, "uri", &what)?,
            index_in(item, "bufferView", &what, views)?,
        );
        if uri.is_some() == view.is_some() {
            return Err(damaged(format!(
                "{what} needs exactly one of `uri` and `bufferView`"
            )));
        }
        images.push(ImageDef {
            name: opt_text(item, "name", &what)?,
            uri,
            view,
        });
    }
    let items = array(root, "textures")?;
    within("texture_count", items.len(), limits.texture_count)?;
    let mut textures = Vec::with_capacity(items.len());
    for (at, item) in items.iter().enumerate() {
        let what = format!("texture {at}");
        textures.push(TextureDef {
            source: index_in(item, "source", &what, images.len())?,
            sampler: index_in(item, "sampler", &what, samplers)?,
        });
    }
    Ok((images, textures))
}

/// Reads and checks the JSON text of a model.
///
/// # Errors
/// `ATL-IMPORT-0007` for a document that is not glTF 2, `0008` for a limit, `0009` for a view
/// outside its buffer, `0011` and `0012` for extensions.
pub(super) fn read(text: &[u8], limits: &GltfLimits) -> Result<GltfDoc> {
    let json_limits = JsonLimits {
        depth: limits.json_depth,
        values: limits.json_values,
    };
    let root = parse(text, &json_limits).map_err(|error| json_error(&error))?;
    if root.as_obj().is_none() {
        return Err(damaged("the JSON is not an object"));
    }
    let version = root
        .get("asset")
        .and_then(|asset| asset.get("version"))
        .and_then(Json::as_str);
    if !version.is_some_and(|version| version.starts_with("2.")) {
        return Err(damaged("`asset.version` is not 2.x: only glTF 2.0 is read"));
    }
    let mut notes = Notes::default();
    check_extensions(&root, &mut notes)?;
    let cameras = array(&root, "cameras")?.len();
    if cameras > 0 {
        notes.add(
            "cameras",
            format!("{cameras} in the file; they are not imported yet"),
        );
    }
    let buffers = parse_buffers(&root, limits)?;
    let views = parse_views(&root, &buffers)?;
    let accessors = parse_accessors(&root, &views, limits, &mut notes)?;
    let material_count = array(&root, "materials")?.len();
    within("material_count", material_count, limits.material_count)?;
    let meshes = parse_meshes(&root, accessors.len(), material_count, limits, &mut notes)?;
    let samplers = parse_samplers(&root, limits)?;
    let (images, textures) = parse_images(&root, views.len(), samplers.len(), limits)?;
    let node_count = array(&root, "nodes")?.len();
    within("node_count", node_count, limits.node_count)?;
    let skins = parse_skins(&root, node_count, accessors.len(), limits)?;
    let animations = parse_animations(&root, node_count, accessors.len())?;
    Ok(GltfDoc {
        root,
        buffers,
        views,
        accessors,
        images,
        textures,
        samplers,
        meshes,
        material_count,
        skins,
        animations,
        notes,
    })
}

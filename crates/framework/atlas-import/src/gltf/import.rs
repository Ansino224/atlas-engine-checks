//! The glTF importer and the model it produces.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use atlas_core::{Diagnostic, Result};
use atlas_format::{to_text, Document};
use atlas_history::Hash;

use super::accessors::Accessors;
use super::animations::{self, ClipProduct};
use super::buffers::{fetch, load, split};
use super::doc::{read, GltfDoc, Notes};
use super::materials::{self, MaterialProduct, Resolve, TextureProduct, TextureSource};
use super::meshes::{MeshJob, MeshProduct};
use super::nodes::{read_nodes, scene, MeshPart, Node};
use super::skins::{self, SkeletonProduct};
use super::{bounds, damaged, limit, Digest, GltfLimits};
use crate::context::{ImportContext, NoFiles};
use crate::errors::MODEL_IGNORED;
use crate::texture::import_picture;
use crate::{ColourSpace, ImportSettings, Imported, Importer, TextureSampler};

const HASH_TAG: &str = "atlas.model.v1"; // fixed: versions the content hash; change it when the layout changes
const ANIMATED_TAG: &str = "atlas.model.animated.v1"; // fixed: versions the part of the hash a skin or a clip adds
const SCENE_TYPE: &str = "scene"; // fixed: the document type of a scene
const SCENE_VERSION: u32 = 1; // fixed: the schema version of a scene document

/// An imported glTF model: typed products labelled inside the model, and a scene document that
/// refers to them by label.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelAsset {
    /// One mesh per triangle primitive, in file order.
    pub meshes: Vec<MeshProduct>,
    /// The materials, in file order.
    pub materials: Vec<MaterialProduct>,
    /// The textures the materials use, in the order they were first asked for.
    pub textures: Vec<TextureProduct>,
    /// One skeleton per glTF skin, in file order.
    pub skeletons: Vec<SkeletonProduct>,
    /// One clip per glTF animation that moves a node, in file order.
    pub clips: Vec<ClipProduct>,
    /// The node hierarchy: a document of type `scene` whose entities name meshes and materials
    /// by label.
    pub scene: Document,
    /// The files the import read, relative to the folder of the model, sorted.
    pub dependencies: Vec<String>,
    /// What was left out on purpose (`ATL-IMPORT-0015`), sorted.
    pub notes: Vec<Diagnostic>,
    /// Hash of every product, the scene and the dependency list.
    pub content_hash: Hash,
}

/// Imports glTF 2.0 files (`.gltf` and `.glb`).
#[derive(Clone, Copy, Debug, Default)]
pub struct GltfImporter {
    limits: GltfLimits,
}

impl GltfImporter {
    /// An importer with other limits (a project may only lower them).
    #[must_use]
    pub fn with_limits(limits: GltfLimits) -> Self {
        Self { limits }
    }
}

impl Importer for GltfImporter {
    fn id(&self) -> &'static str {
        "atlas.model.gltf"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["gltf", "glb"]
    }

    fn import(&self, bytes: &[u8], settings: &ImportSettings) -> Result<Imported> {
        self.import_with(&mut NoFiles, bytes, settings)
    }

    fn import_with(
        &self,
        cx: &mut dyn ImportContext,
        bytes: &[u8],
        settings: &ImportSettings,
    ) -> Result<Imported> {
        import_model(&self.limits, cx, bytes, settings).map(Imported::Model)
    }
}

/// Makes labels unique inside one model: names are cleaned to letters, digits, `_` and `-`, and
/// a second use of a name gets a `.2`, `.3` suffix in file order.
struct Labels(BTreeSet<String>);

impl Labels {
    fn unique(&mut self, kind: &str, name: Option<&str>, index: usize) -> String {
        let clean: String = name
            .unwrap_or("")
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let base = if clean.is_empty() {
            index.to_string()
        } else {
            clean
        };
        let mut label = format!("{kind}/{base}");
        let mut n = 2;
        while !self.0.insert(label.clone()) {
            label = format!("{kind}/{base}.{n}");
            n += 1;
        }
        label
    }
}

/// Decodes the images the materials ask for, once per image and colour space. An image that
/// cannot be decoded is left out with a note (partial import): its uses get no texture.
struct Textures<'a> {
    doc: &'a GltfDoc,
    buffers: &'a [Cow<'a, [u8]>],
    cx: &'a mut dyn ImportContext,
    reads: &'a mut BTreeSet<String>,
    settings: &'a ImportSettings,
    limits: &'a GltfLimits,
    notes: &'a mut Notes,
    labels: Labels,
    image_labels: BTreeMap<usize, String>,
    made: BTreeMap<(usize, bool, TextureSampler), Option<String>>,
    products: Vec<TextureProduct>,
}

impl Textures<'_> {
    fn resolve(&mut self, texture: usize, space: ColourSpace) -> Result<Option<String>> {
        let def = self.doc.textures[texture];
        let image = def
            .source
            .ok_or_else(|| damaged(format!("texture {texture} has no image source")))?;
        let sampler_index = def.sampler;
        let sampler = sampler_index
            .and_then(|at| self.doc.samplers.get(at).copied())
            .unwrap_or(self.settings.sampler);
        let linear = space == ColourSpace::Linear;
        if let Some(label) = self.made.get(&(image, linear, sampler)) {
            return Ok(label.clone());
        }
        let def = &self.doc.images[image];
        let what = format!("image {image}");
        let named = def
            .name
            .as_deref()
            .map_or_else(|| what.clone(), |name| format!("{what} `{name}`"));
        let (bytes, file) = match (&def.uri, def.view) {
            (Some(uri), _) => {
                let got = fetch(uri, self.cx, self.reads, self.limits.buffer_bytes, &what)?;
                (got.bytes, got.file)
            }
            (None, Some(view)) => {
                let view = &self.doc.views[view];
                let data = self
                    .buffers
                    .get(view.buffer)
                    .and_then(|b| b.get(view.offset..view.offset + view.length));
                let data =
                    data.ok_or_else(|| bounds(format!("{what} reaches outside its buffer")))?;
                (data.to_vec(), None)
            }
            (None, None) => return Err(damaged(format!("{what} has no data"))),
        };
        let settings = ImportSettings {
            colour_space: space,
            sampler,
            ..self.settings.clone()
        };
        let asset = match import_picture(&bytes, &settings) {
            Ok(Imported::Texture(asset)) => asset,
            Ok(_) => return Err(damaged(format!("{what} did not decode to a texture"))),
            Err(error) => {
                let detail = error.to_diagnostic();
                self.notes
                    .add(named, format!("{}: {}", detail.code, detail.message));
                self.made.insert((image, linear, sampler), None);
                return Ok(None);
            }
        };
        let base = if let Some(base) = self.image_labels.get(&image) {
            base.clone()
        } else {
            let base = self.labels.unique("texture", def.name.as_deref(), image);
            self.image_labels.insert(image, base.clone());
            base
        };
        let mut label = if linear {
            format!("{base}.linear")
        } else {
            base
        };
        // A second sampler of the same image is a second texture of the model.
        if let Some(at) = sampler_index.filter(|_| sampler != TextureSampler::default()) {
            label = format!("{label}.sampler{at}");
        }
        let source = match file {
            Some(path) => TextureSource::File {
                path,
                content_hash: asset.content_hash,
            },
            None => TextureSource::Embedded(asset),
        };
        self.products.push(TextureProduct {
            label: label.clone(),
            colour_space: space,
            sampler,
            source,
        });
        self.made
            .insert((image, linear, sampler), Some(label.clone()));
        Ok(Some(label))
    }
}

fn model_hash(
    meshes: &[MeshProduct],
    materials: &[MaterialProduct],
    textures: &[TextureProduct],
    scene_text: &str,
    dependencies: &[String],
) -> Hash {
    let mut digest = Digest::new(HASH_TAG);
    digest.u64(meshes.len() as u64);
    for mesh in meshes {
        digest.hash(&mesh.content_hash);
    }
    digest.u64(materials.len() as u64);
    for material in materials {
        digest.hash(&material.content_hash);
    }
    digest.u64(textures.len() as u64);
    for texture in textures {
        digest
            .text(&texture.label)
            .u64(u64::from(texture.colour_space == ColourSpace::Linear));
        for byte in texture.sampler.hash_bytes() {
            digest.u64(u64::from(byte));
        }
        match &texture.source {
            TextureSource::File { path, content_hash } => {
                digest.u64(0).text(path).hash(content_hash)
            }
            TextureSource::Embedded(asset) => digest.u64(1).hash(&asset.content_hash),
        };
    }
    digest.text(scene_text).u64(dependencies.len() as u64);
    for dependency in dependencies {
        digest.text(dependency);
    }
    digest.finish()
}

fn import_model(
    limits: &GltfLimits,
    cx: &mut dyn ImportContext,
    bytes: &[u8],
    settings: &ImportSettings,
) -> Result<ModelAsset> {
    if bytes.len() > limits.file_bytes {
        return Err(limit("file_bytes", bytes.len(), limits.file_bytes));
    }
    let container = split(bytes)?;
    let mut doc = read(container.json, limits)?;
    let mut notes = std::mem::take(&mut doc.notes);
    let mut reads = BTreeSet::new();
    let buffers = load(&doc, container.bin, cx, &mut reads, limits.buffer_bytes)?;
    let accessors = Accessors {
        doc: &doc,
        buffers: &buffers,
    };
    let mut labels = Labels(BTreeSet::new());

    let material_labels: Vec<String> = (0..doc.material_count)
        .map(|at| {
            let name = materials_name(&doc, at);
            labels.unique("material", name.as_deref(), at)
        })
        .collect();
    let mut textures = Textures {
        doc: &doc,
        buffers: &buffers,
        cx,
        reads: &mut reads,
        settings,
        limits,
        notes: &mut notes,
        labels: Labels(BTreeSet::new()),
        image_labels: BTreeMap::new(),
        made: BTreeMap::new(),
        products: Vec::new(),
    };
    let mut ask = |texture: usize, space: ColourSpace| textures.resolve(texture, space);
    let mut resolve: Resolve<'_> = &mut ask;
    let mut materials = Vec::with_capacity(material_labels.len());
    for (at, label) in material_labels.iter().enumerate() {
        materials.push(materials::read(&doc, at, label.clone(), &mut resolve)?);
    }
    let texture_products = textures.products;

    let unit = settings.unit_scale;
    let tree = read_nodes(&doc, unit, limits)?;
    let skeleton_labels: Vec<String> = doc
        .skins
        .iter()
        .enumerate()
        .map(|(at, skin)| labels.unique("skeleton", skin.name.as_deref(), at))
        .collect();
    let bindings = bindings(&doc, &tree, &mut notes);
    let mut job = MeshJob {
        doc: &doc,
        accessors: &accessors,
        limits,
        unit,
        vertices: 0,
        bindings: &bindings,
        skeletons: &skeleton_labels,
    };
    let (meshes, parts) = build_meshes(
        &mut job,
        &mut labels,
        (&material_labels, &materials),
        &mut notes,
    )?;
    let value = scene(&doc, &tree, &parts, limits)?;
    let scene = Document::new(SCENE_TYPE, SCENE_VERSION, value);
    let scene_text = to_text(&scene)?;

    let stages = (&doc, &accessors);
    let mut skeletons = Vec::with_capacity(skeleton_labels.len());
    for (at, label) in skeleton_labels.into_iter().enumerate() {
        skeletons.push(skins::skeleton(stages, at, label, &tree, (unit, limits))?);
    }
    let mut clips = Vec::new();
    for (at, animation) in doc.animations.iter().enumerate() {
        let label = labels.unique("clip", animation.name.as_deref(), at);
        let made = animations::clip(stages, at, label, &tree, (unit, limits), &mut notes)?;
        clips.extend(made);
    }

    let dependencies: Vec<String> = reads.into_iter().collect();
    let content_hash = model_hash(
        &meshes,
        &materials,
        &texture_products,
        &scene_text,
        &dependencies,
    );
    let content_hash = animated_hash(content_hash, &skeletons, &clips);
    Ok(ModelAsset {
        meshes,
        materials,
        textures: texture_products,
        skeletons,
        clips,
        scene,
        dependencies,
        notes: diagnostics(notes),
        content_hash,
    })
}

/// The mesh products of every primitive, and the parts each mesh adds to the scene.
fn build_meshes(
    job: &mut MeshJob<'_>,
    labels: &mut Labels,
    (material_labels, materials): (&[String], &[MaterialProduct]),
    notes: &mut Notes,
) -> Result<(Vec<MeshProduct>, Vec<Vec<MeshPart>>)> {
    let (mut meshes, mut parts) = (Vec::new(), Vec::new());
    for (at, mesh) in job.doc.meshes.iter().enumerate() {
        let base = labels.unique("mesh", mesh.name.as_deref(), at);
        let mut mesh_parts = Vec::new();
        for (p, primitive) in mesh.primitives.iter().enumerate() {
            let label = if mesh.primitives.len() == 1 {
                base.clone()
            } else {
                format!("{base}.{p}")
            };
            let material = primitive.material.map(|m| material_labels[m].clone());
            let normal_map = primitive
                .material
                .and_then(|m| materials.get(m))
                .is_some_and(|m: &MaterialProduct| m.normal_texture.is_some());
            if let Some(product) =
                job.build((at, p), label, (material.clone(), normal_map), notes)?
            {
                mesh_parts.push(MeshPart {
                    mesh: product.label.clone(),
                    material,
                });
                meshes.push(product);
            }
        }
        parts.push(mesh_parts);
    }
    Ok((meshes, parts))
}

/// The model hash extended by the skeletons and clips. Only a model with a skin or a clip
/// extends it, so every other model keeps the hash it had before AN-1.
fn animated_hash(model: Hash, skeletons: &[SkeletonProduct], clips: &[ClipProduct]) -> Hash {
    if skeletons.is_empty() && clips.is_empty() {
        return model;
    }
    let mut digest = Digest::new(ANIMATED_TAG);
    digest.hash(&model).u64(skeletons.len() as u64);
    for skeleton in skeletons {
        digest.hash(&skeleton.content_hash);
    }
    digest.u64(clips.len() as u64);
    for clip in clips {
        digest.hash(&clip.content_hash);
    }
    digest.finish()
}

/// The skin of each mesh: the first node (in file order) that shows the mesh with a skin
/// decides; another node that shows it with a different skin is a note.
fn bindings(doc: &GltfDoc, tree: &[Node], notes: &mut Notes) -> Vec<Option<usize>> {
    let mut bound: Vec<Option<usize>> = vec![None; doc.meshes.len()];
    for (at, node) in tree.iter().enumerate() {
        let (Some(mesh), Some(skin)) = (node.mesh, node.skin) else {
            continue;
        };
        match bound[mesh] {
            None => bound[mesh] = Some(skin),
            Some(first) if first != skin => notes.add(
                format!("the skin of node {at}"),
                format!("its mesh is already shown with skin {first}, which it keeps"),
            ),
            Some(_) => {}
        }
    }
    bound
}

fn materials_name(doc: &GltfDoc, at: usize) -> Option<String> {
    doc.root
        .get("materials")
        .and_then(|m| m.as_arr())
        .and_then(|items| items.get(at))
        .and_then(|item| item.get("name"))
        .and_then(|name| name.as_str())
        .map(str::to_owned)
}

fn diagnostics(notes: Notes) -> Vec<Diagnostic> {
    notes
        .into_sorted()
        .into_iter()
        .map(|(what, detail)| {
            Diagnostic::new(&MODEL_IGNORED, &[("what", what), ("detail", detail)])
        })
        .collect()
}

//! The glTF importer and the model it produces.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use atlas_core::{Diagnostic, Result};
use atlas_format::{to_text, Document};
use atlas_history::Hash;

use super::accessors::Accessors;
use super::animations::{self, ClipProduct};
use super::buffers::{fetch, load, split};
use super::doc::{read, GltfDoc};
use super::materials::{self, MaterialProduct, Resolve, TextureProduct, TextureSource};
use super::meshes::{MeshJob, MeshProduct};
use super::nodes::{read_nodes, scene, MeshPart, Node};
use super::report::{self, Cause, ElementKind, Facts, ImportReport, MeshFacts, Notes, GAP};
use super::skins::{self, SkeletonProduct};
use super::{bounds, damaged, limit, Digest, GltfLimits};
use crate::context::{ImportContext, NoFiles};
use crate::texture::import_picture;
use crate::{ColourSpace, ImportSettings, Imported, Importer, TextureSampler};

const HASH_TAG: &str = "atlas.model.v1"; // fixed: versions the content hash; change it when the layout changes
const ANIMATED_TAG: &str = "atlas.model.animated.v1"; // fixed: versions the part of the hash a skin or a clip adds
const SCENE_TYPE: &str = "scene"; // fixed: the document type of a scene
const SCENE_VERSION: u32 = 1; // fixed: the schema version of a scene document
const PARTIAL: &str = "importers-and-processors 6"; // fixed: the design of a partial import (an image that does not decode)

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
    /// What was left out (`ATL-IMPORT-0015`, and `0021` for an element the importer does not
    /// know): the dropped entries of `report` as notes, sorted.
    pub notes: Vec<Diagnostic>,
    /// Every element of the file and what happened to it. Not part of `content_hash`; boxed so
    /// a model stays small to move.
    pub report: Box<ImportReport>,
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
#[derive(Default)]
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
    out: TexturesOut,
}

/// What [`Textures`] made.
#[derive(Default)]
struct TexturesOut {
    labels: Labels,
    image_labels: BTreeMap<usize, String>,
    made: BTreeMap<(usize, bool, TextureSampler), Option<String>>,
    products: Vec<TextureProduct>,
    /// The first product label of each texture asked for.
    used: BTreeMap<usize, String>,
    /// The note of each image that did not decode.
    failed: BTreeMap<usize, (String, String)>,
}

impl Textures<'_> {
    fn resolve(&mut self, texture: usize, space: ColourSpace) -> Result<Option<String>> {
        let label = self.make(texture, space)?;
        if let Some(label) = &label {
            self.out
                .used
                .entry(texture)
                .or_insert_with(|| label.clone());
        } else if let Some((what, detail)) = self.doc.textures[texture]
            .source
            .and_then(|image| self.out.failed.get(&image))
        {
            let place = (format!("/textures/{texture}"), ElementKind::Texture);
            self.notes.add(
                place,
                Cause::Decision(PARTIAL),
                what.clone(),
                detail.clone(),
            );
        }
        Ok(label)
    }

    fn make(&mut self, texture: usize, space: ColourSpace) -> Result<Option<String>> {
        let def = self.doc.textures[texture];
        let image = def
            .source
            .ok_or_else(|| damaged(format!("texture {texture} has no image source")))?;
        let sampler_index = def.sampler;
        let sampler = sampler_index
            .and_then(|at| self.doc.samplers.get(at).copied())
            .unwrap_or(self.settings.sampler);
        let linear = space == ColourSpace::Linear;
        if let Some(label) = self.out.made.get(&(image, linear, sampler)) {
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
                let detail = format!("{}: {}", detail.code, detail.message);
                let place = (format!("/images/{image}"), ElementKind::Image);
                self.notes.add(
                    place,
                    Cause::Decision(PARTIAL),
                    named.clone(),
                    detail.clone(),
                );
                self.out.failed.insert(image, (named, detail));
                self.out.made.insert((image, linear, sampler), None);
                return Ok(None);
            }
        };
        let base = if let Some(base) = self.out.image_labels.get(&image) {
            base.clone()
        } else {
            let base = self
                .out
                .labels
                .unique("texture", def.name.as_deref(), image);
            self.out.image_labels.insert(image, base.clone());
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
        self.out.products.push(TextureProduct {
            label: label.clone(),
            colour_space: space,
            sampler,
            source,
        });
        self.out
            .made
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
    let mut labels = Labels::default();

    let material_labels: Vec<String> = (0..doc.material_count)
        .map(|at| labels.unique("material", materials_name(&doc, at).as_deref(), at))
        .collect();
    let mut textures = Textures {
        doc: &doc,
        buffers: &buffers,
        cx,
        reads: &mut reads,
        settings,
        limits,
        notes: &mut notes,
        out: TexturesOut::default(),
    };
    let mut ask = |texture: usize, space: ColourSpace| textures.resolve(texture, space);
    let mut resolve: Resolve<'_> = &mut ask;
    let mut materials = Vec::with_capacity(material_labels.len());
    for (at, label) in material_labels.iter().enumerate() {
        materials.push(materials::read(&doc, at, label.clone(), &mut resolve)?);
    }
    let out = textures.out;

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
    let (meshes, parts, mesh_facts) = build_meshes(
        &mut job,
        &mut labels,
        (&material_labels, &materials),
        &mut notes,
    )?;
    let (value, shown) = scene(&doc, &tree, &parts, limits)?;
    let scene = Document::new(SCENE_TYPE, SCENE_VERSION, value);
    let scene_text = to_text(&scene)?;

    let (skeletons, clips, clip_labels) = build_animated(
        (&doc, &accessors),
        (&mut labels, &skeleton_labels),
        &tree,
        (unit, limits),
        &mut notes,
    )?;
    let facts = Facts {
        meshes: &mesh_facts,
        materials: &material_labels,
        textures: &out.used,
        images: &out.image_labels,
        skeletons: &skeleton_labels,
        clips: &clip_labels,
        nodes: &tree,
        shown: &shown,
    };
    let report = report::build(&doc, &facts, notes);

    let dependencies: Vec<String> = reads.into_iter().collect();
    let content_hash = model_hash(
        &meshes,
        &materials,
        &out.products,
        &scene_text,
        &dependencies,
    );
    let content_hash = animated_hash(content_hash, &skeletons, &clips);
    Ok(ModelAsset {
        meshes,
        materials,
        textures: out.products,
        skeletons,
        clips,
        scene,
        dependencies,
        notes: report.notes(),
        report: Box::new(report),
        content_hash,
    })
}

/// The skeletons, the clips and the label of each animation's clip (none when it was left out).
type Animated = (Vec<SkeletonProduct>, Vec<ClipProduct>, Vec<Option<String>>);

/// The skeleton of every skin and the clip of every animation.
fn build_animated(
    stages: (&GltfDoc, &Accessors<'_>),
    (labels, skeleton_labels): (&mut Labels, &[String]),
    tree: &[Node],
    (unit, limits): (f64, &GltfLimits),
    notes: &mut Notes,
) -> Result<Animated> {
    let mut skeletons = Vec::with_capacity(skeleton_labels.len());
    for (at, label) in skeleton_labels.iter().enumerate() {
        let label = label.clone();
        skeletons.push(skins::skeleton(
            stages,
            at,
            label,
            tree,
            (unit, limits),
            notes,
        )?);
    }
    let (mut clips, mut clip_labels) = (Vec::new(), Vec::new());
    for (at, animation) in stages.0.animations.iter().enumerate() {
        let label = labels.unique("clip", animation.name.as_deref(), at);
        let made = animations::clip(stages, at, label, tree, (unit, limits), notes)?;
        clip_labels.push(made.as_ref().map(|clip| clip.label.clone()));
        clips.extend(made);
    }
    Ok((skeletons, clips, clip_labels))
}

/// The mesh products, the parts each mesh adds to the scene, and what each mesh became.
type Built = (Vec<MeshProduct>, Vec<Vec<MeshPart>>, Vec<MeshFacts>);

/// The mesh products of every primitive, the parts each mesh adds to the scene, and what each
/// mesh became for the import report.
fn build_meshes(
    job: &mut MeshJob<'_>,
    labels: &mut Labels,
    (material_labels, materials): (&[String], &[MaterialProduct]),
    notes: &mut Notes,
) -> Result<Built> {
    let (mut meshes, mut parts, mut facts) = (Vec::new(), Vec::new(), Vec::new());
    for (at, mesh) in job.doc.meshes.iter().enumerate() {
        let base = labels.unique("mesh", mesh.name.as_deref(), at);
        let mut mesh_parts = Vec::new();
        let mut made = Vec::with_capacity(mesh.primitives.len());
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
                let tangents = primitive.attributes.iter().any(|(n, _)| n == "TANGENT");
                made.push((
                    Some(product.label.clone()),
                    !tangents && !product.tangents.is_empty(),
                ));
                mesh_parts.push(MeshPart {
                    mesh: product.label.clone(),
                    material,
                });
                meshes.push(product);
            } else {
                made.push((None, false));
            }
        }
        parts.push(mesh_parts);
        facts.push(MeshFacts {
            label: base,
            primitives: made,
        });
    }
    Ok((meshes, parts, facts))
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
                (format!("/nodes/{at}/skin"), ElementKind::Node),
                Cause::Gap(GAP),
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

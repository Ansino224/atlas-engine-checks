//! The import report of a model ([model content](../../../../../docs/design/studio/model-content.md)
//! section 5.1): one entry per element of the source file and what happened to it.
//!
//! The stages write what they leave out into [`Notes`], each at its place in the file; after the
//! import, [`build`] walks the JSON (every element of the top-level arrays, primitives,
//! attributes, morph targets, channels, and every `extras` key, `extensions` name and key of
//! each) and gives every element its entry: the stage's drop, else what the import made of it.
//! A key the importer does not know is dropped with `ATL-IMPORT-0021`, never left out. The notes
//! of the model are the dropped entries ([`ImportReport::notes`]).

use std::collections::{BTreeMap, BTreeSet};

use atlas_core::{Diagnostic, ErrorCode};

use super::doc::GltfDoc;
use super::json::Json;
use super::nodes::Node;
use crate::errors::{MODEL_IGNORED, UNKNOWN_ELEMENT};

/// The limitation of what the importer does not read yet.
pub(super) const GAP: &str = "L-import-02"; // fixed: the limitation id of the glTF importer's second half
pub(super) const SHEAR_GAP: &str = "L-import-17"; // fixed: the limitation id of the shear of a node matrix
const TRACK_GAP: &str = "L-import-18"; // fixed: the limitation id of tracks on nodes that are not joints
const SCENE_DECISION: &str = "model-content 4.4"; // fixed: the design row of several scenes in one file
const UNUSED_DECISION: &str = "model-content 1"; // fixed: the design goal "pay for what is used"
/// Extensions the importer reads.
pub(super) const SUPPORTED: [&str; 2] =
    ["KHR_texture_transform", "KHR_materials_emissive_strength"]; // fixed: the extensions of the design slice

/// The keys glTF 2.0 defines for each object besides `extensions` and `extras`.
const ROOT: &[&str] = &[
    "asset",
    "extensionsUsed",
    "extensionsRequired",
    "accessors",
    "animations",
    "buffers",
    "bufferViews",
    "cameras",
    "images",
    "materials",
    "meshes",
    "nodes",
    "samplers",
    "scene",
    "scenes",
    "skins",
    "textures",
]; // fixed: glTF 2.0, glTF.schema.json
const ASSET: &[&str] = &["copyright", "generator", "version", "minVersion"]; // fixed: glTF 2.0, asset.schema.json
const ACCESSOR: &[&str] = &[
    "bufferView",
    "byteOffset",
    "componentType",
    "normalized",
    "count",
    "type",
    "max",
    "min",
    "sparse",
    "name",
]; // fixed: glTF 2.0, accessor.schema.json
const ANIMATION: &[&str] = &["channels", "samplers", "name"]; // fixed: glTF 2.0, animation.schema.json
const CHANNEL: &[&str] = &["sampler", "target"]; // fixed: glTF 2.0, animation.channel.schema.json
const BUFFER: &[&str] = &["uri", "byteLength", "name"]; // fixed: glTF 2.0, buffer.schema.json
const VIEW: &[&str] = &[
    "buffer",
    "byteOffset",
    "byteLength",
    "byteStride",
    "target",
    "name",
]; // fixed: glTF 2.0, bufferView.schema.json
const CAMERA: &[&str] = &["orthographic", "perspective", "type", "name"]; // fixed: glTF 2.0, camera.schema.json
const IMAGE: &[&str] = &["uri", "mimeType", "bufferView", "name"]; // fixed: glTF 2.0, image.schema.json
const MATERIAL: &[&str] = &[
    "name",
    "pbrMetallicRoughness",
    "normalTexture",
    "occlusionTexture",
    "emissiveTexture",
    "emissiveFactor",
    "alphaMode",
    "alphaCutoff",
    "doubleSided",
]; // fixed: glTF 2.0, material.schema.json
const MESH: &[&str] = &["primitives", "weights", "name"]; // fixed: glTF 2.0, mesh.schema.json
const PRIMITIVE: &[&str] = &["attributes", "indices", "material", "mode", "targets"]; // fixed: glTF 2.0, mesh.primitive.schema.json
const NODE: &[&str] = &[
    "camera",
    "children",
    "skin",
    "matrix",
    "mesh",
    "rotation",
    "scale",
    "translation",
    "weights",
    "name",
]; // fixed: glTF 2.0, node.schema.json
const SAMPLER: &[&str] = &["magFilter", "minFilter", "wrapS", "wrapT", "name"]; // fixed: glTF 2.0, sampler.schema.json
const SCENE: &[&str] = &["nodes", "name"]; // fixed: glTF 2.0, scene.schema.json
const SKIN: &[&str] = &["inverseBindMatrices", "skeleton", "joints", "name"]; // fixed: glTF 2.0, skin.schema.json
const TEXTURE: &[&str] = &["sampler", "source", "name"]; // fixed: glTF 2.0, texture.schema.json

/// The top-level arrays of objects, the kind of their elements and their keys.
const ARRAYS: [(&str, ElementKind, &[&str]); 13] = [
    ("accessors", ElementKind::Accessor, ACCESSOR),
    ("animations", ElementKind::Animation, ANIMATION),
    ("buffers", ElementKind::Buffer, BUFFER),
    ("bufferViews", ElementKind::BufferView, VIEW),
    ("cameras", ElementKind::Camera, CAMERA),
    ("images", ElementKind::Image, IMAGE),
    ("materials", ElementKind::Material, MATERIAL),
    ("meshes", ElementKind::Mesh, MESH),
    ("nodes", ElementKind::Node, NODE),
    ("samplers", ElementKind::Sampler, SAMPLER),
    ("scenes", ElementKind::Scene, SCENE),
    ("skins", ElementKind::Skin, SKIN),
    ("textures", ElementKind::Texture, TEXTURE),
]; // fixed: the top-level arrays of objects of glTF 2.0

/// What an element of the source file is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ElementKind {
    /// The top-level object of the file.
    Document,
    /// The `asset` object.
    Asset,
    /// A node.
    Node,
    /// A mesh.
    Mesh,
    /// A primitive of a mesh.
    Primitive,
    /// A vertex attribute of a primitive.
    Attribute,
    /// A `JOINTS_n` or `WEIGHTS_n` attribute.
    JointSet,
    /// A morph target of a primitive.
    MorphTarget,
    /// A material.
    Material,
    /// A texture.
    Texture,
    /// An image.
    Image,
    /// A texture sampler.
    Sampler,
    /// A skin.
    Skin,
    /// An animation.
    Animation,
    /// A channel of an animation.
    Channel,
    /// A camera.
    Camera,
    /// A scene.
    Scene,
    /// An extension: a name in `extensionsUsed` or `extensionsRequired`, or an object's
    /// `extensions` entry.
    Extension,
    /// A custom property (`extras`).
    Extras,
    /// An accessor.
    Accessor,
    /// A buffer view.
    BufferView,
    /// A buffer.
    Buffer,
}

impl ElementKind {
    /// The name of the kind in the report (`joint_set`, `morph_target`).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Document => "document",
            Self::Asset => "asset",
            Self::Node => "node",
            Self::Mesh => "mesh",
            Self::Primitive => "primitive",
            Self::Attribute => "attribute",
            Self::JointSet => "joint_set",
            Self::MorphTarget => "morph_target",
            Self::Material => "material",
            Self::Texture => "texture",
            Self::Image => "image",
            Self::Sampler => "sampler",
            Self::Skin => "skin",
            Self::Animation => "animation",
            Self::Channel => "channel",
            Self::Camera => "camera",
            Self::Scene => "scene",
            Self::Extension => "extension",
            Self::Extras => "extras",
            Self::Accessor => "accessor",
            Self::BufferView => "buffer_view",
            Self::Buffer => "buffer",
        }
    }
}

/// Why an element was dropped.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Cause {
    /// An import setting chose it (names the option).
    Setting(&'static str),
    /// A decision of the design (names the page and section).
    Decision(&'static str),
    /// A gap of the importer (names the limitation id).
    Gap(&'static str),
    /// The importer does not know the element.
    Unknown,
}

/// What happened to an element. A refused element fails the import: its code is the error,
/// and there is no report.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Outcome {
    /// Imported as it is (into the product of the entry's label, if any).
    Kept,
    /// Imported as something else.
    Converted {
        /// What it became.
        into: String,
    },
    /// Made by the importer because the file does not have it.
    Generated {
        /// What was made.
        what: String,
    },
    /// Left out.
    Dropped {
        /// Why.
        cause: Cause,
        /// The code of the note (`ATL-IMPORT-0015` for a known element left out, `0021` for
        /// an unknown one).
        code: ErrorCode,
        /// What was left out, as the note names it (the place, for an unknown element).
        what: String,
        /// Why, as the note says it (empty for an unknown element).
        detail: String,
    },
}

/// One element of the source file and its outcome.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ReportEntry {
    /// The element's place as a JSON pointer into the file (`/meshes/0/primitives/1`).
    pub at: String,
    /// What the element is.
    pub kind: ElementKind,
    /// The label of the product it became, if any.
    pub label: Option<String>,
    /// What happened to it.
    pub outcome: Outcome,
}

/// Every element of a model's source file and what happened to it, sorted by place.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ImportReport {
    /// One or more entries per element, sorted by `at` (numbers in numeric order).
    pub entries: Vec<ReportEntry>,
}

impl ImportReport {
    /// The dropped entries as notes: one diagnostic per distinct note, sorted by what it names.
    #[must_use]
    pub fn notes(&self) -> Vec<Diagnostic> {
        let mut distinct = BTreeSet::new();
        for entry in &self.entries {
            if let Outcome::Dropped {
                code, what, detail, ..
            } = &entry.outcome
            {
                distinct.insert((what.as_str(), detail.as_str(), *code));
            }
        }
        distinct
            .into_iter()
            .map(|(what, detail, code)| {
                if code == UNKNOWN_ELEMENT.code {
                    Diagnostic::new(&UNKNOWN_ELEMENT, &[("at", what.to_owned())])
                } else {
                    Diagnostic::new(
                        &MODEL_IGNORED,
                        &[("what", what.to_owned()), ("detail", detail.to_owned())],
                    )
                }
            })
            .collect()
    }
}

/// A JSON pointer token: `~` and `/` escaped.
pub(super) fn token(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

/// The note of an extension the importer does not read.
pub(super) fn extension_note(name: &str) -> (String, &'static str) {
    (
        format!("the extension `{name}`"),
        "it is not supported, so what it adds is left out",
    )
}

/// What a stage left out, at its place in the file.
struct Drop {
    at: String,
    kind: ElementKind,
    outcome: Outcome,
}

/// What the stages of one import left out, each at its place in the file.
#[derive(Default)]
pub(super) struct Notes(Vec<Drop>);

impl Notes {
    /// Element `at` (a JSON pointer) of `kind` is left out for `cause`; the note names `what`
    /// and says `detail` (`ATL-IMPORT-0015`).
    pub(super) fn add(
        &mut self,
        (at, kind): (String, ElementKind),
        cause: Cause,
        what: impl Into<String>,
        detail: impl Into<String>,
    ) {
        self.0.push(Drop {
            at,
            kind,
            outcome: dropped(cause, what.into(), detail.into()),
        });
    }
}

fn dropped(cause: Cause, what: String, detail: String) -> Outcome {
    Outcome::Dropped {
        cause,
        code: MODEL_IGNORED.code,
        what,
        detail,
    }
}

/// What the import made of one glTF mesh: its label and, per primitive, the label of its
/// product (none when the primitive was left out) and whether its tangents were made.
pub(super) struct MeshFacts {
    pub(super) label: String,
    pub(super) primitives: Vec<(Option<String>, bool)>,
}

/// What the import made, for the entries of the elements no stage left out.
pub(super) struct Facts<'a> {
    pub(super) meshes: &'a [MeshFacts],
    /// The label of each material.
    pub(super) materials: &'a [String],
    /// The first product label of each texture a material uses.
    pub(super) textures: &'a BTreeMap<usize, String>,
    /// The base label of each image a texture product was made from.
    pub(super) images: &'a BTreeMap<usize, String>,
    /// The label of each skeleton (one per skin).
    pub(super) skeletons: &'a [String],
    /// The label of each animation's clip, none when it was left out.
    pub(super) clips: &'a [Option<String>],
    pub(super) nodes: &'a [Node],
    /// Whether each node is in the chosen scene.
    pub(super) shown: &'a [bool],
}

/// The place of an entry for sorting: numbers by value, names by text, a number first.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Part<'a> {
    Index(usize),
    Name(&'a str),
}

fn place(at: &str) -> Vec<Part<'_>> {
    at.split('/')
        .skip(1)
        .map(|part| part.parse().map_or(Part::Name(part), Part::Index))
        .collect()
}

fn items<'a>(object: &'a Json, key: &str) -> &'a [Json] {
    object.get(key).and_then(Json::as_arr).unwrap_or(&[])
}

struct Builder<'a> {
    doc: &'a GltfDoc,
    facts: &'a Facts<'a>,
    /// The drops of the stages by place, taken as their elements are reached.
    own: BTreeMap<String, Vec<Drop>>,
    entries: Vec<ReportEntry>,
}

impl Builder<'_> {
    fn push(&mut self, at: String, kind: ElementKind, label: Option<String>, outcome: Outcome) {
        self.entries.push(ReportEntry {
            at,
            kind,
            label,
            outcome,
        });
    }

    /// The entries of element `at`: what the stages left out there, else the drop of its parent
    /// (`inherited`), else `outcome`. Returns the drop its own children inherit.
    fn element(
        &mut self,
        at: &str,
        (kind, label): (ElementKind, Option<String>),
        outcome: Outcome,
        inherited: Option<&Outcome>,
    ) -> Option<Outcome> {
        let rows: Vec<Outcome> = match self.own.remove(at) {
            Some(drops) => drops.into_iter().map(|drop| drop.outcome).collect(),
            None => vec![inherited.cloned().unwrap_or(outcome)],
        };
        let first = rows
            .iter()
            .find(|row| matches!(row, Outcome::Dropped { .. }))
            .cloned();
        for row in rows {
            self.push(at.to_owned(), kind, label.clone(), row);
        }
        first
    }

    /// The `extras`, `extensions` and unknown keys of the object at `at`.
    fn keys(&mut self, at: &str, value: &Json, kind: ElementKind, known: &[&str]) {
        for (key, field) in value.as_obj().unwrap_or(&[]) {
            let here = format!("{at}/{}", token(key));
            match key.as_str() {
                "extras" => self.extras(&here, field),
                "extensions" => {
                    for (name, _) in field.as_obj().unwrap_or(&[]) {
                        let outcome = if SUPPORTED.contains(&name.as_str()) {
                            Outcome::Kept
                        } else {
                            let (what, detail) = extension_note(name);
                            dropped(Cause::Gap(GAP), what, detail.to_owned())
                        };
                        let at = format!("{here}/{}", token(name));
                        self.element(&at, (ElementKind::Extension, None), outcome, None);
                    }
                }
                key if known.contains(&key) => {}
                _ => {
                    let outcome = Outcome::Dropped {
                        cause: Cause::Unknown,
                        code: UNKNOWN_ELEMENT.code,
                        what: here.clone(),
                        detail: String::new(),
                    };
                    self.element(&here, (kind, None), outcome, None);
                }
            }
        }
    }

    /// Custom properties: one entry per key of an object, else one for the value.
    fn extras(&mut self, at: &str, value: &Json) {
        let drop = || {
            dropped(
                Cause::Gap(GAP),
                "custom properties (`extras`)".to_owned(),
                "they are not imported yet".to_owned(),
            )
        };
        match value.as_obj() {
            Some(keys) if !keys.is_empty() => {
                for (key, _) in keys {
                    let here = format!("{at}/{}", token(key));
                    self.element(&here, (ElementKind::Extras, None), drop(), None);
                }
            }
            _ => {
                self.element(at, (ElementKind::Extras, None), drop(), None);
            }
        }
    }

    /// The label and the outcome of element `at` of a top-level array of `kind`, when no stage
    /// left it out.
    fn decide(&mut self, kind: ElementKind, at: usize) -> (Option<String>, Outcome) {
        let facts = self.facts;
        let unused = |what: &str| {
            dropped(
                Cause::Decision(UNUSED_DECISION),
                format!("{what} no material uses"),
                "they are not imported".to_owned(),
            )
        };
        match kind {
            ElementKind::Image => match facts.images.get(&at) {
                Some(label) => (Some(label.clone()), Outcome::Kept),
                None => (None, unused("images")),
            },
            ElementKind::Texture => match facts.textures.get(&at) {
                Some(label) => (Some(label.clone()), Outcome::Kept),
                None => (None, unused("textures")),
            },
            ElementKind::Material => (facts.materials.get(at).cloned(), Outcome::Kept),
            ElementKind::Mesh => (
                facts.meshes.get(at).map(|mesh| mesh.label.clone()),
                Outcome::Kept,
            ),
            ElementKind::Skin => (facts.skeletons.get(at).cloned(), Outcome::Kept),
            ElementKind::Animation => (facts.clips.get(at).cloned().flatten(), Outcome::Kept),
            ElementKind::Node => {
                if facts.nodes.get(at).is_some_and(|node| node.sheared) {
                    let outcome = dropped(
                        Cause::Gap(SHEAR_GAP),
                        "the shear of a node matrix".to_owned(),
                        "the node keeps its translation, rotation and scale".to_owned(),
                    );
                    self.push(
                        format!("/nodes/{at}/matrix"),
                        ElementKind::Node,
                        None,
                        outcome,
                    );
                }
                if facts.shown.get(at).copied().unwrap_or(true) {
                    (None, Outcome::Kept)
                } else {
                    let outcome = dropped(
                        Cause::Decision(SCENE_DECISION),
                        "nodes outside the chosen scene".to_owned(),
                        "they are not imported".to_owned(),
                    );
                    (None, outcome)
                }
            }
            ElementKind::Scene => {
                let chosen = self
                    .doc
                    .root
                    .get("scene")
                    .and_then(Json::as_usize)
                    .unwrap_or(0);
                if at == chosen {
                    (None, Outcome::Kept)
                } else {
                    let outcome = dropped(
                        Cause::Decision(SCENE_DECISION),
                        "scenes other than the chosen one".to_owned(),
                        "only the scene `scene` names (or the first) is imported".to_owned(),
                    );
                    (None, outcome)
                }
            }
            _ => (None, Outcome::Kept),
        }
    }

    /// The primitives of mesh `m` at `at`, their attributes and morph targets.
    fn primitives(&mut self, at: &str, mesh: &Json, m: usize, parent: Option<&Outcome>) {
        for (p, primitive) in items(mesh, "primitives").iter().enumerate() {
            let here = format!("{at}/primitives/{p}");
            let (label, generated) = self
                .facts
                .meshes
                .get(m)
                .and_then(|facts| facts.primitives.get(p))
                .cloned()
                .unwrap_or((None, false));
            let kind = (ElementKind::Primitive, label.clone());
            let dropped = self.element(&here, kind, Outcome::Kept, parent);
            self.keys(&here, primitive, ElementKind::Primitive, PRIMITIVE);
            for (name, _) in primitive
                .get("attributes")
                .and_then(Json::as_obj)
                .unwrap_or(&[])
            {
                let kind = if name.starts_with("JOINTS_") || name.starts_with("WEIGHTS_") {
                    ElementKind::JointSet
                } else {
                    ElementKind::Attribute
                };
                let at = format!("{here}/attributes/{}", token(name));
                self.element(&at, (kind, label.clone()), Outcome::Kept, dropped.as_ref());
            }
            for t in 0..items(primitive, "targets").len() {
                let at = format!("{here}/targets/{t}");
                let kind = (ElementKind::MorphTarget, None);
                self.element(&at, kind, Outcome::Kept, dropped.as_ref());
            }
            if generated {
                let outcome = Outcome::Generated {
                    what: "tangents from the normals and the first texture coordinates".to_owned(),
                };
                let at = format!("{here}/attributes/TANGENT");
                self.push(at, ElementKind::Attribute, label, outcome);
            }
        }
    }

    /// The channels of animation `a` at `at`: a track on a node that is not a joint of a skin
    /// is kept in the clip but moves nothing yet.
    fn channels(&mut self, at: &str, animation: &Json, a: usize, joints: &BTreeSet<usize>) {
        let label = self.facts.clips.get(a).cloned().flatten();
        for (c, channel) in items(animation, "channels").iter().enumerate() {
            let here = format!("{at}/channels/{c}");
            let node = self
                .doc
                .animations
                .get(a)
                .and_then(|def| def.channels.get(c))
                .and_then(|def| def.node);
            let outcome = match node {
                Some(node) if !joints.contains(&node) => dropped(
                    Cause::Gap(TRACK_GAP),
                    "tracks on nodes that are not joints".to_owned(),
                    "the clip keeps them, but only the joints of a skin are animated yet"
                        .to_owned(),
                ),
                _ => Outcome::Kept,
            };
            self.element(&here, (ElementKind::Channel, label.clone()), outcome, None);
            self.keys(&here, channel, ElementKind::Channel, CHANNEL);
        }
    }
}

/// The report of an import: every element of `doc` with what the stages left out (`drops`)
/// or, for the rest, what the import made of it (`facts`), sorted by place.
pub(super) fn build(doc: &GltfDoc, facts: &Facts<'_>, drops: Notes) -> ImportReport {
    let mut own: BTreeMap<String, Vec<Drop>> = BTreeMap::new();
    for drop in drops.0 {
        own.entry(drop.at.clone()).or_default().push(drop);
    }
    let mut builder = Builder {
        doc,
        facts,
        own,
        entries: Vec::new(),
    };
    let root = &doc.root;
    builder.keys("", root, ElementKind::Document, ROOT);
    if let Some(asset) = root.get("asset") {
        builder.keys("/asset", asset, ElementKind::Asset, ASSET);
    }
    let joints: BTreeSet<usize> = doc
        .skins
        .iter()
        .flat_map(|skin| skin.joints.iter().copied())
        .collect();
    for (key, kind, known) in ARRAYS {
        for (i, item) in items(root, key).iter().enumerate() {
            let at = format!("/{key}/{i}");
            let (label, outcome) = builder.decide(kind, i);
            let dropped = builder.element(&at, (kind, label), outcome, None);
            builder.keys(&at, item, kind, known);
            match kind {
                ElementKind::Mesh => builder.primitives(&at, item, i, dropped.as_ref()),
                ElementKind::Animation => builder.channels(&at, item, i, &joints),
                _ => {}
            }
        }
    }
    for key in ["extensionsUsed", "extensionsRequired"] {
        for k in 0..items(root, key).len() {
            let at = format!("/{key}/{k}");
            builder.element(&at, (ElementKind::Extension, None), Outcome::Kept, None);
        }
    }
    // Drops at places that are not elements themselves (`/accessors/0/sparse`, `/nodes/3/skin`).
    for (at, drops) in std::mem::take(&mut builder.own) {
        for drop in drops {
            builder.push(at.clone(), drop.kind, None, drop.outcome);
        }
    }
    let mut entries = builder.entries;
    entries.sort_by(|a, b| place(&a.at).cmp(&place(&b.at)).then_with(|| a.cmp(b)));
    entries.dedup();
    ImportReport { entries }
}

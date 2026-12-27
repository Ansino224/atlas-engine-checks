//! How an export packs the files its scenes name, and what an exported game cannot show.
//!
//! - The model and the picture of a mesh are packed as the product an importer makes of them
//!   ([`packed`], [`ExportProducts`]; EXP-C1), not as the creator's file.
//! - A sound is packed as the file with its import settings applied, wherever it is named (AU-P5b).
//! - What the animators of the scenes play is packed as the skeleton of each model and the clips
//!   reached, one entry each ([`ExportProducts::add_made`]; EXP-C2): the clip an animator
//!   names, or those the states of its graph name. The animators come from the same walk that
//!   decides what is packed ([`Animators`] over [`ProjectRules`]), so they follow the resolved
//!   documents: a parent's model is found through the scene that extends it. The prefabs the
//!   scenes instance are walked as scenes are, so their models and animators are packed the same
//!   way (SPN-1).
//! - Each scene is packed cooked beside its text ([`atlas_runtime::project::cook_project_scene`],
//!   TG-13), so the game loads it without reading the text: the entry scene, and those a script
//!   names (`scene.change`) or `pack.include` lists (APP-1).
//! - A model only code names (`pack.include` of the settings, or a script's literal) is packed as
//!   its product with its skeleton and every clip, so code may set an animator to any of them
//!   (L-assets-18).
//! - An animation the engine cannot play (a model without a skin, a clip it does not have, a graph
//!   that is not valid) is not packed, and the report names it with the reason (EXP-B).

use std::cell::RefCell;
use std::collections::BTreeMap;

use atlas_anim::errors::NO_SKELETON;
use atlas_assets::{
    clip_path, decode_sound_product, encode_sound_product, product_path, sound_asset_of,
    BuildProducts, CookRules, EntryKind, Named, PackManifest, PackWriter, Packed, Product,
    Products, Project, ProjectPath, Reached, SOUND_ASSET_TYPE,
};
use atlas_core::{err, AtlasError, Result};
use atlas_format::{to_text, Document};
use atlas_import::{
    compiled_graph, cooked_sound, import_file, is_sound, model_animation, model_bones,
    model_tracks, Imported, ImporterSet, ModelAsset, SoundCache,
};
use atlas_project::{included, Preset, ProjectRules};
use atlas_reflect::Value;
use atlas_render::WARM_UP_FILE;
use atlas_runtime::project::cook_project_scene;
use atlas_runtime::PackSource;
use atlas_scene_render::animation::{decode_clip, decode_skeleton, encode_clip, encode_skeleton};
use atlas_scene_render::product::cook_product;

use crate::errors::{NOT_SHOWN, STRICT_NOT_SHOWN};

/// The document type of a scene.
const SCENE: &str = "scene"; // fixed: the header type of a scene document
/// The document type of a prefab, which a scene instances.
const PREFAB: &str = "prefab"; // fixed: the header type of a prefab document
/// The document type of the settings.
const SETTINGS: &str = "settings"; // fixed: the header type of a settings document
/// The scene component that plays an animation.
const ANIMATOR: &str = "Animator"; // fixed: the component of atlas-scene
/// What a file that is not shown is for: a model's skeleton and clips.
const ANIMATION: &str = "animation"; // fixed: the wording of ATL-EXPORT-0010
/// What a file that is not shown is for: a graph document.
const GRAPH: &str = "animation graph"; // fixed: the wording of ATL-EXPORT-0010

/// The scene fields whose files are not packed as they are, and how they are.
const PACKED_FIELDS: [(&str, Packed); 3] = [
    (".Mesh.path", Packed::Product(EntryKind::Model)),
    (".Mesh.texture", Packed::Product(EntryKind::Picture)),
    // The entries of its skeleton and clips are added after the walk: the clips are not files.
    (".Animator.skeleton", Packed::LeftOut),
]; // fixed: the fields of atlas_project::SCENE_FILE_FIELDS that name a source the engine imports
/// Where a `material` document names its pictures; no other document of the engine has the field.
const MATERIAL_TEXTURES: &str = "textures."; // fixed: the field of atlas-assets' material document
/// The extensions of the models the engine imports.
const MODELS: [&str; 2] = ["gltf", "glb"]; // fixed: the model sources of atlas-import
/// The place that asks for the cooked entry scene.
const ENTRY_SCENE: &str = "project.atl entry_scene"; // fixed: the field of the project manifest
/// The label prefix of a clip inside a model; an animator names the clip without it.
const CLIP_LABEL: &str = "clip/"; // fixed: the clip label of atlas-import's glTF import

/// Whether `path` is a model the engine imports.
fn is_model(path: &str) -> bool {
    path.rsplit_once('.')
        .is_some_and(|(_, extension)| MODELS.iter().any(|m| m.eq_ignore_ascii_case(extension)))
}

/// Whether the preset packs the file at `path` though nothing names it: what it includes, and the
/// list of the shader variants a run makes ready at its start, unless it excludes it.
pub(crate) fn asked_for(preset: &Preset, path: &str) -> bool {
    let everything = ["**".to_owned()];
    let include = if path == WARM_UP_FILE {
        &everything[..]
    } else {
        &preset.include[..]
    };
    included(path, include, &preset.exclude)
}

/// How an export packs the file a document names: a model anywhere but as an animator's skeleton
/// is its product, so one only code names (`pack.include`, a script's literal) is too.
pub(crate) fn packed(named: &Named) -> Packed {
    if is_sound(&named.target) {
        return Packed::Product(EntryKind::CookedSound);
    }
    // A picture of a material, which `MaterialRules` names.
    if named.place.starts_with(MATERIAL_TEXTURES) {
        return Packed::Product(EntryKind::Picture);
    }
    match PACKED_FIELDS
        .iter()
        .find(|(field, _)| named.place.ends_with(field))
    {
        Some((_, packed)) => *packed,
        None if is_model(&named.target) => Packed::Product(EntryKind::Model),
        None => Packed::AsIs,
    }
}

/// What one animator of a scene plays, or a model code may play whole.
#[derive(Debug)]
struct Plays {
    clip: String,
    graph: String,
    /// Where it is: `scenes/main.atl entities[2].Animator`, or `settings.atl pack.include[0]`.
    place: String,
    /// Every clip of the model: code names it (L-assets-18).
    every: bool,
}

/// The products of an export: those of the build, the imported ones made when asked for, the
/// animations and the cooked scenes.
pub(crate) struct ExportProducts<'a> {
    project: &'a Project,
    set: &'a ImporterSet,
    built: BuildProducts<'a>,
    /// The cooked sounds.
    sounds: &'a dyn SoundCache,
    /// The animation products and the cooked scenes, by entry.
    made: BTreeMap<ProjectPath, Vec<u8>>,
}

impl<'a> ExportProducts<'a> {
    /// The products of `project` with the build `built`, imported by `set`.
    pub(crate) fn new(
        project: &'a Project,
        set: &'a ImporterSet,
        built: BuildProducts<'a>,
        sounds: &'a dyn SoundCache,
    ) -> Self {
        Self {
            project,
            set,
            built,
            sounds,
            made: BTreeMap::new(),
        }
    }

    /// Makes the cooked scenes of the pack of `manifest` and the products of what `animators`
    /// play and adds them to `reached`, with the place that asks for each; a scene that does not
    /// load and a model that does not import are problems of the reach. Gives what cannot play, by
    /// path. With problems the cook refuses the reach, and nothing is made.
    pub(crate) fn add_made(
        &mut self,
        animators: Animators,
        manifest: &PackManifest,
        reached: &mut Reached,
    ) -> Vec<NotShown> {
        let mut missing = Missing::default();
        if reached.problems.is_empty() {
            if let Err(error) = self.add_scenes(manifest, reached) {
                reached.problems.push(error);
            }
            for (skeleton, plays) in animators.found.into_inner() {
                if let Err(error) = self.add_model(&skeleton, &plays, reached, &mut missing) {
                    reached.problems.push(error);
                }
            }
        }
        missing.files()
    }

    /// Adds the cooked form of each scene, made from a pack of the documents it is loaded with.
    fn add_scenes(&mut self, manifest: &PackManifest, reached: &mut Reached) -> Result<()> {
        let mut documents = PackWriter::new(manifest.clone()).store_only();
        for (path, kind) in &reached.files {
            if matches!(kind, EntryKind::Document | EntryKind::Scene) {
                if let Some(bytes) = self.built.product(path)? {
                    documents.add(path.as_str(), *kind, bytes)?;
                }
            }
        }
        let documents = PackSource::open("(export)", documents.finish()?)?;
        let scenes = reached.files.iter();
        let scenes: Vec<ProjectPath> = scenes
            .filter(|(_, kind)| **kind == EntryKind::Scene)
            .map(|(path, _)| path.clone())
            .collect();
        for scene in scenes {
            let kind = EntryKind::CookedScene;
            let bytes = cook_project_scene(&documents, scene.as_str())?;
            let entry = product_path(scene.as_str(), kind).unwrap_or_default();
            // A scene but the first is asked for by the place that packs it.
            let reason = if scene.as_str() == manifest.entry_scene {
                ENTRY_SCENE
            } else {
                scene.as_str()
            };
            self.add(&scene, kind, (entry, bytes), reason.to_owned(), reached)?;
        }
        Ok(())
    }

    /// Adds the skeleton and the clips that `plays` reach of the model at `skeleton`.
    fn add_model(
        &mut self,
        skeleton: &str,
        plays: &[Plays],
        reached: &mut Reached,
        missing: &mut Missing,
    ) -> Result<()> {
        let path = ProjectPath::new(skeleton)?;
        let model = match import_file(self.project, self.set, &path)? {
            Imported::Model(model) => Some(model),
            _ => None,
        };
        let mut first = None;
        let mut clips: BTreeMap<String, String> = BTreeMap::new();
        for plays in plays {
            let found = self.clips(skeleton, model.as_ref(), plays, missing);
            if let Some((names, place)) = found {
                first.get_or_insert_with(|| {
                    if plays.every {
                        plays.place.clone()
                    } else {
                        format!("{}.skeleton", plays.place)
                    }
                });
                for name in names {
                    clips.entry(name).or_insert_with(|| place.clone());
                }
            }
        }
        let (Some(model), Some(first)) = (model, first) else {
            return Ok(());
        };
        let bones = model_bones(&model, skeleton)?;
        let bytes = encode_skeleton(&bones);
        let read = decode_skeleton(skeleton, &bytes)?;
        let entry = product_path(skeleton, EntryKind::Skeleton).unwrap_or_default();
        self.add(&path, EntryKind::Skeleton, (entry, bytes), first, reached)?;
        for (clip, place) in clips {
            let bytes = encode_clip(bones.len(), &model_tracks(&model, skeleton, &clip)?);
            decode_clip(skeleton, &read, &bytes)?;
            let entry = clip_path(skeleton, &clip);
            self.add(&path, EntryKind::Clip, (entry, bytes), place, reached)?;
        }
        Ok(())
    }

    /// Adds the product `entry` of `source`, which `reason` asks for.
    fn add(
        &mut self,
        source: &ProjectPath,
        kind: EntryKind,
        (entry, bytes): (String, Vec<u8>),
        reason: String,
        reached: &mut Reached,
    ) -> Result<()> {
        let entry = ProjectPath::new(&entry)?;
        let product = Product {
            source: source.clone(),
            kind,
            reason,
        };
        reached.products.insert(entry.clone(), product);
        self.made.insert(entry, bytes);
        Ok(())
    }

    /// The clips of `model` (the file at `skeleton`, `None` when it is no model) that `plays` plays
    /// and the place that asks for them; `None`, noted in `missing`, when it cannot play.
    fn clips(
        &self,
        skeleton: &str,
        model: Option<&ModelAsset>,
        plays: &Plays,
        missing: &mut Missing,
    ) -> Option<(Vec<String>, String)> {
        let place = &plays.place;
        if plays.every {
            // A model without a skin has no animation to pack; it is still drawn.
            let model = model?;
            model_bones(model, skeleton).ok()?;
            let names = model.clips.iter().map(|clip| {
                let label = clip.label.as_str();
                label.strip_prefix(CLIP_LABEL).unwrap_or(label).to_owned()
            });
            return Some((names.collect(), place.clone()));
        }
        let names = if plays.graph.is_empty() {
            Some((vec![plays.clip.clone()], format!("{place}.clip")))
        } else {
            let here = format!("{place}.graph");
            match self.graph_clips(&plays.graph) {
                Ok(names) => Some((names, format!("{} for {here}", plays.graph))),
                Err(error) => {
                    missing.add(&plays.graph, GRAPH, here, &error);
                    None
                }
            }
        };
        let here = || format!("{place}.skeleton");
        let Some(model) = model else {
            let reason = format!("the file `{skeleton}` is not a model");
            missing.add(
                skeleton,
                ANIMATION,
                here(),
                &err!(NO_SKELETON, reason = reason),
            );
            return None;
        };
        if let Err(error) = model_bones(model, skeleton) {
            missing.add(skeleton, ANIMATION, here(), &error);
            return None;
        }
        let (names, place) = names?;
        for name in &names {
            if let Err(error) = model_animation(model, skeleton, name) {
                missing.add(skeleton, ANIMATION, place, &error);
                return None;
            }
        }
        Some((names, place))
    }

    /// The clips the graph document at `path` plays, read as the pack holds it.
    fn graph_clips(&self, path: &str) -> Result<Vec<String>> {
        let text = match self.built.product(&ProjectPath::new(path)?)? {
            Some(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            None => String::new(),
        };
        Ok(compiled_graph(path, &text)?.1)
    }
}

impl Products for ExportProducts<'_> {
    fn product(&self, path: &ProjectPath) -> Result<Option<Vec<u8>>> {
        self.built.product(path)
    }

    fn imported(&self, entry: &ProjectPath, wanted: &Product) -> Result<Option<Vec<u8>>> {
        match self.made.get(entry) {
            Some(bytes) => Ok(Some(bytes.clone())),
            None if wanted.kind == EntryKind::CookedSound => {
                let sound = cooked_sound(self.project, &wanted.source, Some(self.sounds))?;
                let bytes = encode_sound_product(&sound);
                decode_sound_product(entry.as_str(), &bytes)?;
                Ok(Some(bytes))
            }
            None => cook_product(self.project, self.set, &wanted.source, wanted.kind),
        }
    }
}

/// The animations that cannot play: the place and the reason of the first, by path and then by
/// what they are for.
#[derive(Debug, Default)]
struct Missing(BTreeMap<(String, &'static str), (String, String)>);

impl Missing {
    fn add(&mut self, path: &str, what: &'static str, place: String, reason: &AtlasError) {
        self.0
            .entry((path.to_owned(), what))
            .or_insert_with(|| (place, reason.to_string()));
    }

    fn files(self) -> Vec<NotShown> {
        let rows = self.0.into_iter();
        rows.map(|((path, what), (place, reason))| NotShown {
            path,
            what,
            place,
            reason,
        })
        .collect()
    }
}

/// A file of the export the runner does not show.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct NotShown {
    /// Its project path.
    pub path: String,
    /// What it is for: `animation` or `animation graph`.
    pub what: &'static str,
    /// The first place that names it.
    pub place: String,
    /// Why it is not shown.
    pub reason: String,
}

impl NotShown {
    /// The coded warning of the file.
    #[must_use]
    pub fn warning(&self) -> AtlasError {
        err!(
            NOT_SHOWN,
            what = self.what,
            path = self.path,
            place = self.place,
            reason = self.reason
        )
    }
}

/// Refuses an export with files the runner does not show.
///
/// # Errors
/// `ATL-EXPORT-0011` with their number and the first.
pub fn check_strict(files: &[NotShown]) -> Result<()> {
    match files.first() {
        Some(first) => Err(err!(
            STRICT_NOT_SHOWN,
            count = files.len(),
            first = format!("{} `{}`", first.what, first.path)
        )),
        None => Ok(()),
    }
}

/// The cook rules of a project, keeping what the animators of the scenes play by the model they
/// name.
#[derive(Debug, Default)]
pub(crate) struct Animators {
    found: RefCell<BTreeMap<String, Vec<Plays>>>,
}

impl Animators {
    /// Keeps every animator under `value`, at `place` of the scene `file`, that names a model.
    fn note(&self, file: &ProjectPath, value: &Value, place: &str) {
        match value {
            Value::Struct(fields) => {
                for (name, field) in fields {
                    let here = match place {
                        "" => name.clone(),
                        _ => format!("{place}.{name}"),
                    };
                    if name == ANIMATOR {
                        self.animator(format!("{file} {here}"), field);
                    }
                    self.note(file, field, &here);
                }
            }
            Value::List(items) => {
                for (i, item) in items.iter().enumerate() {
                    self.note(file, item, &format!("{place}[{i}]"));
                }
            }
            _ => {}
        }
    }

    fn animator(&self, place: String, animator: &Value) {
        let text = |key| match animator.field(key) {
            Some(Value::Str(text)) => text.clone(),
            _ => String::new(),
        };
        let skeleton = text("skeleton");
        if !skeleton.is_empty() {
            let plays = Plays {
                clip: text("clip"),
                graph: text("graph"),
                place,
                every: false,
            };
            let mut found = self.found.borrow_mut();
            found.entry(skeleton).or_default().push(plays);
        }
    }

    /// Keeps every model of `named`, which only code names (the settings' `pack.include` or the
    /// literals of a script, at `file`), to pack with all its clips.
    fn every_clip(&self, file: &ProjectPath, named: &[Named]) {
        let mut found = self.found.borrow_mut();
        for model in named.iter().filter(|n| is_model(&n.target)) {
            found.entry(model.target.clone()).or_default().push(Plays {
                clip: String::new(),
                graph: String::new(),
                place: format!("{file} {}", model.place),
                every: true,
            });
        }
    }
}

impl CookRules for Animators {
    fn document_files(
        &self,
        project: &Project,
        path: &ProjectPath,
        document: &Document,
    ) -> Result<Vec<Named>> {
        match document.header.doc_type.as_str() {
            // A prefab's animators play wherever an instance of it is (SPN-1).
            SCENE | PREFAB => self.note(path, &document.value, ""),
            // What a run refuses is a problem of the export.
            SOUND_ASSET_TYPE => {
                sound_asset_of(path.as_str(), &to_text(document)?)?;
            }
            _ => {}
        }
        let named = ProjectRules.document_files(project, path, document)?;
        if document.header.doc_type == SETTINGS {
            self.every_clip(path, &named);
        }
        Ok(named)
    }

    fn source_files(&self, project: &Project, path: &ProjectPath) -> Result<Vec<Named>> {
        // Only a script names files among sources (its literals).
        let named = ProjectRules.source_files(project, path)?;
        self.every_clip(path, &named);
        Ok(named)
    }

    fn is_content(&self, path: &ProjectPath) -> bool {
        ProjectRules.is_content(path)
    }
}

#[cfg(test)]
#[path = "export_content_tests.rs"]
mod tests;

//! The files each document type of a project names, for the cook step of an export
//! (build-system design, section 6.2, EX-2): [`ProjectRules`] is the [`CookRules`] of
//! `atlas-assets` for the project's own documents, so [`atlas_assets::reach`] from
//! [`MANIFEST_FILE`](crate::MANIFEST_FILE) finds what the runtime reads.
//!
//! | Document type | Names |
//! |---|---|
//! | `project` | `entry_scene`; `settings` when the file exists, else the defaults below |
//! | `settings` | `input.map`, else `input.atl` when it exists; `saves.kinds`, else `saves.atl` when it exists; `scripts.files`, else every `.as` and `.lua` under `scripts/`; `audio.preload`; every content file a glob of `pack.include` matches |
//! | `scene`, `prefab` | in every component, at any depth and in lists too: the fields of [`SCENE_FILE_FIELDS`] and [`SCENE_LIST_FILE_FIELDS`] (an empty field and a view texture, `view:<name>`, name nothing), and any other text that is a content file of the project or is written as one (`icons/key.png`); the prefab file of every instance (`prefabs/<name>.atl`, or the file of that stem in a subfolder) and the files the overrides of an instance write into a component (SPN-1) |
//! | `sound_asset` | the `sound` of every entry of `clips` |
//! | `ui` | `theme.font` and the `image` of every element, without the view textures |
//! | a script (`.as`, `.lua`) | every content file one of its string literals is (`line 3`), and the prefab whose name a literal is exactly |
//!
//! The settings are read with the same functions as the runtime's, so a setting the runtime
//! refuses is a problem here too, and a glob of `pack.include` that matches no file is one. A file
//! a script opens by a name it builds at run time is no literal: the settings declare it in
//! `pack.include` (L-assets-16).

use std::collections::BTreeMap;

use atlas_assets::{CookRules, Named, Project, ProjectPath};
use atlas_core::Result;
use atlas_format::Document;
use atlas_reflect::Value;

use crate::audio_settings::preload_sounds_of;
use crate::export_preset::glob_matches;
use crate::input_map::named_file;
use crate::manifest::Manifest;
use crate::pack_settings::{bad_pack_setting, pack_include_of};
use crate::script_names::script_strings;
use crate::scripts::{script_files_of, SCRIPTS_DIR};
use crate::{save_kinds_file_of, INPUT_MAP_FILE, SAVE_KINDS_FILE};

/// The scene components whose fields name project files: the component and the field.
pub const SCENE_FILE_FIELDS: [(&str, &str); 8] = [
    ("Animator", "skeleton"),
    ("Animator", "graph"),
    ("AudioSource", "sound"),
    ("Collider", "material"),
    ("Mesh", "path"),
    ("Mesh", "texture"),
    ("Mesh", "material"),
    ("UiScreen", "document"),
]; // fixed: the path fields of the scene components of `atlas-scene`, checked by a test
/// The fields in a list of a scene component that name project files: the component and the path of
/// the field, `[]` for every item.
pub const SCENE_LIST_FILE_FIELDS: [(&str, &str); 1] = [("Colliders", "parts[].material")]; // fixed: with SCENE_FILE_FIELDS, every file field of the engine's components, checked by a test
/// Folders at the project root that hold no content: the tests and a native crate's sources.
const NOT_CONTENT_DIRS: [&str; 2] = ["tests/", "src/"]; // fixed: the template and ADR 0041 folders
/// Files at the project root that are no content: a native crate's build files, the export
/// presets and the Studio's layout.
const NOT_CONTENT_FILES: [&str; 5] = [
    "Cargo.toml",
    "Cargo.lock",
    "build.rs",
    "export.atl",
    "studio.layout.atl",
]; // fixed: ADR 0041 files, the presets of EX-4 and the project's layout of CU-1
/// The extensions of the files a component of a project's own may name.
const FILE_EXTENSIONS: [&str; 14] = [
    "as", "atl", "ats", "glb", "gltf", "jpeg", "jpg", "lua", "ogg", "otf", "png", "qoa", "ttf",
    "wav",
]; // fixed: the documents and the sources the engine's importers and runtimes read
/// The folder of the project's prefabs; a prefab's name is its file's stem.
const PREFABS_DIR: &str = "prefabs"; // fixed: scene-prefabs-and-overrides section 11.2
/// The script extensions the runtime runs from the scripts folder.
const SCRIPT_EXTENSIONS: [&str; 3] = ["as", "ats", "lua"]; // fixed: the languages of ADR 0047

/// The cook rules of the project's document types (see the module documentation).
#[derive(Clone, Copy, Debug, Default)]
pub struct ProjectRules;

fn named(place: impl Into<String>, target: impl Into<String>) -> Named {
    Named {
        place: place.into(),
        target: target.into(),
    }
}

/// `parent.name`, or `name` at the top.
fn child(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        name.to_owned()
    } else {
        format!("{parent}.{name}")
    }
}

/// `saves.atl` when it exists: the save kinds of a project whose settings name none.
fn default_save_kinds(project: &Project, out: &mut Vec<Named>) -> Result<()> {
    if project.exists(&ProjectPath::new(SAVE_KINDS_FILE)?) {
        out.push(named("saves.kinds (default)", SAVE_KINDS_FILE));
    }
    Ok(())
}

/// `input.atl` when it exists and every script under the scripts folder: what the runtime reads
/// when the settings name neither.
fn default_input(project: &Project, out: &mut Vec<Named>) -> Result<()> {
    if project.exists(&ProjectPath::new(INPUT_MAP_FILE)?) {
        out.push(named("input.map (default)", INPUT_MAP_FILE));
    }
    Ok(())
}

fn default_scripts(project: &Project, out: &mut Vec<Named>) -> Result<()> {
    let prefix = format!("{SCRIPTS_DIR}/");
    let mut found = Vec::new();
    for extension in SCRIPT_EXTENSIONS {
        found.extend(
            project
                .list_files(extension)?
                .documents
                .into_iter()
                .filter(|path| path.as_str().starts_with(&prefix)),
        );
    }
    found.sort();
    out.extend(
        found
            .into_iter()
            .map(|path| named(format!("{SCRIPTS_DIR} (folder)"), path.as_str())),
    );
    Ok(())
}

/// The manifest names the entry scene and the settings, or the defaults without settings.
fn manifest_files(project: &Project, path: &ProjectPath) -> Result<Vec<Named>> {
    let manifest = Manifest::parse(path.as_str(), &project.read(path)?)?;
    let mut out = vec![named("entry_scene", manifest.entry_scene)];
    if project.exists(&ProjectPath::new(&manifest.settings)?) {
        out.push(named("settings", manifest.settings));
    } else {
        default_input(project, &mut out)?;
        default_save_kinds(project, &mut out)?;
        default_scripts(project, &mut out)?;
    }
    Ok(out)
}

/// The settings name the input map, the save kinds and the scripts, each or its default, and the sounds to load
/// with the scene.
fn settings_files(project: &Project, path: &ProjectPath) -> Result<Vec<Named>> {
    let file = path.as_str();
    let text = project.read(path)?;
    let mut out = Vec::new();
    match named_file(file, &text)? {
        Some(map) => out.push(named("input.map", map)),
        None => default_input(project, &mut out)?,
    }
    match save_kinds_file_of(file, &text)? {
        Some(kinds) => out.push(named("saves.kinds", kinds)),
        None => default_save_kinds(project, &mut out)?,
    }
    match script_files_of(file, &text)? {
        Some(list) => out.extend(
            list.into_iter()
                .enumerate()
                .map(|(i, script)| named(format!("scripts.files[{i}]"), script)),
        ),
        None => default_scripts(project, &mut out)?,
    }
    for (i, sound) in preload_sounds_of(file, &text)?.into_iter().enumerate() {
        out.push(named(format!("audio.preload[{i}]"), sound));
    }
    let globs = pack_include_of(file, &text)?;
    if !globs.is_empty() {
        let files = project.stamps()?;
        for (i, glob) in globs.iter().enumerate() {
            let place = format!("pack.include[{i}]");
            let before = out.len();
            out.extend(
                files
                    .iter()
                    .filter(|(path, _)| {
                        glob_matches(glob, path.as_str()) && ProjectRules.is_content(path)
                    })
                    .map(|(path, _)| named(place.clone(), path.as_str())),
            );
            if out.len() == before {
                return Err(bad_pack_setting(
                    file,
                    &place,
                    "it matches no file of the project",
                ));
            }
        }
    }
    Ok(out)
}

/// The project files the string literals of the script `path` name: each content file once, in
/// the order of its first literal, never the script itself.
fn script_files(project: &Project, path: &ProjectPath) -> Result<Vec<Named>> {
    let text = project.read(path)?;
    let mut out: Vec<Named> = Vec::new();
    let mut prefabs = None;
    for literal in script_strings(path.as_str(), &text) {
        // A text that is exactly a prefab's name packs that prefab (a script spawns it by name).
        if !literal.text.contains(['/', '.']) {
            let index = match &mut prefabs {
                Some(index) => index,
                None => prefabs.insert(prefab_index(project)?),
            };
            if let Some(file) = index.get(&literal.text) {
                if !out.iter().any(|named| named.target == *file) {
                    out.push(named(format!("line {}", literal.line), file.clone()));
                }
                continue;
            }
        }
        let Ok(target) = ProjectPath::new(&literal.text) else {
            continue;
        };
        if target == *path
            || out.iter().any(|named| named.target == literal.text)
            || !ProjectRules.is_content(&target)
            || !project.exists(&target)
        {
            continue;
        }
        out.push(named(format!("line {}", literal.line), literal.text));
    }
    Ok(out)
}

/// Whether `path` is a script the runtime runs (`.as` or `.lua`).
fn is_script(path: &ProjectPath) -> bool {
    let name = path.as_str().rsplit('/').next().unwrap_or_default();
    name.rsplit_once('.').is_some_and(|(stem, extension)| {
        !stem.is_empty()
            && SCRIPT_EXTENSIONS
                .iter()
                .any(|known| known.eq_ignore_ascii_case(extension))
    })
}

/// Whether the text of a component field the engine does not know names a file: it is a content
/// file of the project, or it is written as one (a folder, a known extension and no space), so a
/// file that is not there is a problem of the export and not a surprise of the game.
fn names_a_file(project: &Project, text: &str) -> bool {
    let Ok(path) = ProjectPath::new(text) else {
        return false;
    };
    let written = text.contains('/')
        && !text.contains(char::is_whitespace)
        && text.rsplit_once('.').is_some_and(|(_, extension)| {
            FILE_EXTENSIONS
                .iter()
                .any(|known| known.eq_ignore_ascii_case(extension))
        });
    ProjectRules.is_content(&path) && (written || project.exists(&path))
}

/// Every file the components under `value` name, in document order. `owner` is the component
/// `value` is in and the path of `value` in it, with `[]` for an item of a list.
fn scene_files(
    project: &Project,
    value: &Value,
    place: &str,
    owner: Option<(&str, &str)>,
    out: &mut Vec<Named>,
) {
    match value {
        Value::Struct(fields) => {
            for (name, field) in fields {
                let here = child(place, name);
                if name.starts_with(|c: char| c.is_ascii_uppercase()) {
                    // A component, which is named as its type.
                    scene_files(project, field, &here, Some((name, "")), out);
                } else if let Some((component, path)) = owner {
                    // The format follows its own `{ ref: .. }` references.
                    if name != "ref" {
                        let path = child(path, name);
                        scene_files(project, field, &here, Some((component, &path)), out);
                    }
                } else {
                    scene_files(project, field, &here, None, out);
                }
            }
        }
        Value::List(items) => {
            let path = owner.map(|(component, path)| (component, format!("{path}[]")));
            let owner = path
                .as_ref()
                .map(|(component, path)| (*component, path.as_str()));
            for (i, item) in items.iter().enumerate() {
                scene_files(project, item, &format!("{place}[{i}]"), owner, out);
            }
        }
        Value::Str(text) if !text.is_empty() && atlas_scene::view_name(text).is_none() => {
            let Some(field) = owner else {
                return;
            };
            let declared =
                SCENE_FILE_FIELDS.contains(&field) || SCENE_LIST_FILE_FIELDS.contains(&field);
            if declared || names_a_file(project, text) {
                out.push(named(place, text.clone()));
            }
        }
        _ => {}
    }
}

/// The prefab documents of the project by name (their file's stem), the first in path order for
/// a name; empty without a `prefabs/` folder, so a project without prefabs lists nothing.
fn prefab_index(project: &Project) -> Result<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    if !project.root().join(PREFABS_DIR).is_dir() {
        return Ok(out);
    }
    let prefix = format!("{PREFABS_DIR}/");
    for path in project.list_documents()?.documents {
        let text = path.as_str();
        if !text.starts_with(&prefix) {
            continue;
        }
        let file = text.rsplit('/').next().unwrap_or_default();
        if let Some(name) = file.strip_suffix(".atl").filter(|n| !n.is_empty()) {
            out.entry(name.to_owned())
                .or_insert_with(|| text.to_owned());
        }
    }
    Ok(out)
}

/// The file of the prefab `name`: `prefabs/<name>.atl` when it is there, else the first of that
/// name under `prefabs/`, else `prefabs/<name>.atl`, which the export then reports missing.
fn prefab_file(
    project: &Project,
    index: &mut Option<BTreeMap<String, String>>,
    name: &str,
) -> Result<String> {
    let direct = format!("{PREFABS_DIR}/{name}.atl");
    if ProjectPath::new(&direct).is_ok_and(|p| project.exists(&p)) {
        return Ok(direct);
    }
    let index = match index {
        Some(index) => index,
        None => index.insert(prefab_index(project)?),
    };
    Ok(index.get(name).cloned().unwrap_or(direct))
}

/// The prefab of every instance of a scene or prefab `value`, and the files the overrides of
/// each name, at `instances[i].overrides[j].<path>` as if they were written in the component.
fn instance_files(project: &Project, value: &Value, out: &mut Vec<Named>) -> Result<()> {
    let Some(Value::List(instances)) = value.field("instances") else {
        return Ok(());
    };
    let mut index = None;
    for (i, instance) in instances.iter().enumerate() {
        let here = format!("instances[{i}]");
        if let Some(Value::Str(name)) = instance.field("prefab") {
            let file = prefab_file(project, &mut index, name)?;
            out.push(named(child(&here, "prefab"), file));
        }
        let Some(Value::List(overrides)) = instance.field("overrides") else {
            continue;
        };
        for (j, item) in overrides.iter().enumerate() {
            let (Some(Value::Str(path)), Some(payload)) = (item.field("path"), item.field("value"))
            else {
                continue;
            };
            let place = format!("{here}.overrides[{j}].{path}");
            let (first, rest) = path.split_once('.').unwrap_or((path, ""));
            let owner = first
                .starts_with(|c: char| c.is_ascii_uppercase())
                .then_some((first, rest));
            if owner.is_some() {
                scene_files(project, payload, &place, owner, out);
            }
        }
    }
    Ok(())
}

/// The `image` of every element under `value` (a list of elements and their children).
fn ui_images(value: &Value, place: &str, out: &mut Vec<Named>) {
    let Value::List(items) = value else {
        return;
    };
    for (i, element) in items.iter().enumerate() {
        let here = format!("{place}[{i}]");
        if let Some(Value::Str(image)) = element.field("image") {
            if atlas_scene::view_name(image).is_none() {
                out.push(named(child(&here, "image"), image.clone()));
            }
        }
        if let Some(children) = element.field("children") {
            ui_images(children, &child(&here, "children"), out);
        }
    }
}

/// A sound asset names the file of each of its clips.
fn sound_files(value: &Value) -> Vec<Named> {
    let Some(Value::List(clips)) = value.field("clips") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (i, clip) in clips.iter().enumerate() {
        if let Some(Value::Str(sound)) = clip.field("sound") {
            out.push(named(format!("clips[{i}].sound"), sound.clone()));
        }
    }
    out
}

/// An interface document names its theme's font and its pictures.
fn ui_files(value: &Value) -> Vec<Named> {
    let mut out = Vec::new();
    if let Some(Value::Str(font)) = value.field("theme").and_then(|theme| theme.field("font")) {
        out.push(named("theme.font", font.clone()));
    }
    if let Some(elements) = value.field("elements") {
        ui_images(elements, "elements", &mut out);
    }
    out
}

impl CookRules for ProjectRules {
    fn document_files(
        &self,
        project: &Project,
        path: &ProjectPath,
        document: &Document,
    ) -> Result<Vec<Named>> {
        match document.header.doc_type.as_str() {
            "project" => manifest_files(project, path),
            "settings" => settings_files(project, path),
            "scene" | "prefab" => {
                let mut out = Vec::new();
                scene_files(project, &document.value, "", None, &mut out);
                instance_files(project, &document.value, &mut out)?;
                Ok(out)
            }
            "sound_asset" => Ok(sound_files(&document.value)),
            "ui" => Ok(ui_files(&document.value)),
            _ => Ok(Vec::new()),
        }
    }

    fn source_files(&self, project: &Project, path: &ProjectPath) -> Result<Vec<Named>> {
        if is_script(path) {
            script_files(project, path)
        } else {
            Ok(Vec::new())
        }
    }

    fn is_content(&self, path: &ProjectPath) -> bool {
        let text = path.as_str();
        !(NOT_CONTENT_DIRS.iter().any(|dir| text.starts_with(dir))
            || NOT_CONTENT_FILES.contains(&text)
            || path.segments().any(|segment| segment.starts_with('.')))
    }
}

#[cfg(test)]
#[path = "cook_prefab_tests.rs"]
mod prefab_tests;

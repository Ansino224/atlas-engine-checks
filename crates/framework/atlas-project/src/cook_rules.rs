//! The files each document type of a project names, for the cook step of an export
//! (build-system design, section 6.2, EX-2): [`ProjectRules`] is the [`CookRules`] of
//! `atlas-assets` for the project's own documents, so [`atlas_assets::reach`] from
//! [`MANIFEST_FILE`](crate::MANIFEST_FILE) finds what the runtime reads.
//!
//! | Document type | Names |
//! |---|---|
//! | `project` | `entry_scene`; `settings` when the file exists, else the defaults below |
//! | `settings` | `input.map`, else `input.atl` when it exists; `scripts.files`, else every `.as` and `.lua` under `scripts/`; `audio.preload` |
//! | `scene` | the path fields of [`SCENE_FILE_FIELDS`] (an empty field names nothing) |
//! | `sound_asset` | the `sound` of every entry of `clips` |
//! | `ui` | `theme.font` and the `image` of every element |
//!
//! The settings are read with the same functions as the runtime's, so a setting the runtime
//! refuses is a problem here too. Files a script opens by a name it builds at run time are not
//! seen (see the module's limitations).

use atlas_assets::{CookRules, Named, Project, ProjectPath};
use atlas_core::Result;
use atlas_format::Document;
use atlas_reflect::Value;

use crate::audio_settings::preload_sounds_of;
use crate::input_map::named_file;
use crate::manifest::Manifest;
use crate::scripts::{script_files_of, SCRIPTS_DIR};
use crate::INPUT_MAP_FILE;

/// The scene components whose fields name project files: the component and the field.
pub const SCENE_FILE_FIELDS: [(&str, &str); 6] = [
    ("Animator", "skeleton"),
    ("Animator", "graph"),
    ("AudioSource", "sound"),
    ("Mesh", "path"),
    ("Mesh", "texture"),
    ("UiScreen", "document"),
]; // fixed: the path fields of the scene components of `atlas-scene`, checked by a test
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
/// The script extensions the runtime runs from the scripts folder.
const SCRIPT_EXTENSIONS: [&str; 2] = ["as", "lua"]; // fixed: the languages of ADR 0047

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
        default_scripts(project, &mut out)?;
    }
    Ok(out)
}

/// The settings name the input map and the scripts, each or its default, and the sounds to load
/// with the scene.
fn settings_files(project: &Project, path: &ProjectPath) -> Result<Vec<Named>> {
    let file = path.as_str();
    let text = project.read(path)?;
    let mut out = Vec::new();
    match named_file(file, &text)? {
        Some(map) => out.push(named("input.map", map)),
        None => default_input(project, &mut out)?,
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
    Ok(out)
}

/// Every path field of a scene component under `value`, in document order.
fn scene_files(value: &Value, place: &str, out: &mut Vec<Named>) {
    match value {
        Value::Struct(fields) => {
            for (name, field) in fields {
                let here = child(place, name);
                for (_, key) in SCENE_FILE_FIELDS.iter().filter(|(c, _)| c == name) {
                    if let Some(Value::Str(text)) = field.field(key) {
                        if !text.is_empty() {
                            out.push(named(child(&here, key), text.clone()));
                        }
                    }
                }
                scene_files(field, &here, out);
            }
        }
        Value::List(items) => {
            for (i, item) in items.iter().enumerate() {
                scene_files(item, &format!("{place}[{i}]"), out);
            }
        }
        _ => {}
    }
}

/// The `image` of every element under `value` (a list of elements and their children).
fn ui_images(value: &Value, place: &str, out: &mut Vec<Named>) {
    let Value::List(items) = value else {
        return;
    };
    for (i, element) in items.iter().enumerate() {
        let here = format!("{place}[{i}]");
        if let Some(Value::Str(image)) = element.field("image") {
            out.push(named(child(&here, "image"), image.clone()));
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
            "scene" => {
                let mut out = Vec::new();
                scene_files(&document.value, "", &mut out);
                Ok(out)
            }
            "sound_asset" => Ok(sound_files(&document.value)),
            "ui" => Ok(ui_files(&document.value)),
            _ => Ok(Vec::new()),
        }
    }

    fn source_files(&self, _project: &Project, _path: &ProjectPath) -> Result<Vec<Named>> {
        Ok(Vec::new())
    }

    fn is_content(&self, path: &ProjectPath) -> bool {
        let text = path.as_str();
        !(NOT_CONTENT_DIRS.iter().any(|dir| text.starts_with(dir))
            || NOT_CONTENT_FILES.contains(&text)
            || path.segments().any(|segment| segment.starts_with('.')))
    }
}

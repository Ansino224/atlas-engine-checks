//! A minimal new project: the manifest, an entry scene, an empty settings document, the Studio
//! settings every new project starts with and an example test.

use std::path::Path;

use atlas_core::{err, AtlasError, Result};
use atlas_format::{to_text, Document};
use atlas_reflect::Value;

use crate::errors::{ALREADY_A_PROJECT, PROJECT_IO};
use crate::manifest::{Manifest, MANIFEST_FILE, MAX_NAME};

const DEFAULT_NAME: &str = "project"; // fixed: the name when the folder name gives no valid one
/// The digits of the random part of an id.
const ID_DIGITS: usize = 16; // fixed: 64 bits, more than chance repeats

/// A project name from a folder name: lowercase letters and digits, other runs become `-`.
pub(crate) fn name_from(folder: &str) -> String {
    let mut name = String::new();
    for c in folder.chars() {
        if c.is_ascii_alphanumeric() {
            name.push(c.to_ascii_lowercase());
        } else if !name.is_empty() && !name.ends_with('-') {
            name.push('-');
        }
    }
    name.truncate(MAX_NAME);
    let name = name.trim_end_matches('-');
    if name.is_empty() {
        DEFAULT_NAME.to_owned()
    } else {
        name.to_owned()
    }
}

/// A new id for the project `name`: the name, so that a person knows its folder, and 64 random bits
/// from the keys the standard library draws from the system's random source.
pub(crate) fn new_project_id(name: &str) -> String {
    use std::hash::{BuildHasher, Hasher, RandomState};
    let mut hasher = RandomState::new().build_hasher();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    hasher.write_u128(now.map_or(0, |d| d.as_nanos()));
    hasher.write_u32(std::process::id());
    let mut start = name.to_owned();
    // A name is ASCII; `floor_char_boundary` makes the cut safe for any text.
    start.truncate(name.floor_char_boundary(MAX_NAME - ID_DIGITS - 1));
    format!("{start}-{:016x}", hasher.finish())
}

fn write(path: &Path, text: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| io(parent, &e))?;
    }
    std::fs::write(path, text).map_err(|e| io(path, &e))
}

fn io(path: &Path, error: &std::io::Error) -> AtlasError {
    err!(
        PROJECT_IO,
        action = "write",
        path = path.display(),
        reason = error
    )
}

/// Creates a minimal project in `dir` (made if missing) and returns its name: the manifest, the
/// entry scene, the settings, the Studio settings ([`STUDIO_CONFIG_FILE`]) and the example test
/// [`EXAMPLE_SCENARIO`]. The manifest is written last, so a failed attempt leaves no project
/// behind.
///
/// # Errors
/// `ATL-PROJECT-0008` if `dir` already holds a manifest, `ATL-PROJECT-0005` on I/O errors.
pub fn create_project(dir: &Path) -> Result<String> {
    create_project_with_id(dir, None)
}

/// [`create_project`] with the `id` of the project; `None` draws a new one. The same id in a
/// folder of the same name gives the same files, so what makes a creation again gives its id.
///
/// # Errors
/// As [`create_project`]; `ATL-PROJECT-0001` for an id the manifest refuses (nothing is written).
pub fn create_project_with_id(dir: &Path, id: Option<&str>) -> Result<String> {
    create_with(dir, id, |_| {
        Ok(Template {
            scene: Some(DEFAULT_SCENE.to_owned()),
            files: vec![(
                EXAMPLE_SCENARIO_FILE.to_owned(),
                EXAMPLE_SCENARIO.to_owned(),
            )],
        })
    })
}

/// Where a new project keeps its example test.
pub const EXAMPLE_SCENARIO_FILE: &str = "tests/example.scenario.atl"; // fixed: the template's test path
/// The example test of a new data project: the scene runs one second and its environment entity
/// stays at the origin (`atlas test` runs it).
pub const EXAMPLE_SCENARIO: &str = include_str!("templates/example.scenario.atl");

/// The entry scene of a new project: a ground, a cube, a light and a camera that sees them, and
/// the default look.
pub(crate) const DEFAULT_SCENE: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_ground1\", name: \"Ground\", transform: { position: [0.0, -0.1, 0.0], rotation: [0.0, 0.0, 0.0, 1.0], scale: [1.0, 1.0, 1.0] },
      Look: { r: 0.4, g: 0.4, b: 0.4, sx: 8.0, sy: 0.2, sz: 8.0, shape: \"cuboid\" } },
    { id: \"ent_cube1\", name: \"Cube\", transform: { position: [0.0, 0.5, 0.0], rotation: [0.0, 0.0, 0.0, 1.0], scale: [1.0, 1.0, 1.0] },
      Look: { r: 0.8, g: 0.8, b: 0.8, sx: 1.0, sy: 1.0, sz: 1.0, shape: \"cuboid\" } },
    { id: \"ent_light1\", name: \"Point Light\", transform: { position: [2.0, 3.0, 1.0], rotation: [0.0, 0.0, 0.0, 1.0], scale: [1.0, 1.0, 1.0] },
      Light: { kind: \"point\", color: [1.0, 1.0, 1.0], intensity: 1000.0, range: 10.0, inner_angle: 30.0, outer_angle: 45.0 } },
    { id: \"ent_camera1\", name: \"Camera\", transform: { position: [4.0, 3.0, 6.0], rotation: [-0.15895, 0.28576, 0.04813, 0.9438], scale: [1.0, 1.0, 1.0] },
      Camera: { priority: 1, fov_y: 60.0, near: 0.1, far: 1000.0, ortho_height: 0.0 } },
    { id: \"ent_environment1\", name: \"Environment\",
      Environment: { sky_zenith: [0.05, 0.2, 0.65], sky_horizon: [0.4, 0.58, 0.85], sky_ground: [0.16, 0.13, 0.1], ambient: 0.4,
        sun_altitude: 60.0, sun_azimuth: 150.0, sun_color: [1.0, 0.95, 0.88], sun_intensity: 1.6,
        exposure: \"sunlight\", exposure_offset: 0.0, tone_curve: \"agx\", fog_start: 30.0, fog_end: 400.0 } },
  ],
}
"; // fixed: the template's scene (the values of `atlas_scene::Environment::default`)

/// Where a project keeps the Studio settings its team shares.
pub const STUDIO_CONFIG_FILE: &str = "studio.config.atl"; // fixed: the project file of the Studio settings
/// The Studio settings of a new project: what the Studio adds goes in the section of its kind
/// (`studio.hierarchy.sections`, hierarchy-organisation 3.3).
const STUDIO_CONFIG: &str = "//! atlas config 1
{ studio: { hierarchy: { sections: true } } }
"; // fixed: the template's Studio settings

/// What a template writes besides the manifest and the settings.
#[derive(Default)]
pub(crate) struct Template {
    /// The entry scene; an empty scene when `None`.
    pub(crate) scene: Option<String>,
    /// Other files, by path relative to the project folder.
    pub(crate) files: Vec<(String, String)>,
}

/// Creates a project in `dir` with the `id` (a new one when `None`) and the files `template` makes
/// from the project name. The manifest is written last.
pub(crate) fn create_with(
    dir: &Path,
    id: Option<&str>,
    template: impl FnOnce(&str) -> Result<Template>,
) -> Result<String> {
    if dir.join(MANIFEST_FILE).exists() {
        return Err(err!(ALREADY_A_PROJECT, path = dir.display()));
    }
    let folder = std::fs::canonicalize(dir)
        .ok()
        .as_deref()
        .unwrap_or(dir)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut manifest = Manifest::new(&name_from(&folder))?;
    manifest.id = Some(id.map_or_else(|| new_project_id(&manifest.name), str::to_owned));
    manifest.validate()?;
    let template = template(&manifest.name)?;
    let empty = |doc_type: &str| to_text(&Document::new(doc_type, 1, Value::Struct(Vec::new())));
    let scene = match template.scene {
        Some(scene) => scene,
        None => empty("scene")?,
    };
    write(&dir.join(&manifest.entry_scene), &scene)?;
    write(&dir.join(&manifest.settings), &empty("settings")?)?;
    write(&dir.join(STUDIO_CONFIG_FILE), STUDIO_CONFIG)?;
    for (path, text) in &template.files {
        write(&dir.join(path), text)?;
    }
    write(&dir.join(MANIFEST_FILE), &manifest.to_text()?)?;
    Ok(manifest.name)
}

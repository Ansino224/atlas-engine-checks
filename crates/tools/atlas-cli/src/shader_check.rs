//! `atlas shader check [project] [--accept]`: every shader of the engine and of a project
//! composed and validated on the processor, with no graphics card, and every error with its file
//! and line.
//!
//! A project's shader is imported by its path: `shaders/post/glow.wgsl` is
//! `project::post::glow`. A `.wgsl` file outside `shaders/` is checked too, and no module can
//! import it. The files are read through `atlas_assets::Project`, which keeps every read inside
//! the project's folder and follows no link. Nothing is written without `--accept`.
//!
//! A module with a `surface` function is the template of a material type (SH-4): it is checked in
//! the shader of every `.material-type.atl` that names it, against the pass and the layout of
//! the type's parameters, and in every variant the `material` documents of the project need
//! (`shader_variants.rs`), under the project's `render.shader.*` settings.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use atlas_assets::{material_of, material_type_of, MaterialDocument, Project, MATERIAL_TYPE};
use atlas_core::{err, AtlasError, Result};
use atlas_project::errors::NO_MANIFEST;
use atlas_project::{Manifest, MANIFEST_FILE};
use atlas_render::{ShaderRules, Surface};
use atlas_shader::{has_surface, validate, Library, MaterialType, Options};

use crate::cli::{failure_lines, refused, Command, Outcome};
use crate::errors::USAGE;
use crate::shader_variants::Checked;
use crate::tasks::Summary;

/// The folder whose shaders other shaders may import.
const SHADERS_DIR: &str = "shaders/"; // fixed: the folder the shader design names
/// The package of a project's modules in an `import`.
const PACKAGE: &str = "project"; // fixed: the package name the shader design gives them
/// The end of the name of a material type's document.
const TYPE_FILE: &str = ".material-type.atl"; // fixed: the name the shader design gives it
/// The build folder of a project with its own crate, which holds files of other packages.
const CARGO_TARGET: &str = "target/"; // fixed: the folder cargo writes

/// Reads the words after `atlas shader`: `check`, an optional folder and `--accept`.
pub(crate) fn parse(rest: &[&str]) -> Result<Command> {
    const USE: &str = "atlas shader check [project] [--accept]"; // fixed: the usage line of the command
    const ACCEPT: &str = "--accept"; // fixed: the flag of the command
    let accept = rest.contains(&ACCEPT);
    let words: Vec<&str> = rest.iter().copied().filter(|w| *w != ACCEPT).collect();
    let folder = match words[..] {
        ["check"] => None,
        ["check", folder] if !folder.starts_with('-') => Some(PathBuf::from(folder)),
        _ => return Err(err!(USAGE, reason = USE)),
    };
    Ok(Command::ShaderCheck { folder, accept })
}

/// Checks the engine's shaders and those of the project in `folder`; without one, those of the
/// project in `cwd` when it holds one. `accept` writes the project's list of accepted variants.
/// Exit code 1 when a shader has an error or is not the accepted one, 2 when `folder` is not a
/// project or cannot be listed.
pub(crate) fn run(cwd: &Path, folder: Option<&Path>, accept: bool) -> Outcome {
    let dir = match folder {
        Some(folder) => Some(cwd.join(folder)),
        // Accepting is for a project: a folder that is none is refused.
        None => Some(cwd.to_path_buf()).filter(|d| accept || d.join(MANIFEST_FILE).is_file()),
    };
    check(dir.as_deref(), accept).unwrap_or_else(|error| refused(&error))
}

/// [`run`] on the project in `dir`.
fn check(dir: Option<&Path>, accept: bool) -> Result<Outcome> {
    let mut shaders = Shaders::default();
    for &(name, file, text) in atlas_render::shader_modules() {
        if atlas_render::is_material_part(name) {
            // Checked whole, as the standard type, below.
            shaders.library.add(name, file, text);
            shaders.count += 1;
        } else {
            shaders.add(name.to_owned(), file, text);
        }
    }
    if let Err(error) = Surface::standard() {
        shaders.fail("standard", &error);
    }
    for (name, file, text) in atlas_ui_host::shader_modules() {
        shaders.add(name.to_owned(), file, &text);
    }
    let engine = shaders.count;
    let mut stdout = match dir {
        Some(dir) => shaders.add_project(dir)?,
        None => Vec::new(),
    };
    let project = shaders.count - engine;
    let types = match shaders.types.len() {
        0 => String::new(),
        1 => " and 1 material type".to_owned(),
        n => format!(" and {n} material types"),
    };
    let (failures, notes) = shaders.check(dir.map(|dir| (dir, accept)));
    stdout.extend(notes);
    stdout.extend(failure_lines(&failures));
    let errors = failures.failures.len();
    let verdict = match errors {
        0 => "all ok".to_owned(),
        1 => "1 error".to_owned(),
        n => format!("{n} errors"),
    };
    stdout.push(format!(
        "atlas shader check: {engine} engine and {project} project shaders{types}, {verdict}"
    ));
    Ok(Outcome {
        code: u8::from(errors > 0),
        stdout,
        stderr: Vec::new(),
    })
}

/// The shaders to check and the errors found so far.
#[derive(Default)]
struct Shaders {
    library: Library,
    /// The name in the library and the file of each shader that was read.
    roots: Vec<(String, String)>,
    /// The modules of the project: name, file and text.
    modules: Vec<(String, String, String)>,
    types: Vec<MaterialType>,
    /// The materials of the project, each with its file.
    materials: Vec<(String, MaterialDocument)>,
    /// What the project's settings say of its shaders.
    rules: ShaderRules,
    /// The shaders found, those that could not be read included.
    count: usize,
    failures: Summary,
    /// The messages recorded: a module with an error gives the same one to every shader that
    /// imports it.
    seen: BTreeSet<String>,
}

impl Shaders {
    fn add(&mut self, name: String, file: &str, text: &str) {
        self.library.add(&name, file, text);
        self.roots.push((name, file.to_owned()));
        self.count += 1;
    }

    /// Adds the `.wgsl` files of the project in `dir`; returns a line for each link left out.
    fn add_project(&mut self, dir: &Path) -> Result<Vec<String>> {
        let manifest = dir.join(MANIFEST_FILE);
        if !manifest.is_file() {
            return Err(err!(NO_MANIFEST, path = manifest.display()));
        }
        let project = Project::open(dir)?;
        let settings = project
            .read(&atlas_assets::ProjectPath::new(MANIFEST_FILE)?)
            .and_then(|text| Manifest::parse(MANIFEST_FILE, &text))
            .and_then(|manifest| atlas_project::render_settings(dir, &manifest));
        match settings {
            Ok(settings) => self.rules = atlas_runtime::project_shader_rules(&settings),
            Err(error) => self.fail(MANIFEST_FILE, &error),
        }
        let native = crate::native::is_native(dir);
        let listing = project.list_files("wgsl")?;
        for path in &listing.documents {
            let file = path.as_str();
            if native && file.starts_with(CARGO_TARGET) {
                continue;
            }
            match project.read(path) {
                Ok(text) => {
                    let name = module_name(file);
                    if has_surface(&text) {
                        self.count += 1;
                    } else {
                        self.add(name.clone(), file, &text);
                    }
                    self.modules.push((name, file.to_owned(), text));
                }
                Err(error) => {
                    self.count += 1;
                    self.fail(file, &error);
                }
            }
        }
        let material = format!("//! atlas {MATERIAL_TYPE} ");
        for path in &project.list_files("atl")?.documents {
            let file = path.as_str();
            if native && file.starts_with(CARGO_TARGET) {
                continue;
            }
            let read = project.read(path);
            if !file.ends_with(TYPE_FILE) {
                let text = read.ok().filter(|text| text.starts_with(&material));
                match text.map(|text| material_of(file, &text)) {
                    Some(Ok(material)) => self.materials.push((file.to_owned(), material)),
                    Some(Err(error)) => self.fail(file, &error),
                    None => {}
                }
                continue;
            }
            match read.and_then(|text| material_type_of(file, &text)) {
                Ok(ty) => self.types.push(ty),
                Err(error) => self.fail(file, &error),
            }
        }
        let skipped = listing.skipped.iter();
        Ok(skipped
            .map(|s| format!("note: {}: {}", s.path, s.reason))
            .collect())
    }

    /// Records `error` under the file it names, or under `file`, the shader that was checked.
    fn fail(&mut self, file: &str, error: &AtlasError) {
        if self.seen.insert(error.to_string()) {
            let at = error.to_diagnostic().location.map(|at| at.file);
            self.failures
                .fail_with(at.as_deref().unwrap_or(file), error);
        }
    }

    /// Composes and validates every shader, each as the root of its own program, and every
    /// material type with its template in every variant the materials need; a template that no
    /// type names is in the notes. `project` is the folder and whether its variants are accepted.
    fn check(mut self, project: Option<(&Path, bool)>) -> (Summary, Vec<String>) {
        for (name, file) in std::mem::take(&mut self.roots) {
            let checked = self
                .library
                .compose(&name, &Options::new())
                .and_then(|composed| validate(&composed));
            if let Err(error) = checked {
                self.fail(&file, &error);
            }
        }
        let types = std::mem::take(&mut self.types);
        let is_unused = |name: &str| !types.iter().any(|ty| ty.template() == name);
        let mut notes: Vec<String> = self
            .modules
            .iter()
            .filter(|(name, _, text)| has_surface(text) && is_unused(name))
            .map(|(_, file, _)| format!("note: {file}: not checked, no material type names it"))
            .collect();
        let mut checked = Checked::default();
        for ty in types {
            checked.add(ty, &self.materials, &self.modules, &self.rules);
        }
        if let Some((dir, accept)) = project {
            // Nothing is accepted while a shader has an error.
            checked.hold(dir, accept && self.seen.is_empty());
        }
        notes.append(&mut checked.lines);
        for (file, error) in checked.errors {
            self.fail(&file, &error);
        }
        (self.failures, notes)
    }
}

/// The name a module of the project is imported by; the path itself, which no `import` can
/// write, for a file outside [`SHADERS_DIR`].
fn module_name(file: &str) -> String {
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    match stem.strip_prefix(SHADERS_DIR) {
        Some(inner) => format!("{PACKAGE}::{}", inner.replace('/', "::")),
        None => file.to_owned(),
    }
}

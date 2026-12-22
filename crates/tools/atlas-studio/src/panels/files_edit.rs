//! What the Files panel does to files: a rename, refused when something names the file (a
//! dangling reference is worse than no rename; QL-9 will fix the references instead), a new
//! folder, a copy, and a delete to the Recycle Bin (FB-2) after one confirmation that names the
//! documents still naming the files.

use std::path::{Path, PathBuf};

use atlas_assets::ProjectPath;
use atlas_core::{err, Result};
use atlas_format::{parse, Limits};
use atlas_project::errors::PROJECT_IO;
use atlas_reflect::Value;

use super::list::extension;
use crate::errors::RENAME_REFUSED;
use crate::panel::Shared;

/// The files the engine reads by their fixed name.
const FIXED: [&str; 6] = [
    "project.atl",
    "settings.atl",
    "input.atl",
    "export.atl",
    "studio.config.atl",
    "scripts",
]; // fixed: the default names of atlas-project and the Studio
/// The extensions of text files that may name another file.
const TEXTS: [&str; 10] = [
    "atl", "as", "lua", "gltf", "obj", "mtl", "rs", "json", "toml", "txt",
]; // fixed: the documents, scripts and text models of a project
/// The largest file read for references.
const MOST: u64 = 16 << 20; // fixed: a document is far smaller; a larger file is data
/// The referrers a refusal names.
const NAMED: usize = 3; // fixed: enough to find them, a line long
/// The folder a new folder starts as.
const NEW: &str = "folder"; // fixed: a name the person types over
/// The tries for a free new folder name.
const TRIES: u32 = 1000; // fixed: bounds the search

/// Whether the panel offers to rename `path`.
#[must_use]
pub fn is_renamable(path: &str) -> bool {
    !FIXED.contains(&path)
}

/// The folder of a project path, with its slash (empty at the root).
fn folder_of(path: &str) -> &str {
    path.rfind('/').map_or("", |i| &path[..=i])
}

/// Whether `value` names `path` (or a part of it, `model.glb#Walk`) or a file under it.
fn names(value: &Value, path: &str) -> bool {
    match value {
        Value::Str(s) => s
            .strip_prefix(path)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(['#', '/'])),
        Value::List(items) => items.iter().any(|v| names(v, path)),
        Value::Struct(fields) => fields.iter().any(|(_, v)| names(v, path)),
        _ => false,
    }
}

/// Whether the text of the file `at` names `path`: a value of a document, else the path, or its
/// name beside a file of the same folder, written in it.
fn text_names(at: &str, text: &str, path: &str) -> bool {
    if extension(at) == "atl" {
        let limits = Limits::project();
        if let Ok(document) = parse(at, text, &limits) {
            return names(&document.value, path);
        }
    }
    let name = path.rsplit('/').next().unwrap_or(path);
    let beside = path.strip_prefix(folder_of(at)).unwrap_or(path);
    text.contains(path)
        || text.contains(beside)
        || (folder_of(at) == folder_of(path) && text.contains(name))
}

/// Who names `path` (a file or a folder) among the project's files, as the session holds the
/// open ones.
fn referrers(shared: &Shared, root: &Path, path: &str) -> Vec<String> {
    let under = format!("{path}/");
    let inside = |p: &str| p == path || p.starts_with(&under);
    let files = shared
        .live
        .as_ref()
        .map_or(&[][..], |l| l.listing().paths());
    let open = shared.project.as_ref().and_then(|p| p.scene());
    let mut out = Vec::new();
    for file in files.iter().filter(|f| !inside(f)) {
        if !TEXTS.contains(&extension(file)) {
            continue;
        }
        let full = root.join(file);
        let held = open
            .filter(|s| s.path() == file)
            .map(|s| s.text().to_owned());
        let text = match held {
            Some(text) => text,
            None if std::fs::metadata(&full).is_ok_and(|m| m.len() <= MOST) => {
                let bytes = std::fs::read(&full).unwrap_or_default();
                String::from_utf8_lossy(&bytes).into_owned()
            }
            None => continue,
        };
        if text_names(file, &text, path) {
            out.push(file.clone());
        }
    }
    out
}

fn io(action: &str, path: &str, reason: impl std::fmt::Display) -> atlas_core::AtlasError {
    err!(PROJECT_IO, action = action, path = path, reason = reason)
}

/// Renames the file or folder at `path` to `name` in its folder; the new path.
///
/// # Errors
/// `ATL-STUDIO-0014` when something names it (with who), the session holds it open, the name is
/// taken or is no name; `ATL-ASSET-0003` for a name that is no project path, `ATL-PROJECT-0005`
/// when the system refuses.
pub fn rename(shared: &Shared, path: &str, name: &str) -> Result<String> {
    let refuse = |reason: String| err!(RENAME_REFUSED, path = path, reason = reason);
    let to = format!("{}{name}", folder_of(path));
    if to == path {
        return Ok(to);
    }
    let Some(project) = shared.project.as_ref() else {
        return Err(refuse("no project is open".to_owned()));
    };
    let Some(root) = project.root() else {
        return Err(refuse("no project is open".to_owned()));
    };
    if name.contains('/') {
        return Err(refuse("a name has no `/`".to_owned()));
    }
    ProjectPath::new(&to)?;
    if !is_renamable(path) {
        return Err(refuse("the engine reads it by this name".to_owned()));
    }
    let under = format!("{path}/");
    let held = project
        .scene()
        .is_some_and(|s| s.path() == path || s.path().starts_with(&under));
    if held {
        return Err(refuse("it is the open scene".to_owned()));
    }
    let same_file = to.to_lowercase() == path.to_lowercase();
    if !same_file && root.join(&to).exists() {
        return Err(refuse(format!("`{to}` exists already")));
    }
    let who = referrers(shared, root, path);
    if !who.is_empty() {
        let more = who.len().saturating_sub(NAMED);
        let mut list = who[..who.len().min(NAMED)].join(", ");
        if more > 0 {
            list = format!("{list} and {more} more");
        }
        return Err(refuse(format!("it is named by {list}")));
    }
    std::fs::rename(root.join(path), root.join(&to)).map_err(|e| io("rename", path, e))?;
    Ok(to)
}

/// Where the files Delete removes go: the Recycle Bin of the system, or a test double (no test
/// reaches the person's own bin).
pub trait RecycleBin: Send {
    /// Moves every path (files and folders, absolute) to the bin in one call.
    ///
    /// # Errors
    /// A coded error naming the path that did not go; what went stays in the bin.
    fn recycle(&mut self, paths: &[PathBuf]) -> Result<()>;
}

/// The Recycle Bin of the system, through `atlas-platform-glue` (ADR 0040): undo kept, no shell
/// dialog, and a file on a drive whose bin would not keep it is refused, never deleted for good.
#[derive(Debug, Default)]
pub struct SystemBin;

impl RecycleBin for SystemBin {
    fn recycle(&mut self, paths: &[PathBuf]) -> Result<()> {
        atlas_platform_glue::recycle(paths)
            .map(|_| ())
            .map_err(|e| {
                let at = paths.first().map(|p| p.display().to_string());
                io(
                    "move to the Recycle Bin",
                    &at.unwrap_or_default(),
                    format!("{e:?}"),
                )
            })
    }
}

/// Whether the panel offers to delete `path`: not a file the engine reads by name, and not the
/// open scene or a folder that holds it.
#[must_use]
pub fn is_deletable(shared: &Shared, path: &str) -> bool {
    let under = format!("{path}/");
    let open = shared.project.as_ref().and_then(|p| p.scene());
    is_renamable(path) && !open.is_some_and(|s| s.path() == path || s.path().starts_with(&under))
}

/// The paths a delete of `selected` takes: the deletable ones, none under another of them (a
/// folder takes what it holds), in the order given.
#[must_use]
pub fn to_delete(shared: &Shared, selected: &[String]) -> Vec<String> {
    let inside = |p: &str, q: &String| p.starts_with(&format!("{q}/"));
    selected
        .iter()
        .filter(|p| is_deletable(shared, p))
        .filter(|p| !selected.iter().any(|q| inside(p, q)))
        .cloned()
        .collect()
}

/// The documents outside `paths` that name one of them (the dialog of a delete lists them).
#[must_use]
pub fn referrers_of(shared: &Shared, paths: &[String]) -> Vec<String> {
    let Some(root) = shared
        .project
        .as_ref()
        .and_then(crate::project::Project::root)
    else {
        return Vec::new();
    };
    let gone = |f: &str| {
        paths
            .iter()
            .any(|p| f == p || f.starts_with(&format!("{p}/")))
    };
    let mut out: Vec<String> = Vec::new();
    for path in paths {
        for who in referrers(shared, root, path) {
            if !gone(&who) && !out.contains(&who) {
                out.push(who);
            }
        }
    }
    out
}

/// Moves `paths` (project paths) to the bin of `shared`.
///
/// # Errors
/// `ATL-PROJECT-0005` when no bin is there, no project is open, or the bin refuses.
pub fn delete(shared: &mut Shared, paths: &[String]) -> Result<()> {
    let first = paths.first().map_or("", String::as_str);
    let root = shared
        .project
        .as_ref()
        .and_then(crate::project::Project::root)
        .ok_or_else(|| io("delete", first, "no project is open"))?;
    let full: Vec<PathBuf> = paths.iter().map(|p| root.join(p)).collect();
    let bin = shared
        .bin
        .as_mut()
        .ok_or_else(|| io("delete", first, "this system has no Recycle Bin"))?;
    bin.recycle(&full)
}

/// Copies the file at `path` beside it as `<name> copy.<ext>` (then `copy 2`, ...); its path.
///
/// # Errors
/// `ATL-PROJECT-0005` for a folder, no project, no free name or when the system refuses.
pub fn duplicate(shared: &Shared, path: &str) -> Result<String> {
    let root = shared
        .project
        .as_ref()
        .and_then(crate::project::Project::root)
        .ok_or_else(|| io("duplicate", path, "no project is open"))?;
    if root.join(path).is_dir() {
        return Err(io("duplicate", path, "a folder is not copied"));
    }
    let name = path.rsplit('/').next().unwrap_or(path);
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    for n in 1..TRIES {
        let made = match n {
            1 => format!("{}{stem} copy{ext}", folder_of(path)),
            n => format!("{}{stem} copy {n}{ext}", folder_of(path)),
        };
        let target = root.join(&made);
        if target.exists() {
            continue;
        }
        let copy = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
            .and_then(|mut out| {
                let mut from = std::fs::File::open(root.join(path))?;
                std::io::copy(&mut from, &mut out).map(|_| ())
            });
        return match copy {
            Ok(()) => Ok(made),
            Err(e) => {
                drop(std::fs::remove_file(&target));
                Err(io("duplicate", path, e))
            }
        };
    }
    Err(io("duplicate", path, "no free name"))
}

/// Makes a folder beside the file at `path`, or in it when it is a folder; its path.
///
/// # Errors
/// `ATL-PROJECT-0005` when the system refuses.
pub fn new_folder(shared: &Shared, path: &str, folder: bool) -> Result<String> {
    let parent = if folder {
        format!("{path}/")
    } else {
        folder_of(path).to_owned()
    };
    let root = shared
        .project
        .as_ref()
        .and_then(crate::project::Project::root)
        .ok_or_else(|| io("make a folder in", &parent, "no project is open"))?;
    for n in 1..TRIES {
        let made = match n {
            1 => format!("{parent}{NEW}"),
            n => format!("{parent}{NEW}-{n}"),
        };
        match std::fs::create_dir(root.join(&made)) {
            Ok(()) => return Ok(made),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(io("make", &made, e)),
        }
    }
    Err(io("make a folder in", &parent, "no free name"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_document_names_a_file_by_its_whole_path_or_a_part_of_it() {
        let doc = |v: &str| format!("//! atlas scene 1\n{{ a: [ {{ b: \"{v}\" }} ] }}\n");
        let at = "scenes/main.atl";
        let path = "models/box.gltf";
        assert!(text_names(at, &doc("models/box.gltf"), path));
        assert!(text_names(at, &doc("models/box.gltf#Walk"), path));
        assert!(text_names(at, &doc("models/box.gltf"), "models"));
        assert!(!text_names(at, &doc("models/box.gltf2"), path));
        assert!(!text_names(at, &doc("old/models/box.gltf"), path));
        assert!(!text_names(at, &doc("modelship"), "models"));
        // A script names it in its text, a text model by the name beside it.
        assert!(text_names(
            "scripts/a.as",
            "load(\"models/box.gltf\")",
            path
        ));
        assert!(text_names(
            "models/a.gltf",
            "\"uri\": \"box.bin\"",
            "models/box.bin"
        ));
        assert!(text_names(
            "models/a.gltf",
            "\"uri\": \"art/x.png\"",
            "models/art/x.png"
        ));
        assert!(!text_names(
            "other/a.gltf",
            "\"uri\": \"box.bin\"",
            "models/box.bin"
        ));
        // A document that does not read is searched as a text.
        assert!(text_names(at, "broken models/box.gltf", path));
    }
}

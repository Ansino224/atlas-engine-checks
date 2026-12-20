//! What the Files panel does to files: a rename, refused when something names the file (a
//! dangling reference is worse than no rename; QL-9 will fix the references instead), and a new
//! folder.

use std::path::Path;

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

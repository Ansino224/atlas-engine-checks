//! The scripts of a project (ADR 0041 level (b), ADR 0047 decision 2 and its amendment of
//! 2026-11-28): the `.as` and `.lua` files listed in the settings under `scripts.files`, in that
//! order, or, with no list, every `.as` and `.lua` file under the folder [`SCRIPTS_DIR`], in path
//! order. [`script_files`] gives the `.as` ones, [`lua_files`] the `.lua` ones.
//!
//! ```text
//! //! atlas settings 1
//! { scripts: { files: ["scripts/mover.as", "scripts/spin.lua"] } }
//! ```

use std::path::Path;

use atlas_core::{err, AtlasError, Result};

use atlas_reflect::Value;

use crate::errors::{BAD_SCRIPT_SETTING, PROJECT_IO};
use crate::manifest::Manifest;
use crate::settings::{parse_settings, read_settings};

/// The folder whose `.as` and `.lua` files a project runs when its settings list none.
pub const SCRIPTS_DIR: &str = "scripts"; // fixed: the folder name the design gives scripts
/// The section of the settings that lists the scripts.
const SECTION: &str = "scripts"; // fixed: the settings key prefix of the scripts
/// The key of the list, under [`SECTION`].
const FILES: &str = "files"; // fixed: the settings key of the script list
/// The extension of a script in the own language.
const AS: &str = ".as"; // fixed: the AngelScript file extension
/// The extension of a Lua file.
const LUA: &str = ".lua"; // fixed: the Lua file extension
/// The longest script path.
const MAX_PATH: usize = 256; // fixed: the longest project path, as the manifest's

/// Whether `path` names a script of the language with extension `extension`: it ends with it
/// and has a name before it.
fn is_script(path: &str, extension: &str) -> bool {
    path.len() > extension.len() && path.ends_with(extension)
}

/// Whether `path` is a relative path to a `.as` or `.lua` file inside the project: `/` between
/// segments, no empty, `.` or `..` segment, letters, digits, `_`, `-` and `.` only.
fn valid_script_path(path: &str) -> bool {
    path.len() <= MAX_PATH
        && (is_script(path, AS) || is_script(path, LUA))
        && path.split('/').all(|segment| {
            !segment.is_empty()
                && segment != "."
                && segment != ".."
                && segment
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        })
}

/// The script list of the settings text `text` (read from `file`): `Some` with the paths of
/// `scripts.files` in their order, `None` when the settings do not list scripts.
///
/// # Errors
/// The parse error of the settings document; `ATL-PROJECT-0026` naming the key when `scripts`
/// is not a struct, has a key other than `files`, or `scripts.files` is not a list of distinct
/// relative paths to `.as` or `.lua` files.
pub fn script_files_of(file: &str, text: &str) -> Result<Option<Vec<String>>> {
    let bad = |key: &str, reason: &str| -> AtlasError {
        err!(BAD_SCRIPT_SETTING, key = key, file = file, reason = reason)
    };
    let document = parse_settings(file, text)?;
    let Some(section) = document.value.field(SECTION) else {
        return Ok(None);
    };
    let Value::Struct(keys) = section else {
        return Err(bad(SECTION, "it must be a struct of settings"));
    };
    if let Some((key, _)) = keys.iter().find(|(k, _)| k != FILES) {
        return Err(bad(
            &format!("{SECTION}.{key}"),
            "it is an unknown key; the scripts section has only files",
        ));
    }
    let key = format!("{SECTION}.{FILES}");
    let Some(list) = section.field(FILES) else {
        return Ok(None);
    };
    let Value::List(items) = list else {
        return Err(bad(&key, "it must be a list of paths to .as or .lua files"));
    };
    let mut paths: Vec<String> = Vec::with_capacity(items.len());
    for item in items {
        let Value::Str(path) = item else {
            return Err(bad(&key, "each entry must be a path in quotes"));
        };
        if !valid_script_path(path) {
            return Err(bad(
                &key,
                &format!(
                    "`{path}` is not a relative path to a .as or .lua file inside the project"
                ),
            ));
        }
        if paths.contains(path) {
            return Err(bad(&key, &format!("`{path}` is listed twice")));
        }
        paths.push(path.clone());
    }
    Ok(Some(paths))
}

/// Adds the files ending with `extension` under `dir` (named `relative` from the project) to
/// `out`.
fn collect(dir: &Path, relative: &str, extension: &str, out: &mut Vec<String>) -> Result<()> {
    let io = |e: std::io::Error| {
        err!(
            PROJECT_IO,
            action = "read",
            path = dir.display(),
            reason = e
        )
    };
    for entry in std::fs::read_dir(dir).map_err(io)? {
        let entry = entry.map_err(io)?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = format!("{relative}/{name}");
        let kind = entry.file_type().map_err(io)?;
        if kind.is_dir() {
            collect(&entry.path(), &path, extension, out)?;
        } else if kind.is_file() && is_script(&name, extension) {
            out.push(path);
        }
    }
    Ok(())
}

/// The scripts ending with `extension` of the project in `dir`: those of the settings' list, in
/// its order, or those under [`SCRIPTS_DIR`] in path order.
fn files_with(dir: &Path, manifest: &Manifest, extension: &str) -> Result<Vec<String>> {
    if let Some(text) = read_settings(dir, manifest)? {
        if let Some(listed) = script_files_of(&manifest.settings, &text)? {
            return Ok(listed
                .into_iter()
                .filter(|p| is_script(p, extension))
                .collect());
        }
    }
    let folder = dir.join(SCRIPTS_DIR);
    if !folder.is_dir() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    collect(&folder, SCRIPTS_DIR, extension, &mut out)?;
    out.sort();
    Ok(out)
}

/// The `.as` scripts of the project in `dir`: the `.as` entries of the settings' list, or
/// the `.as` files under [`SCRIPTS_DIR`] in path order (none when the folder does not exist).
/// Paths are relative to `dir`, with `/`.
///
/// # Errors
/// `ATL-PROJECT-0005` when the settings or a folder under [`SCRIPTS_DIR`] cannot be read; the
/// errors of [`script_files_of`].
pub fn script_files(dir: &Path, manifest: &Manifest) -> Result<Vec<String>> {
    files_with(dir, manifest, AS)
}

/// The Lua scripts of the project in `dir`: the `.lua` entries of the settings' list, or the
/// `.lua` files under [`SCRIPTS_DIR`] in path order (none when the folder does not exist).
/// Paths are relative to `dir`, with `/`.
///
/// # Errors
/// As [`script_files`].
pub fn lua_files(dir: &Path, manifest: &Manifest) -> Result<Vec<String>> {
    files_with(dir, manifest, LUA)
}

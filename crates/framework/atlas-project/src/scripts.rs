//! The scripts of a project (ADR 0041 level (b), ADR 0047 decision 2 and its amendment of
//! 2026-11-28): the `.as`, `.ats` and `.lua` files listed in the settings under `scripts.files`, in
//! that order, or, with no list, every such file under the folder [`SCRIPTS_DIR`], in path order.
//! [`script_files`] gives the `.as` ones, [`ats_files`] the `.ats` ones, [`lua_files`] the `.lua`
//! ones.
//!
//! A `.as` or `.ats` file is a module named by its path without the extension, so two files with
//! one such path are refused ([`one_file_each_module`]).
//!
//! ```text
//! //! atlas settings 1
//! { scripts: { files: ["scripts/mover.ats", "scripts/spin.lua"] } }
//! ```

use std::collections::BTreeMap;
use std::path::Path;

use atlas_core::{err, AtlasError, Result};

use atlas_reflect::Value;

use crate::errors::{
    BAD_SCRIPT_NAME, BAD_SCRIPT_SETTING, PROJECT_IO, SCRIPT_NAME_TAKEN, TWO_FILES_ONE_MODULE,
    TWO_SCRIPTS_ONE_NAME,
};
use crate::manifest::Manifest;
use crate::settings::{parse_settings, read_settings};

/// The folder whose `.as`, `.ats` and `.lua` files a project runs when its settings list none.
pub const SCRIPTS_DIR: &str = "scripts"; // fixed: the folder name the design gives scripts
/// The section of the settings that lists the scripts.
const SECTION: &str = "scripts"; // fixed: the settings key prefix of the scripts
/// The key of the list, under [`SECTION`].
const FILES: &str = "files"; // fixed: the settings key of the script list
/// The extension of a script in the own language.
const AS: &str = ".as"; // fixed: the AngelScript file extension
/// The extension of a script in `AtlasScript`.
const ATS: &str = ".ats"; // fixed: the AtlasScript file extension
/// The extension of a Lua file.
const LUA: &str = ".lua"; // fixed: the Lua file extension
/// The longest script path.
const MAX_PATH: usize = 256; // fixed: the longest project path, as the manifest's

/// The fields of an entity of a scene that are no component.
const NOT_COMPONENTS: [&str; 3] = ["id", "name", "transform"]; // fixed: the scene format

/// Whether `path` names a script of the language with extension `extension`: it ends with it
/// and has a name before it.
fn is_script(path: &str, extension: &str) -> bool {
    path.len() > extension.len() && path.ends_with(extension)
}

/// Whether `path` is a relative path to a `.as`, `.ats` or `.lua` file inside the project: `/` between
/// segments, no empty, `.` or `..` segment, letters, digits, `_`, `-` and `.` only.
fn valid_script_path(path: &str) -> bool {
    path.len() <= MAX_PATH
        && [AS, ATS, LUA].iter().any(|e| is_script(path, e))
        && path.split('/').all(|segment| {
            !segment.is_empty()
                && segment != "."
                && segment != ".."
                && segment
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        })
}

/// The module path of the script `path`, the path without its extension; `None` for a file that is
/// no module of another (a `.lua` file and what is no script).
fn module(path: &str) -> Option<&str> {
    let found = [AS, ATS].iter().find(|e| is_script(path, e))?;
    path.strip_suffix(found)
}

/// Two files of `paths` with one module path, the first found: `use` could not say which one.
fn same_module(paths: &[String]) -> Option<(&str, &str)> {
    let mut seen: BTreeMap<&str, &str> = BTreeMap::new();
    paths.iter().find_map(|path| {
        let first = seen.insert(module(path)?, path)?;
        (first != path).then_some((first, path.as_str()))
    })
}

/// Checks that no two files of `paths` are one module: `scripts/mover.as` and `scripts/mover.ats`
/// have one name for the files that use them, and one of them is left over from a change of
/// language. A `.lua` file is no module and never counts.
///
/// # Errors
/// `ATL-PROJECT-0056` naming both files.
pub fn one_file_each_module(paths: &[String]) -> Result<()> {
    match same_module(paths) {
        None => Ok(()),
        Some((first, second)) => Err(err!(
            TWO_FILES_ONE_MODULE,
            first = first,
            second = second,
            module = module(first).unwrap_or(first)
        )),
    }
}

/// The name of the component that the behaviour script `path` is: its file without the folders and
/// the extension.
#[must_use]
pub fn behaviour_name(path: &str) -> &str {
    let file = path.rsplit('/').next().unwrap_or(path);
    file.rsplit_once('.').map_or(file, |(name, _)| name)
}

fn is_identifier(name: &str) -> bool {
    !name.starts_with(|c: char| c.is_ascii_digit())
        && !name.is_empty()
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// Checks the names of the scripts that are components, `behaviours`, each a file and the name of
/// its component: a script and a component share one namespace. `scripts` are all the scripts of the
/// project, whatever their language, and `components` the names of its other components. Scripts that
/// are systems may share a name.
///
/// A script is named by its file ([`behaviour_name`]), but an `.ats` file declares the names of its
/// components, so its own name is nobody's.
///
/// # Errors
/// `ATL-PROJECT-0059` for a file whose name no component can have; `ATL-PROJECT-0058` for the name of
/// a component; `ATL-PROJECT-0057` for the name of another script, naming both files.
pub fn check_behaviour_names(
    behaviours: &[(&str, &str)],
    scripts: &[&str],
    components: &[&str],
) -> Result<()> {
    let mut each = behaviours.iter();
    each.try_for_each(|one| check_behaviour_name(*one, behaviours, scripts, components))
}

/// [`check_behaviour_names`] for one of `behaviours`, the component `name` of `file`.
///
/// # Errors
/// As [`check_behaviour_names`].
pub fn check_behaviour_name(
    (file, name): (&str, &str),
    behaviours: &[(&str, &str)],
    scripts: &[&str],
    components: &[&str],
) -> Result<()> {
    if !is_identifier(name) {
        return Err(err!(BAD_SCRIPT_NAME, file = file, name = name));
    }
    let by = if NOT_COMPONENTS.contains(&name) {
        Some("a field every entity has")
    } else {
        components.contains(&name).then_some("a component")
    };
    if let Some(by) = by {
        return Err(err!(SCRIPT_NAME_TAKEN, file = file, name = name, by = by));
    }
    let others = scripts.iter().filter(|script| !is_script(script, ATS));
    let others = others.map(|script| (*script, behaviour_name(script)));
    let mut others = others.chain(behaviours.iter().copied());
    if let Some((other, _)) = others.find(|(script, of)| *script != file && *of == name) {
        return Err(err!(
            TWO_SCRIPTS_ONE_NAME,
            first = file.min(other),
            second = file.max(other),
            name = name
        ));
    }
    Ok(())
}

/// The script list of the settings text `text` (read from `file`): `Some` with the paths of
/// `scripts.files` in their order, `None` when the settings do not list scripts.
///
/// # Errors
/// The parse error of the settings document; `ATL-PROJECT-0026` naming the key when `scripts`
/// is not a struct, has a key other than `files`, or `scripts.files` is not a list of distinct
/// relative paths to `.as`, `.ats` or `.lua` files, or two of them are one module.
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
        return Err(bad(
            &key,
            "it must be a list of paths to .as, .ats or .lua files",
        ));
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
                    "`{path}` is not a relative path to a .as, .ats or .lua file inside the project"
                ),
            ));
        }
        if paths.contains(path) {
            return Err(bad(&key, &format!("`{path}` is listed twice")));
        }
        paths.push(path.clone());
    }
    if let Some((first, second)) = same_module(&paths) {
        let reason = format!("`{first}` and `{second}` are one module, so keep one of them");
        return Err(bad(&key, &reason));
    }
    Ok(Some(paths))
}

/// Adds the files under `dir` (named `relative` from the project) to
/// `out`.
fn collect(dir: &Path, relative: &str, out: &mut Vec<String>) -> Result<()> {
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
            collect(&entry.path(), &path, out)?;
        } else if kind.is_file() {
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
    collect(&folder, SCRIPTS_DIR, &mut out)?;
    out.sort();
    one_file_each_module(&out)?;
    out.retain(|p| is_script(p, extension));
    Ok(out)
}

/// The `.as` scripts of the project in `dir`: the `.as` entries of the settings' list, or
/// the `.as` files under [`SCRIPTS_DIR`] in path order (none when the folder does not exist).
/// Paths are relative to `dir`, with `/`.
///
/// # Errors
/// `ATL-PROJECT-0005` when the settings or a folder under [`SCRIPTS_DIR`] cannot be read; the
/// errors of [`script_files_of`] and [`one_file_each_module`].
pub fn script_files(dir: &Path, manifest: &Manifest) -> Result<Vec<String>> {
    files_with(dir, manifest, AS)
}

/// The `AtlasScript` files of the project in `dir`: the `.ats` entries of the settings' list, or the
/// `.ats` files under [`SCRIPTS_DIR`] in path order (none when the folder does not exist).
/// Paths are relative to `dir`, with `/`.
///
/// # Errors
/// As [`script_files`].
pub fn ats_files(dir: &Path, manifest: &Manifest) -> Result<Vec<String>> {
    files_with(dir, manifest, ATS)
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

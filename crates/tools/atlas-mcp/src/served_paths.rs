//! The paths an MCP client gives a project command, held to the served folder: `project.open`
//! opens only that folder, and what a client writes (the new project of `project.create`, the
//! export of `project.export`) goes only below it. `..` is resolved first, then the deepest folder
//! that exists is resolved by the platform (symbolic links, junctions, letter case, the drive
//! prefix), so a link inside the served folder cannot lead a write out of it.
//! Design: mcp-headless-and-editor section 5.2.

use std::path::{Component, Path, PathBuf};

use atlas_core::{err, Result};
use atlas_reflect::Value;

use crate::docs_tools::bad;
use crate::errors::OTHER_PROJECT;

/// `project.open`: `path` must be the served folder `root` (canonical) itself.
pub(crate) fn open_path(root: &Path, path: &str) -> Result<Value> {
    let given = Path::new(path);
    let full = if given.is_absolute() {
        given.to_path_buf()
    } else {
        root.join(given)
    };
    if std::fs::canonicalize(full).ok().as_deref() == Some(root) {
        Ok(Value::Str(root.display().to_string()))
    } else {
        Err(err!(OTHER_PROJECT, path = path))
    }
}

/// `project.create`: a relative path of plain parts only, below the served folder `root`.
pub(crate) fn new_project_path(root: &Path, path: &str) -> Result<Value> {
    let plain = !path.is_empty()
        && Path::new(path)
            .components()
            .all(|c| matches!(c, Component::Normal(_)));
    if !plain {
        return Err(bad(
            "path",
            "a new project is made inside the served folder: give a relative path without ..",
        ));
    }
    below(root, "path", path).map(|p| Value::Str(p.display().to_string()))
}

/// The folder `path` (relative to `root`, or absolute) resolved, when it lies strictly below the
/// served folder `root` (canonical); `ATL-MCP-0007` on the argument `name` otherwise.
pub(crate) fn below(root: &Path, name: &str, path: &str) -> Result<PathBuf> {
    let refuse = || {
        bad(
            name,
            "an MCP client writes only below the served folder: give a folder inside it",
        )
    };
    if path.is_empty() {
        return Err(refuse());
    }
    let given = Path::new(path);
    let joined = if given.is_absolute() {
        given.to_path_buf()
    } else {
        root.join(given)
    };
    let mut plain = PathBuf::new();
    for part in joined.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                if !plain.pop() {
                    return Err(refuse());
                }
            }
            other => plain.push(other),
        }
    }
    let real = resolved(&plain).ok_or_else(refuse)?;
    if real.starts_with(root) && real != root {
        Ok(real)
    } else {
        Err(refuse())
    }
}

/// `path` with its deepest existing part resolved by the platform and the missing rest appended;
/// `None` when an existing part cannot be resolved (a broken link) or nothing of it exists.
fn resolved(path: &Path) -> Option<PathBuf> {
    let mut missing = Vec::new();
    let mut existing = path;
    loop {
        match std::fs::canonicalize(existing) {
            Ok(mut real) => {
                real.extend(missing.iter().rev());
                return Some(real);
            }
            Err(_) if std::fs::symlink_metadata(existing).is_ok() => return None,
            Err(_) => {
                missing.push(existing.file_name()?);
                existing = existing.parent()?;
            }
        }
    }
}

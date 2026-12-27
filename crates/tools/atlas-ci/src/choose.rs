//! Gathers the inputs of the selection (changed paths, package graph, declared extra inputs,
//! drafted packages) and fails closed: whatever cannot be computed makes the run a full one.

use std::path::Path;

use crate::changes;
use crate::drafting;
use crate::inputs;
use crate::metadata::Metadata;
use crate::narrow::narrow;
use crate::repo::Repo;
use crate::select::{select_with, ExtraInput, RootNarrow, Selection, Workspace};

/// The selection from values already gathered, a change of the root manifest or lock file
/// keeping its full run; every error becomes a reason for a full run.
pub fn choose_from(
    changed: Result<Vec<String>, String>,
    metadata: Result<&Metadata, &String>,
    extras: Result<Vec<ExtraInput>, String>,
    drafted: &[String],
) -> Selection {
    choose_from_with(changed, metadata, extras, drafted, None)
}

/// [`choose_from`] with the comparison of the root manifest and lock file (see [`narrow`]).
pub fn choose_from_with(
    changed: Result<Vec<String>, String>,
    metadata: Result<&Metadata, &String>,
    extras: Result<Vec<ExtraInput>, String>,
    drafted: &[String],
    root_narrow: Option<&RootNarrow>,
) -> Selection {
    let meta = match metadata {
        Ok(meta) => meta,
        Err(message) => {
            return Selection::Full(vec![format!("cannot read the package graph: {message}")])
        }
    };
    let changed = match changed {
        Ok(paths) if paths.is_empty() => {
            return Selection::Full(vec![
                "no change against the base, so there is nothing to select".to_string(),
            ])
        }
        Ok(paths) => paths,
        Err(message) => {
            return Selection::Full(vec![format!("cannot compute the changes: {message}")])
        }
    };
    let extras = match extras {
        Ok(extras) => extras,
        Err(message) => {
            return Selection::Full(vec![format!("cannot read the extra inputs: {message}")])
        }
    };
    select_with(
        &changed,
        &Workspace::from_packages(&meta.packages),
        &extras,
        drafted,
        root_narrow,
    )
}

/// Compares the root `Cargo.toml` and `Cargo.lock` of the base with the working tree.
///
/// # Errors
/// The reason a full run is needed (see [`narrow`]), or a file that cannot be read.
pub fn root_narrow(repo: &Repo, base: Option<&str>) -> RootNarrow {
    let root = repo.root();
    let now = |name: &str| {
        std::fs::read_to_string(root.join(name)).map_err(|e| format!("cannot read {name}: {e}"))
    };
    narrow(
        &changes::file_at_base(root, base, "Cargo.lock")?,
        &now("Cargo.lock")?,
        &changes::file_at_base(root, base, "Cargo.toml")?,
        &now("Cargo.toml")?,
    )
}

/// The selection for the repository as it is now.
pub fn choose(
    repo: &Repo,
    metadata: &Result<Metadata, String>,
    target: &Path,
    base: Option<&str>,
) -> Selection {
    let changed = changes::changed_paths(repo.root(), base);
    let narrowed = match &changed {
        Ok(paths) if paths.iter().any(|p| p == "Cargo.toml" || p == "Cargo.lock") => {
            Some(root_narrow(repo, base))
        }
        _ => None,
    };
    choose_from_with(
        changed,
        metadata.as_ref(),
        inputs::load(repo),
        &drafting::load(target),
        narrowed.as_ref(),
    )
}

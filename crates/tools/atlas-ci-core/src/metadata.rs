//! One `cargo metadata` call per run: the packages (for the layering check and the selection)
//! and the target folder (where the built programs are).

use std::path::PathBuf;

use atlas_mcp::Json;

use crate::layers::{self, Package};
use crate::repo::Repo;

/// What the run needs from cargo's view of the workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Metadata {
    /// The workspace packages with their direct dependencies.
    pub packages: Vec<Package>,
    /// Cargo's target folder.
    pub target_directory: PathBuf,
}

/// Reads the text `cargo metadata --format-version 1 --no-deps` printed.
///
/// # Errors
/// The text is not metadata.
pub fn parse(json: &str, root: &str) -> Result<Metadata, String> {
    let packages = layers::parse_metadata(json, root)?;
    let value =
        atlas_mcp::parse(json).map_err(|error| format!("cannot read cargo metadata: {error:?}"))?;
    let Some(Json::Str(target)) = value.get("target_directory") else {
        return Err("cargo metadata has no target_directory".to_string());
    };
    Ok(Metadata {
        packages,
        target_directory: PathBuf::from(target),
    })
}

/// Runs `cargo metadata` once.
///
/// # Errors
/// `cargo metadata` cannot run or prints something that is not metadata.
pub fn load(repo: &Repo) -> Result<Metadata, String> {
    let text = layers::metadata_text(repo)?;
    parse(&text, &repo.root().to_string_lossy())
}

/// The features of every workspace package in a build of the whole workspace, as
/// `<package>/<feature>`, from `cargo tree --depth 0 --prefix none -f "{p}|{f}"`.
#[must_use]
pub fn parse_features(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| {
            let (package, features) = line.rsplit_once('|')?;
            Some((package.split(' ').next()?, features))
        })
        .flat_map(|(name, features)| {
            features
                .split(',')
                .filter(|f| !f.is_empty())
                .map(move |f| format!("{name}/{f}"))
        })
        .collect()
}

/// [`parse_features`] of the repository.
///
/// # Errors
/// `cargo tree` cannot run or fails.
pub fn load_features(repo: &Repo) -> Result<Vec<String>, String> {
    let output = crate::quiet::command("cargo")
        .args(["tree", "--locked", "--workspace", "--depth", "0"])
        .args(["--prefix", "none", "-f", "{p}|{f}"])
        .current_dir(repo.root())
        .output()
        .map_err(|error| format!("cannot run cargo: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "cargo tree failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(parse_features(&String::from_utf8_lossy(&output.stdout)))
}

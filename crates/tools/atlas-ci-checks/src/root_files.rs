//! `atlas-ci root-files`: the repository root holds only an allowlist of tracked entries.
//!
//! The cleanup audit of 2026-11-30 found an empty `shadow_tests.rs` committed at the root; nothing
//! failed on it. Allowed are the workspace manifests, the readme and policy pages, the licences,
//! the tool configuration files, every dot entry (`.gitignore`, `.github`, `.claude`, ...) and the
//! project folders. A tracked file or folder outside the list fails with its name (a folder as
//! `name/`). Only tracked paths count (`git ls-files`): build output and local tools are ignored.

use std::collections::BTreeSet;

use crate::repo::Repo;
use crate::report::Report;

/// The files allowed at the root, besides dot files and `LICENSE-*`.
const FILES: [&str; 10] = [
    "Cargo.toml",
    "Cargo.lock",
    "README.md",
    "CLAUDE.md",
    "CONTRIBUTING.md",
    "SECURITY.md",
    "clippy.toml",
    "deny.toml",
    "rust-toolchain.toml",
    "rustfmt.toml",
]; // fixed: the root files of the repository layout (docs/README.md)

/// The folders allowed at the root, besides dot folders.
const FOLDERS: [&str; 9] = [
    "crates",
    "docs",
    "examples",
    "samples",
    "scripts",
    "skills",
    "reference",
    "graphify-out",
    "target",
]; // fixed: the top folders of the repository layout (docs/README.md)

/// True when `name`, the first component of a tracked path, may sit at the repository root.
pub fn allowed(name: &str) -> bool {
    name.starts_with('.')
        || name
            .strip_prefix("LICENSE-")
            .is_some_and(|rest| !rest.is_empty())
        || FILES.contains(&name)
        || FOLDERS.contains(&name)
}

/// The root entries of `tracked` that are not allowed, sorted and each once: a file by its name,
/// a folder as `name/`.
pub fn outside(tracked: &[String]) -> Vec<String> {
    let mut found = BTreeSet::new();
    for path in tracked {
        let path = path.replace('\\', "/");
        let (name, folder) = path
            .split_once('/')
            .map_or((path.as_str(), false), |(first, _)| (first, true));
        if !allowed(name) {
            found.insert(if folder {
                format!("{name}/")
            } else {
                name.to_string()
            });
        }
    }
    found.into_iter().collect()
}

/// The tracked paths of the repository.
fn tracked(repo: &Repo) -> Result<Vec<String>, String> {
    let output = crate::quiet::command("git")
        .args(["ls-files", "-z"])
        .current_dir(repo.root())
        .output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "git ls-files failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(crate::changes::parse_names(&output.stdout))
}

/// Runs the check on the repository.
///
/// # Errors
/// A message when git cannot list the tracked files (not a checkout, no git).
pub fn check(repo: &Repo) -> Result<Report, String> {
    let paths = tracked(repo)?;
    let mut report = Report::new();
    for name in outside(&paths) {
        report.finding(format!("not allowed at the repository root: {name}"));
    }
    if !report.failed() {
        let entries: BTreeSet<&str> = paths
            .iter()
            .map(|p| p.split_once('/').map_or(p.as_str(), |(first, _)| first))
            .collect();
        report.note(format!("root files OK ({} tracked entries)", entries.len()));
    }
    Ok(report)
}

/// The command entry point.
///
/// # Errors
/// A message that says why the check could not run.
pub fn run(repo: &Repo, _args: &[String]) -> Result<Report, String> {
    check(repo)
}

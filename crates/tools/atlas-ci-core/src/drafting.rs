//! Drafting (from O3DE): the packages a failed run selected are selected again by the next run in
//! the same worktree, until a run passes. A flaky or half-fixed failure therefore cannot slip out
//! of the selection by the next change touching something else. The list lives in
//! `target/ci/drafted.txt`, outside git.

use std::path::{Path, PathBuf};

/// The file for a target folder.
pub fn path(target: &Path) -> PathBuf {
    target.join("ci").join("drafted.txt")
}

/// The drafted package names (empty when there is no file).
pub fn load(target: &Path) -> Vec<String> {
    std::fs::read_to_string(path(target)).map_or_else(
        |_| Vec::new(),
        |text| {
            text.lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(str::to_string)
                .collect()
        },
    )
}

/// Remembers the packages of a failed run.
///
/// # Errors
/// A message when the file cannot be written.
pub fn save(target: &Path, names: &[String]) -> Result<(), String> {
    let file = path(target);
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
    }
    std::fs::write(&file, names.join("\n") + "\n")
        .map_err(|e| format!("cannot write {}: {e}", file.display()))
}

/// Forgets the list after a passing run.
pub fn clear(target: &Path) {
    let _ = std::fs::remove_file(path(target));
}

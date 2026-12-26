//! The paths a branch changed, for the selection: the working tree (staged, unstaged and
//! untracked files) against the merge base with `main`. A rename or a move is reported as the old
//! and the new path (`--no-renames`), a deletion counts.

use std::path::Path;

/// Branch names tried, in order, as the base of the comparison.
const BASE_CANDIDATES: [&str; 3] = ["main", "origin/main", "master"]; // fixed: the main branch of the repository

fn git(root: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let output = crate::quiet::command("git")
        .args(args)
        .current_dir(root)
        .output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(format!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

/// Splits `-z` output (names separated by NUL) into sorted, distinct `/` paths.
pub fn parse_names(bytes: &[u8]) -> Vec<String> {
    let mut names: Vec<String> = bytes
        .split(|b| *b == 0)
        .filter(|name| !name.is_empty())
        .map(|name| String::from_utf8_lossy(name).replace('\\', "/"))
        .collect();
    names.sort();
    names.dedup();
    names
}

/// The commit the comparison starts from: the merge base of `HEAD` and `base`, or of `HEAD` and
/// the first of the usual main branch names that exists.
///
/// # Errors
/// A message when no base exists (a shallow clone, a repository without `main`).
pub fn merge_base(root: &Path, base: Option<&str>) -> Result<String, String> {
    let candidates: Vec<&str> = base.map_or_else(|| BASE_CANDIDATES.to_vec(), |b| vec![b]);
    let mut last = String::new();
    for candidate in candidates {
        match git(root, &["merge-base", "HEAD", candidate]) {
            Ok(out) => return Ok(String::from_utf8_lossy(&out).trim().to_string()),
            Err(message) => last = message,
        }
    }
    Err(last)
}

/// Every path that differs from the merge base: committed since then, staged, unstaged or
/// untracked (not ignored). Sorted and distinct.
///
/// # Errors
/// A message when git cannot compute the difference.
pub fn changed_paths(root: &Path, base: Option<&str>) -> Result<Vec<String>, String> {
    let from = merge_base(root, base)?;
    let mut names = parse_names(&git(
        root,
        &["diff", "--name-only", "--no-renames", "-z", &from],
    )?);
    names.extend(parse_names(&git(
        root,
        &["ls-files", "--others", "--exclude-standard", "-z"],
    )?));
    names.sort();
    names.dedup();
    Ok(names)
}

/// The text of a tracked file as it was at the base commit (the merge base, see [`merge_base`]).
///
/// # Errors
/// A message when there is no base or the file did not exist there.
pub fn file_at_base(root: &Path, base: Option<&str>, path: &str) -> Result<String, String> {
    let from = merge_base(root, base)?;
    let bytes = git(root, &["show", &format!("{from}:{path}")])?;
    String::from_utf8(bytes).map_err(|_| format!("{path} at the base is not UTF-8"))
}

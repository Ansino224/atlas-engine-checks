//! `atlas-ci versions`: every dependency of the workspace has an exact version (ADR 0012),
//! so nothing updates by itself. This was the inline "exact versions" step of `ci.ps1`.
//!
//! Workspace level: a line of `[workspace.dependencies]` that is neither a `path` dependency nor
//! pinned with `=`. Member level: a line in a `dependencies` section of `crates/*/*/Cargo.toml`
//! or `examples/*/Cargo.toml` that is neither `workspace = true` nor a `path` dependency.
//!
//! Difference from the script: a finding names the manifest by its path in the repository (the
//! script printed only `Cargo.toml`).

use crate::repo::Repo;
use crate::report::Report;

/// True when the line starts a dependency entry: `name = ...`.
fn is_entry(line: &str) -> bool {
    let name: usize = line
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .map(char::len_utf8)
        .sum();
    name > 0 && line[name..].starts_with(" = ")
}

/// True when the line has `key`, optional spaces, `=` (the script used the pattern `key\s*=`).
fn has_key(line: &str, key: &str) -> bool {
    line.match_indices(key)
        .any(|(at, _)| line[at + key.len()..].trim_start().starts_with('='))
}

/// True when a workspace entry pins its version with `=` (`version = "=1"` or `name = "=1"`).
fn is_pinned(line: &str) -> bool {
    let table_form = line.match_indices("version").any(|(at, _)| {
        line[at + "version".len()..]
            .trim_start()
            .strip_prefix('=')
            .is_some_and(|rest| rest.trim_start().starts_with("\"="))
    });
    table_form
        || line
            .split_once(" = ")
            .is_some_and(|(_, v)| v.starts_with("\"="))
}

fn workspace_findings(text: &str) -> Vec<String> {
    let mut inside = false;
    let mut bad = Vec::new();
    for line in text.lines() {
        if line.starts_with('[') {
            inside = line == "[workspace.dependencies]";
        } else if inside && is_entry(line) && !has_key(line, "path") && !is_pinned(line) {
            bad.push(line.to_string());
        }
    }
    bad
}

fn member_findings(text: &str) -> Vec<String> {
    let mut inside = false;
    let mut bad = Vec::new();
    for line in text.lines() {
        if line.starts_with('[') {
            inside = line.ends_with("dependencies]");
        } else if inside
            && is_entry(line)
            && !(has_key(line, "workspace") && line.contains("true"))
            && !has_key(line, "path")
        {
            bad.push(line.to_string());
        }
    }
    bad
}

/// Runs the check on the repository.
///
/// # Errors
/// A message when the root manifest cannot be read.
pub fn run(repo: &Repo, _rest: &[String]) -> Result<Report, String> {
    let mut report = Report::new();
    let mut count = 0_usize;
    let mut bad: Vec<String> = workspace_findings(&repo.read_text("Cargo.toml")?);
    for rel in repo.files_with_extension(&["crates", "examples"], &["toml"]) {
        let depth = rel.split('/').count();
        let member = (rel.starts_with("crates/") && depth == 4)
            || (rel.starts_with("examples/") && depth == 3);
        if !member || !rel.ends_with("/Cargo.toml") {
            continue;
        }
        count += 1;
        let text = repo.read_text(&rel)?;
        for line in member_findings(&text) {
            bad.push(format!("{rel}: {line}"));
        }
    }
    for line in &bad {
        report.finding(format!("dependency without exact version: {line}"));
    }
    report.note(format!(
        "versions: {count} member manifests, {} findings",
        bad.len()
    ));
    Ok(report)
}

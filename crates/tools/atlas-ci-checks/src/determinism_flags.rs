//! `atlas-ci determinism-flags`: no build setting that changes float results (PN-1).
//!
//! Rust never fuses `a * b + c` on its own and `sqrt` is exact, so the same source gives the
//! same floats on every machine as long as no build setting allows otherwise. This check refuses
//! such a setting where the repository keeps one: `.cargo/config.toml`, every `Cargo.toml` of the
//! workspace (profiles, target `rustflags`, dependency features such as glam's `fast-math`) and
//! the hosted CI scripts (`.github/workflows`, `scripts/ci.ps1`, `scripts/ci.sh`). Refused:
//! `target-cpu=native`, `+fma` in a target feature, and the fast-math style LLVM and C flags.
//! It also refuses a Rapier dependency without `enhanced-determinism`; a member that takes Rapier
//! from the workspace (`workspace = true`) inherits the workspace's features.
//!
//! Out of scope on purpose: the `tier tests` step of `atlas-ci` builds three `atlas-math` tests
//! with `-C target-cpu=native` in their own target folder to prove that a wider CPU tier gives
//! the same results; that is a test leg in Rust source, never a build setting of the product.
//! Text after `#` (outside a quoted string) is a comment and is not read.

use crate::repo::Repo;
use crate::report::Report;

/// The flags that let the compiler or a C compiler change float results, as they appear in
/// `rustflags`, `RUSTFLAGS`, `CFLAGS` or a dependency feature list.
const FLOAT_FLAGS: [&str; 8] = [
    "target-cpu=native",
    "+fma",
    "march=native",
    "fast-math",
    "fp-contract",
    "unsafe-fp-math",
    "no-nans-fp-math",
    "no-infs-fp-math",
]; // fixed: the flag spellings rustc, LLVM and C compilers accept

/// The Rapier feature that makes its results the same on every platform.
const RAPIER_FEATURE: &str = "enhanced-determinism"; // fixed: Rapier's feature name

/// The text of `line` before its comment mark (a `#` outside a quoted string).
fn code_part(line: &str) -> &str {
    let mut quote: Option<char> = None;
    for (at, c) in line.char_indices() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(open), _) if c == open => quote = None,
            (None, '#') => return &line[..at],
            _ => {}
        }
    }
    line
}

/// `file:line: flag` for every refused flag in `text`.
fn flag_findings(rel: &str, text: &str) -> Vec<String> {
    let mut found = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let code = code_part(line);
        for flag in FLOAT_FLAGS {
            if code.contains(flag) {
                found.push(format!(
                    "build flag that changes float results: {rel}:{}: {flag}",
                    index + 1
                ));
            }
        }
    }
    found
}

/// The change of bracket depth over `code` (`{` and `[` open, `}` and `]` close), outside quotes.
fn depth_change(code: &str) -> i32 {
    let mut quote = false;
    let mut depth = 0;
    for c in code.chars() {
        match c {
            '"' => quote = !quote,
            '{' | '[' if !quote => depth += 1,
            '}' | ']' if !quote => depth -= 1,
            _ => {}
        }
    }
    depth
}

/// True when the dependency key or its `package = "..."` names a Rapier crate.
fn names_rapier(key: &str, body: &str) -> bool {
    key.trim().starts_with("rapier") || body.contains("package = \"rapier")
}

/// True when the dependency text keeps determinism: the feature, or the workspace entry.
fn keeps_determinism(key: &str, body: &str) -> bool {
    let from_workspace = key.trim().ends_with(".workspace")
        || body
            .match_indices("workspace")
            .any(|(at, _)| body[at + "workspace".len()..].trim_start().starts_with('='));
    from_workspace || body.contains(RAPIER_FEATURE)
}

/// One dependency: its first line, its key and its whole text.
struct Entry {
    line: usize,
    key: String,
    body: String,
}

/// Every dependency entry of a manifest, in both forms: `name = ...` lines in a dependencies
/// section (continued over lines while a bracket is open) and `[...dependencies.name]` tables.
fn dependency_entries(text: &str) -> Vec<Entry> {
    let mut entries: Vec<Entry> = Vec::new();
    let mut in_section = false;
    let mut in_table = false;
    let mut open = 0;
    for (index, line) in text.lines().enumerate() {
        let code = code_part(line);
        let trimmed = code.trim();
        if open > 0 {
            if let Some(entry) = entries.last_mut() {
                entry.body.push_str(code);
            }
            open += depth_change(code);
            continue;
        }
        if trimmed.starts_with('[') {
            let header = trimmed.trim_matches(|c| c == '[' || c == ']');
            in_section = header.ends_with("dependencies");
            in_table = false;
            if let Some((_, name)) = header.split_once("dependencies.") {
                in_table = true;
                entries.push(Entry {
                    line: index + 1,
                    key: name.to_string(),
                    body: String::new(),
                });
            }
        } else if in_table {
            if let Some(entry) = entries.last_mut() {
                entry.body.push_str(code);
            }
        } else if in_section {
            if let Some((key, value)) = trimmed.split_once('=') {
                entries.push(Entry {
                    line: index + 1,
                    key: key.to_string(),
                    body: value.to_string(),
                });
                open = depth_change(value);
            }
        }
    }
    entries
}

/// `file:line: key` for every Rapier dependency that loses `enhanced-determinism`.
fn rapier_findings(rel: &str, text: &str) -> Vec<String> {
    dependency_entries(text)
        .into_iter()
        .filter(|entry| names_rapier(&entry.key, &entry.body))
        .filter(|entry| !keeps_determinism(&entry.key, &entry.body))
        .map(|entry| {
            format!(
                "Rapier without {RAPIER_FEATURE}: {rel}:{}: {}",
                entry.line,
                entry.key.trim()
            )
        })
        .collect()
}

/// The build configuration and CI script files, when they exist.
const CONFIG_FILES: [&str; 4] = [
    ".cargo/config.toml",
    ".cargo/config",
    "scripts/ci.ps1",
    "scripts/ci.sh",
]; // fixed: where the repository keeps build flags

/// The files the check reads: build configuration, manifests and the CI scripts.
fn setting_files(repo: &Repo) -> (Vec<String>, Vec<String>) {
    let mut manifests = vec!["Cargo.toml".to_string()];
    manifests.extend(
        repo.files(&["crates", "examples"])
            .into_iter()
            .filter(|rel| rel.ends_with("/Cargo.toml")),
    );
    let mut others: Vec<String> = CONFIG_FILES.into_iter().map(str::to_string).collect();
    others.extend(repo.files_with_extension(&[".github/workflows"], &["yml", "yaml"]));
    others.retain(|rel| repo.is_file(rel));
    manifests.retain(|rel| repo.is_file(rel));
    (manifests, others)
}

/// Runs the check on the repository.
///
/// # Errors
/// A message when a build setting file cannot be read.
pub fn run(repo: &Repo, _rest: &[String]) -> Result<Report, String> {
    let mut report = Report::new();
    let (manifests, others) = setting_files(repo);
    let mut findings = Vec::new();
    for rel in &manifests {
        let text = repo.read_text(rel)?;
        findings.extend(flag_findings(rel, &text));
        findings.extend(rapier_findings(rel, &text));
    }
    for rel in &others {
        findings.extend(flag_findings(rel, &repo.read_text(rel)?));
    }
    let count = findings.len();
    for line in findings {
        report.finding(line);
    }
    report.note(format!(
        "determinism flags: {} manifests, {} other files, {count} findings",
        manifests.len(),
        others.len()
    ));
    Ok(report)
}

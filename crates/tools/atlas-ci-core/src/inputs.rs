//! `atlas-ci inputs`: the extra inputs of the affected-crate selection.
//!
//! A test or build that reads a file **outside its own package** (`include_str!("../../x")`,
//! `env!("CARGO_MANIFEST_DIR")` joined with `..`) is invisible to the package graph: when that
//! file changes, the selection would not run the test. `scripts/ci-extra-inputs.txt` declares
//! such reads (`<package> <glob>`, one per line, `#` for comments). This T0 check
//!
//! 1. finds every source line that reaches outside its package and fails when the package has
//!    no declared input that covers the place it reaches;
//! 2. fails on a declaration that names no package or matches no file, so the table cannot rot.
//!
//! The scan is lexical, on purpose: it needs no compiler and so runs in T0. A read that builds
//! its path at run time from data is not found; the T3 selection audit (`--audit-selection`) is
//! what catches those.

use crate::glob;
use crate::layers;
use crate::repo::Repo;
use crate::report::Report;
use crate::select::{is_ci_package, ExtraInput, Workspace};

/// The declaration file.
pub const FILE: &str = "scripts/ci-extra-inputs.txt"; // fixed: the committed table of extra inputs

/// Markers of a read that may leave the package, and whether the path is relative to the source
/// file (`include_*!`) or to the package (`CARGO_MANIFEST_DIR`).
const MARKERS: [(&str, bool); 4] = [
    ("CARGO_MANIFEST_DIR", false),
    ("include_str!", true),
    ("include_bytes!", true),
    ("include!", true),
]; // fixed: the ways Rust code names a file outside its own source
/// The optional third word of a declaration: only the package's own tests read the files.
pub const TESTS_WORD: &str = "tests"; // fixed: the word of the table format
/// How far after a marker the scan looks for the end of the statement.
const WINDOW: usize = 400; // fixed: longer than any statement that builds a path

/// Reads the declaration file.
///
/// # Errors
/// A message naming the line that is not `<package> <glob> [tests]`.
pub fn parse(text: &str) -> Result<Vec<ExtraInput>, String> {
    let mut inputs = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut words = line.split_whitespace();
        let (package, pattern, mark, extra) =
            (words.next(), words.next(), words.next(), words.next());
        let tests_only = match mark {
            None => Some(false),
            Some(TESTS_WORD) => Some(true),
            Some(_) => None,
        };
        match (package, pattern, tests_only, extra) {
            (Some(package), Some(pattern), Some(tests_only), None) => inputs.push(ExtraInput {
                package: package.to_string(),
                glob: pattern.to_string(),
                tests_only,
            }),
            _ => {
                return Err(format!(
                    "{FILE}:{}: expected '<package> <glob> [{TESTS_WORD}]', found '{line}'",
                    index + 1
                ))
            }
        }
    }
    Ok(inputs)
}

/// Reads the declarations of the repository (none when the file does not exist).
///
/// # Errors
/// A message when the file is unreadable or malformed.
pub fn load(repo: &Repo) -> Result<Vec<ExtraInput>, String> {
    if repo.is_file(FILE) {
        parse(&repo.read_text(FILE)?)
    } else {
        Ok(Vec::new())
    }
}

/// Joins `base` and `relative` (both `/` paths) and folds `.` and `..` away. Going above the root
/// stays at the root.
pub fn resolve(base: &str, relative: &str) -> String {
    let mut parts: Vec<&str> = base.split('/').filter(|p| !p.is_empty()).collect();
    for part in relative.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

/// True when `place` is `dir` or inside it.
fn inside(place: &str, dir: &str) -> bool {
    place == dir || place.starts_with(&format!("{dir}/"))
}

/// True when a declared pattern can match something at or below `place` (a folder; empty is the
/// repository root).
pub fn covers(pattern: &str, place: &str) -> bool {
    let want: Vec<&str> = place.split('/').filter(|p| !p.is_empty()).collect();
    let have: Vec<&str> = pattern.split('/').collect();
    for (index, segment) in want.iter().enumerate() {
        match have.get(index) {
            Some(&"**") => return true,
            Some(own) if glob::matches(own, segment) => {}
            _ => return false,
        }
    }
    have.len() >= want.len() || have.contains(&"**")
}

/// The string literals of a statement window that look like paths (no spaces, plain characters).
fn path_literals(window: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut rest = window;
    while let Some(start) = rest.find('"') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('"') else { break };
        let text = &after[..end];
        let plain = !text.is_empty()
            && text
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-/".contains(c));
        if plain {
            found.push(text);
        }
        rest = &after[end + 1..];
    }
    found
}

/// A read that reaches outside its package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Escape {
    /// 1-based line of the marker.
    pub line: usize,
    /// The folder (relative to the repository, empty for the root) the read reaches.
    pub place: String,
}

/// The reads of one source file that leave the package folder `pkg_dir`. `file` is the path of
/// the source file relative to the repository.
pub fn escapes_in(file: &str, text: &str, pkg_dir: &str) -> Vec<Escape> {
    let file_dir = file.rsplit_once('/').map_or("", |(dir, _)| dir);
    let code: Vec<&str> = text
        .lines()
        .map(|l| {
            if l.trim_start().starts_with("//") {
                ""
            } else {
                l
            }
        })
        .collect();
    let mut found = Vec::new();
    for (index, line) in code.iter().enumerate() {
        for (marker, from_file) in MARKERS {
            let Some(at) = line.find(marker) else {
                continue;
            };
            let tail = &line[at + marker.len()..];
            // `env!("CARGO_MANIFEST_DIR")`: the quote right after the name closes the literal.
            let tail = if from_file {
                tail
            } else {
                tail.strip_prefix('"').unwrap_or(tail)
            };
            let mut window = String::from(tail);
            for next in &code[index + 1..] {
                if window.len() >= WINDOW || window.contains(';') {
                    break;
                }
                window.push(' ');
                window.push_str(next);
            }
            let window = window.split(';').next().unwrap_or("");
            let mut place = if from_file { file_dir } else { pkg_dir }.to_string();
            let mut left = false;
            for literal in path_literals(window) {
                if literal.contains("..") || literal.contains('/') {
                    place = resolve(&place, literal);
                    left |= !inside(&place, pkg_dir);
                }
            }
            if left && !inside(&place, pkg_dir) {
                found.push(Escape {
                    line: index + 1,
                    place,
                });
            }
        }
    }
    found.sort_by(|a, b| (a.line, &a.place).cmp(&(b.line, &b.place)));
    found.dedup();
    found
}

/// True when `file` (a repository path inside the package folder `pkg_dir`) is test or benchmark
/// code that no other package compiles ([`crate::repo::is_test_file`], judged on the path inside
/// the package so the package's own folder name never counts).
fn is_own_test_file(file: &str, pkg_dir: &str) -> bool {
    file.strip_prefix(pkg_dir)
        .and_then(|rest| rest.strip_prefix('/'))
        .is_some_and(crate::repo::is_test_file)
}

/// The check on a package graph and a set of declarations.
pub fn check_with(repo: &Repo, ws: &Workspace, extras: &[ExtraInput]) -> Report {
    let mut report = Report::new();
    let mut scanned = 0;
    for pkg in ws.pkgs.iter().filter(|p| !is_ci_package(&p.name)) {
        for file in repo.files_with_extension(&[pkg.dir.as_str()], &["rs"]) {
            let Ok(text) = repo.read_text(&file) else {
                continue;
            };
            scanned += 1;
            let in_tests = is_own_test_file(&file, &pkg.dir);
            for escape in escapes_in(&file, &text, &pkg.dir) {
                let covering: Vec<&ExtraInput> = extras
                    .iter()
                    .filter(|e| e.package == pkg.name && covers(&e.glob, &escape.place))
                    .collect();
                let declared = !covering.is_empty();
                if declared && !in_tests && covering.iter().all(|e| e.tests_only) {
                    report.finding(format!(
                        "{file}:{}: reads {} from code that is not a test, but {FILE} declares it '{TESTS_WORD}' (only the tests read it); remove the word or move the read into a test file",
                        escape.line, escape.place
                    ));
                }
                if !declared {
                    let place = if escape.place.is_empty() {
                        "the repository root"
                    } else {
                        &escape.place
                    };
                    report.finding(format!(
                        "{file}:{}: reads {place}, outside its package; declare it in {FILE} as '{} <glob>'",
                        escape.line, pkg.name
                    ));
                }
            }
        }
    }
    let all_files = repo.files(&[""]);
    for extra in extras {
        if !ws.pkgs.iter().any(|p| p.name == extra.package) {
            report.finding(format!(
                "{FILE}: '{}' is not a workspace package (glob {})",
                extra.package, extra.glob
            ));
        } else if !all_files.iter().any(|f| glob::matches(&extra.glob, f)) {
            report.finding(format!(
                "{FILE}: '{} {}' matches no file; remove or fix it",
                extra.package, extra.glob
            ));
        }
    }
    let findings = report.lines().len();
    report.note(format!(
        "extra inputs: {} declared, {scanned} source files scanned, {findings} findings",
        extras.len()
    ));
    report
}

/// The command entry point.
///
/// # Errors
/// A message when the declarations are malformed or `cargo metadata` fails.
pub fn run(repo: &Repo, _args: &[String]) -> Result<Report, String> {
    let ws = Workspace::from_packages(&layers::load_packages(repo)?);
    Ok(check_with(repo, &ws, &load(repo)?))
}

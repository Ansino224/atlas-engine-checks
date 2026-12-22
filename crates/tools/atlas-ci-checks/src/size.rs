//! `atlas-ci size`: file-size budget for engine source. A source file longer than the limit is
//! split, not tolerated.
//!
//! Scope: `.rs` files under `crates` and `examples`, test code included (test files used to be
//! skipped and three files passed the limit unseen, audit D1). A data file (golden outputs,
//! generated tables) says so in its first ten lines with `// data-file: reason` and is exempt. More than 800 lines warns, more than 1000
//! fails.
//!
//! Differences from `check-file-size.ps1`: paths are relative to the repository (the script matched
//! the absolute path, so a checkout under a folder named `tests` skipped every file) and use `/`.

use crate::repo::Repo;
use crate::report::Report;

/// A file above this many lines gets a warning.
const WARN_LINES: usize = 800; // fixed: the file-size policy of the repository
/// A file above this many lines fails the check.
const LIMIT_LINES: usize = 1000; // fixed: the file-size policy of the repository
/// How many leading lines may carry the `data-file:` marker.
const HEAD_LINES: usize = 10; // fixed: the marker must be visible at the top of the file

/// Runs the check on the repository.
pub fn check(repo: &Repo) -> Report {
    let mut warnings = Vec::new();
    let mut errors = Vec::new();
    let mut count = 0_usize;
    for rel in repo.files_with_extension(&["crates", "examples"], &["rs"]) {
        let Ok(text) = repo.read_text(&rel) else {
            continue;
        };
        count += 1;
        let lines: Vec<&str> = text.lines().collect();
        if lines
            .iter()
            .take(HEAD_LINES)
            .any(|line| line.contains("data-file:"))
        {
            continue;
        }
        let total = lines.len();
        if total > LIMIT_LINES {
            errors.push(format!(
                "{rel} has {total} lines (limit {LIMIT_LINES}): split it"
            ));
        } else if total > WARN_LINES {
            warnings.push(format!(
                "{rel} has {total} lines (warning above {WARN_LINES})"
            ));
        }
    }
    let mut report = Report::new();
    for warning in &warnings {
        report.warn(warning);
    }
    for error in &errors {
        report.error(error);
    }
    if !report.failed() {
        report.note(format!(
            "file sizes OK ({count} source files, {} near the limit)",
            warnings.len()
        ));
    }
    report
}

/// The command entry point.
///
/// # Errors
/// Never fails; the signature is the one of every command.
pub fn run(repo: &Repo, _args: &[String]) -> Result<Report, String> {
    Ok(check(repo))
}

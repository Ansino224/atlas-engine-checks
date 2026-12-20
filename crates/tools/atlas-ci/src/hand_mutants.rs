//! `atlas-ci hand-mutants <list>`: not written yet.

use std::io::Write;
use std::path::Path;
use std::time::Duration;

use crate::repo::Repo;
use crate::report::Report;

/// One change that a test must notice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mutant {
    /// The file, relative to the repository.
    pub file: String,
    /// The text to replace; it occurs once in the file.
    pub old: String,
    /// The text put there.
    pub new: String,
    /// The `cargo test` command that must fail.
    pub test: Vec<String>,
}

/// Runs a command in a tree.
pub type StartFn<'a> =
    dyn FnMut(&Path, &[String], &Path, Option<Duration>) -> Result<Option<bool>, String> + 'a;

/// Reads a list of mutants.
///
/// # Errors
/// Always: not written yet.
pub fn parse_list(_text: &str) -> Result<Vec<Mutant>, String> {
    Err("not written yet".to_string())
}

/// Judges every mutant in `tree`.
///
/// # Errors
/// Always: not written yet.
pub fn run_with(
    _tree: &Path,
    _mutants: &[Mutant],
    _logs: &Path,
    _start: &mut StartFn<'_>,
    _out: &mut dyn Write,
) -> Result<Report, String> {
    Err("not written yet".to_string())
}

/// Starts a command of a list.
///
/// # Errors
/// Always: not written yet.
pub fn start(
    _tree: &Path,
    _command: &[String],
    _log: &Path,
    _limit: Option<Duration>,
) -> Result<Option<bool>, String> {
    Err("not written yet".to_string())
}

/// The `hand-mutants` command.
///
/// # Errors
/// Always: not written yet.
pub fn run(_repo: &Repo, _rest: &[String]) -> Result<Report, String> {
    Err("not written yet".to_string())
}

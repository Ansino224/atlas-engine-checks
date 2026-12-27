//! `atlas-ci regen`: rewrites every generated document that the CI checks for staleness, in one
//! command, and says which files changed. `--check` prints the stale files and fails without
//! writing. The "error registry" and "settings reference" steps of `run` use the same functions
//! ([`generate`], [`changes`]), so the stale check and the regeneration cannot disagree.
//!
//! The documents (all produced by `atlas-explain`, built once, output taken from its standard
//! output only so a lock-wait line on standard error can never reach a file):
//! - `docs/reference/error-codes.md` (`--markdown`),
//! - one page per code in `docs/errors/codes` (`--pages`, written to a scratch folder first; pages
//!   of codes that no longer exist are removed),
//! - `docs/reference/settings.md` (`--settings`),
//! - `docs/reference/engine-calls.md` (`--engine-calls`) and `atlas.h` of `atlas-capi`
//!   (`--c-header`), both made from the table of engine calls.
//!
//! `docs/PROGRESS.md` is not generated here: `scripts/views.py progress` writes it from `docs/progress.toml`.

use std::path::{Path, PathBuf};

use crate::exec::{built_program, Cmd, Runner};
use crate::registry::same;
use crate::repo::Repo;
use crate::report::Report;

/// The generated reference of all error codes.
pub const ERROR_CODES: &str = "docs/reference/error-codes.md"; // fixed: path of the generated document
/// The folder with one page per error code.
pub const PAGES_DIR: &str = "docs/errors/codes"; // fixed: path of the generated pages
/// The generated settings reference.
pub const SETTINGS: &str = "docs/reference/settings.md"; // fixed: path of the generated document
/// The generated reference of the engine calls of a script.
pub const ENGINE_CALLS: &str = "docs/reference/engine-calls.md"; // fixed: path of the generated document
/// The generated header of the C interface.
pub const C_HEADER: &str = "crates/framework/atlas-capi/include/atlas.h"; // fixed: path of the generated file
const EXPLAIN: &str = "atlas-explain"; // fixed: the crate that generates the references
const LOCK_LINE: &str = "waiting for the Atlas build lock"; // fixed: the lock wait line, never in a document

/// A group of generated documents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    /// `error-codes.md` and the pages.
    Errors,
    /// `settings.md`.
    Settings,
    /// `engine-calls.md` and `atlas.h`.
    Calls,
}

/// One generated document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Doc {
    /// Path relative to the repository, with `/`.
    pub path: String,
    /// What the generator printed.
    pub text: String,
    /// True when only line endings may differ (pages); false when trailing whitespace at the end
    /// may differ too (the references).
    pub exact: bool,
}

/// What regeneration would do to one file.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Change {
    /// The file is missing or differs.
    Write(String),
    /// The file is a page of a code that no longer exists.
    Remove(String),
}

impl Change {
    /// The path of the file.
    pub fn path(&self) -> &str {
        match self {
            Self::Write(p) | Self::Remove(p) => p,
        }
    }
}

fn lf(text: &str) -> String {
    text.replace("\r\n", "\n")
}

/// True when `existing` counts as the document `doc`.
pub fn is_current(existing: Option<&str>, doc: &Doc) -> bool {
    existing.is_some_and(|old| {
        if doc.exact {
            lf(old) == doc.text
        } else {
            same(&doc.text, old)
        }
    })
}

/// The files that differ from `docs`, sorted. With `prune_pages`, pages in [`PAGES_DIR`] that no
/// document names are listed for removal.
pub fn changes(repo: &Repo, docs: &[Doc], prune_pages: bool) -> Vec<Change> {
    let mut out = Vec::new();
    for doc in docs {
        let existing = if repo.is_file(&doc.path) {
            repo.read_text(&doc.path).ok()
        } else {
            None
        };
        if !is_current(existing.as_deref(), doc) {
            out.push(Change::Write(doc.path.clone()));
        }
    }
    if prune_pages {
        for path in repo.files(&[PAGES_DIR]) {
            let name = path.rsplit('/').next().unwrap_or("");
            if name.starts_with("ATL-") && !docs.iter().any(|d| d.path == path) {
                out.push(Change::Remove(path));
            }
        }
    }
    out.sort();
    out
}

/// Applies the changes: writes the documents, removes the pages.
///
/// # Errors
/// The file that could not be written or removed.
pub fn apply(repo: &Repo, docs: &[Doc], list: &[Change]) -> Result<(), String> {
    for change in list {
        match change {
            Change::Write(path) => {
                let doc = docs
                    .iter()
                    .find(|d| d.path == *path)
                    .ok_or_else(|| format!("no generated text for {path}"))?;
                let target = repo.path(path);
                if let Some(parent) = target.parent() {
                    std::fs::create_dir_all(parent)
                        .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
                }
                std::fs::write(&target, &doc.text)
                    .map_err(|e| format!("cannot write {path}: {e}"))?;
            }
            Change::Remove(path) => {
                std::fs::remove_file(repo.path(path))
                    .map_err(|e| format!("cannot remove {path}: {e}"))?;
            }
        }
    }
    Ok(())
}

fn explain_cmd(target_dir: &Path, label: &str, args: &[&str]) -> Cmd {
    let exe = built_program(target_dir, "debug", EXPLAIN);
    Cmd::new(label, &exe.to_string_lossy(), args)
}

/// Builds `atlas-explain` (one cargo call).
///
/// # Errors
/// The failure of the build.
pub fn build_explain(runner: &Runner<'_>) -> Result<(), String> {
    runner.run(&Cmd::cargo(
        "build atlas-explain",
        &["build", "--locked", "-p", EXPLAIN],
    ))
}

/// Refuses text that carries the lock-wait line.
///
/// # Errors
/// The path whose text is spoiled.
pub fn guard(path: &str, text: &str) -> Result<(), String> {
    if text.contains(LOCK_LINE) {
        return Err(format!(
            "the generated text of {path} contains the lock-wait line"
        ));
    }
    Ok(())
}

/// Runs the built `atlas-explain` and returns the documents of `groups`. Nothing is written to the
/// repository.
///
/// # Errors
/// The failure of a generator, or a generated text that contains the lock-wait line.
pub fn generate(
    runner: &Runner<'_>,
    target_dir: &Path,
    groups: &[Group],
) -> Result<Vec<Doc>, String> {
    let mut docs = Vec::new();
    if groups.contains(&Group::Errors) {
        let text = runner.capture(&explain_cmd(
            target_dir,
            "atlas-explain --markdown",
            &["--markdown"],
        ))?;
        guard(ERROR_CODES, &text)?;
        docs.push(Doc {
            path: ERROR_CODES.to_string(),
            text,
            exact: false,
        });
        docs.extend(generate_pages(runner, target_dir)?);
    }
    let mut texts = Vec::new();
    if groups.contains(&Group::Settings) {
        texts.push((SETTINGS, "--settings"));
    }
    if groups.contains(&Group::Calls) {
        texts.extend([(ENGINE_CALLS, "--engine-calls"), (C_HEADER, "--c-header")]);
    }
    for (path, flag) in texts {
        let label = format!("atlas-explain {flag}");
        let text = runner.capture(&explain_cmd(target_dir, &label, &[flag]))?;
        guard(path, &text)?;
        docs.push(Doc {
            path: path.to_string(),
            text,
            exact: false,
        });
    }
    Ok(docs)
}

fn generate_pages(runner: &Runner<'_>, target_dir: &Path) -> Result<Vec<Doc>, String> {
    let scratch: PathBuf = target_dir.join("ci").join("regen-pages");
    let _ = std::fs::remove_dir_all(&scratch);
    let arg = scratch.to_string_lossy().into_owned();
    runner.capture(&explain_cmd(
        target_dir,
        "atlas-explain --pages",
        &["--pages", &arg],
    ))?;
    let read = std::fs::read_dir(&scratch)
        .map_err(|e| format!("cannot read {}: {e}", scratch.display()))?;
    let mut names: Vec<String> = read
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    let mut docs = Vec::new();
    for name in names {
        let bytes = std::fs::read(scratch.join(&name))
            .map_err(|e| format!("cannot read generated page {name}: {e}"))?;
        let path = format!("{PAGES_DIR}/{name}");
        let text = lf(&String::from_utf8_lossy(&bytes));
        guard(&path, &text)?;
        docs.push(Doc {
            path,
            text,
            exact: true,
        });
    }
    let _ = std::fs::remove_dir_all(&scratch);
    Ok(docs)
}

/// The stale check the CI steps use.
///
/// # Errors
/// The generator failed, or the files that are stale (with the command that fixes them).
pub fn check(
    runner: &Runner<'_>,
    repo: &Repo,
    target_dir: &Path,
    groups: &[Group],
) -> Result<(), String> {
    let docs = generate(runner, target_dir, groups)?;
    let list = changes(repo, &docs, groups.contains(&Group::Errors));
    if list.is_empty() {
        Ok(())
    } else {
        let names: Vec<&str> = list.iter().map(Change::path).collect();
        Err(format!("stale: {}; run 'atlas-ci regen'", names.join(", ")))
    }
}

/// What the command line asked for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Options {
    /// Print stale files and fail, write nothing.
    pub check: bool,
}

/// Parses the arguments of `regen`.
///
/// # Errors
/// An unknown argument.
pub fn parse_options(rest: &[String]) -> Result<Options, String> {
    let mut options = Options::default();
    for arg in rest {
        match arg.as_str() {
            "--check" => options.check = true,
            other => return Err(format!("unknown argument '{other}'")),
        }
    }
    Ok(options)
}

/// Writes (or, in check mode, only lists) the differences, as report lines.
///
/// # Errors
/// A file that could not be written.
pub fn report_changes(
    repo: &Repo,
    docs: &[Doc],
    prune_pages: bool,
    check_only: bool,
) -> Result<Report, String> {
    let list = changes(repo, docs, prune_pages);
    let mut report = Report::new();
    if check_only {
        for change in &list {
            report.finding(format!("stale: {}", change.path()));
        }
    } else {
        apply(repo, docs, &list)?;
        for change in &list {
            report.note(match change {
                Change::Write(p) => format!("changed: {p}"),
                Change::Remove(p) => format!("removed: {p}"),
            });
        }
    }
    Ok(report)
}

/// The last line of the command.
pub fn summary_line(check: bool, changed: usize) -> String {
    match (check, changed) {
        (_, 0) => "regen: every generated document is current".to_string(),
        (true, n) => format!("regen: {n} stale file(s); run 'atlas-ci regen'"),
        (false, n) => format!("regen: {n} file(s) changed"),
    }
}

/// The `regen` command.
///
/// # Errors
/// Bad arguments, a failed build or generator, an unwritable file.
pub fn run(repo: &Repo, rest: &[String]) -> Result<Report, String> {
    let options = parse_options(rest)?;
    let runner = Runner::new(repo).with_own_temp()?;
    let target_dir = crate::run::fallback_target_dir(repo);
    build_explain(&runner)?;
    let docs = generate(
        &runner,
        &target_dir,
        &[Group::Errors, Group::Settings, Group::Calls],
    )?;
    let mut report = report_changes(repo, &docs, true, options.check)?;
    let changed = report.lines().len();
    report.note(summary_line(options.check, changed));
    Ok(report)
}

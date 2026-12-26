//! The T1 step `script tests`: every `scripts/test_*.py` that T0 does not run already, one
//! process per file, side by side. Until 2026-12-02 only `test_worktrees_prune.py` ran in a tier
//! and the tests of `merge.py`, the most consequential script, ran nowhere (audit F-013).
//!
//! At T1 it runs the tests of the changed scripts only ([`tests_for`]: a changed test file, and
//! every test file that names a changed script or a script that names one); every file when the
//! selection is full or `atlas-ci` is affected, and at every T2 (WF-1, 2026-12-18; until then a
//! change under `scripts/` selected the whole workspace).

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::Path;
use std::time::Instant;

use crate::console::say;
use crate::plan::Ctx;

/// The name of the step.
pub const SCRIPT_TESTS_STEP: &str = "script tests"; // fixed: the step name the docs cite

/// The test files the T0 step `worktree script tests` runs (well under a second), which this step
/// leaves out.
pub const T0_FILES: [&str; 1] = ["scripts/test_worktrees_prune.py"]; // fixed: the T0 step's file

/// The most lines of a failing file's output that the step prints.
const TAIL_LINES: usize = 40; // fixed: enough for a unittest failure and its traceback

/// The test files of the step: `scripts/test_*.py` (not in subfolders), without [`T0_FILES`],
/// sorted, as repository paths.
pub fn files(root: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(root.join("scripts")) else {
        return Vec::new();
    };
    let mut found: Vec<String> = entries
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|name| {
            name.starts_with("test_") && Path::new(name).extension().is_some_and(|e| e == "py")
        })
        .map(|name| format!("scripts/{name}"))
        .filter(|path| !T0_FILES.contains(&path.as_str()))
        .collect();
    found.sort();
    found
}

/// The test files of `sources` (repository path to text of every `scripts/*.py`) that the
/// `changed` paths reach: a changed test file itself, and every test file that names a changed
/// script, or a script that names one, by its file name or its module name.
pub fn tests_for(changed: &[String], sources: &BTreeMap<String, String>) -> Vec<String> {
    let mut reached: BTreeSet<&str> = sources
        .keys()
        .map(String::as_str)
        .filter(|path| changed.iter().any(|c| c == path))
        .collect();
    loop {
        let more: Vec<&str> = sources
            .iter()
            .filter(|(path, text)| {
                !reached.contains(path.as_str())
                    && reached.iter().any(|used| names_script(text, used))
            })
            .map(|(path, _)| path.as_str())
            .collect();
        if more.is_empty() {
            break;
        }
        reached.extend(more);
    }
    reached
        .into_iter()
        .filter(|path| is_test_file(path))
        .map(str::to_string)
        .collect()
}

/// True for `scripts/test_<name>.py`.
fn is_test_file(path: &str) -> bool {
    path.strip_prefix("scripts/")
        .is_some_and(|name| name.starts_with("test_") && crate::select::is_python_script(path))
}

/// True when `text` names the script `path` (`scripts/<stem>.py`) by its file name or imports
/// its module, as a whole word.
fn names_script(text: &str, path: &str) -> bool {
    let Some(file) = path.strip_prefix("scripts/") else {
        return false;
    };
    let stem = file.trim_end_matches(".py");
    let word_at = |hay: &str, needle: &str| {
        hay.match_indices(needle).any(|(at, _)| {
            let before = hay[..at].chars().next_back();
            let after = hay[at + needle.len()..].chars().next();
            let edge = |c: Option<char>| !c.is_some_and(|c| c.is_alphanumeric() || c == '_');
            edge(before) && edge(after)
        })
    };
    word_at(text, file)
        || word_at(text, &format!("import {stem}"))
        || word_at(text, &format!("from {stem} import"))
}

/// The Python sources directly under `scripts/`, by repository path.
fn sources(root: &Path) -> BTreeMap<String, String> {
    let Ok(entries) = std::fs::read_dir(root.join("scripts")) else {
        return BTreeMap::new();
    };
    entries
        .filter_map(Result::ok)
        .filter_map(|e| e.file_name().into_string().ok())
        .map(|name| format!("scripts/{name}"))
        .filter(|path| crate::select::is_python_script(path))
        .filter_map(|path| {
            let text = std::fs::read_to_string(root.join(&path)).ok()?;
            Some((path, text))
        })
        .collect()
}

/// What one file did: its exit, its seconds and its output.
struct Ran {
    file: String,
    passed: bool,
    seconds: f64,
    output: String,
}

fn run_file(root: &Path, file: &str) -> Ran {
    let began = Instant::now();
    let args = ["-I".to_string(), file.to_string()];
    let result = crate::locked::prepare(
        crate::steps::PYTHON,
        &args,
        crate::locked::low_priority_requested(),
    )
    .current_dir(root)
    .output();
    let (passed, output) = match result {
        Ok(out) => (
            out.status.success(),
            format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            ),
        ),
        Err(error) => (
            false,
            format!("cannot start {}: {error}", crate::steps::PYTHON),
        ),
    };
    Ran {
        file: file.to_string(),
        passed,
        seconds: began.elapsed().as_secs_f64(),
        output,
    }
}

/// The step: runs the files side by side and fails naming every file that failed, after the
/// last lines of its output.
///
/// # Errors
/// `failed: <files>` when a test file fails or cannot start.
pub fn step(ctx: &Ctx<'_>, out: &mut dyn Write) -> Result<(), String> {
    let root = ctx.repo.root();
    let list: Vec<String> = match &ctx.plan.scope {
        crate::plan::Scope::Packages(_) => {
            let changed = crate::changes::changed_paths(root, ctx.plan.base.as_deref())?;
            tests_for(&changed, &sources(root))
                .into_iter()
                .filter(|file| !T0_FILES.contains(&file.as_str()))
                .collect()
        }
        _ => files(root),
    };
    if list.is_empty() {
        say(out, "no script test reaches a changed script");
        return Ok(());
    }
    let ran: Vec<Ran> = std::thread::scope(|scope| {
        let handles: Vec<_> = list
            .iter()
            .map(|file| scope.spawn(move || run_file(root, file)))
            .collect();
        handles
            .into_iter()
            .zip(&list)
            .map(|(handle, file)| {
                handle.join().unwrap_or_else(|_| Ran {
                    file: file.clone(),
                    passed: false,
                    seconds: 0.0,
                    output: "the runner thread stopped".to_string(),
                })
            })
            .collect()
    });
    let mut failed = Vec::new();
    for one in &ran {
        let verdict = if one.passed { "ok    " } else { "FAILED" };
        say(
            out,
            &format!("{verdict} {} ({:.1} s)", one.file, one.seconds),
        );
        if !one.passed {
            let lines: Vec<&str> = one.output.lines().collect();
            for line in &lines[lines.len().saturating_sub(TAIL_LINES)..] {
                say(out, &format!("    {line}"));
            }
            failed.push(one.file.as_str());
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!("failed: {}", failed.join(", ")))
    }
}

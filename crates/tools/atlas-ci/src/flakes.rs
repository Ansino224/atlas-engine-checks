//! The flake record: every test a run labelled `unstable` (red, then green on its rerun,
//! [`crate::retry`]) gets one line in `target/ci/flakes.jsonl`; `atlas-ci flakes` counts them per
//! test, so a test is quarantined by name (`scripts/ci-quarantine.txt`) on evidence, not on one red
//! run. The verdict rule does not change: an unstable test still fails its run.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;

use atlas_mcp::Json;

use crate::quarantine::Class;
use crate::repo::Repo;
use crate::report::Report;
use crate::run_report::RunRecord;

/// The record, under the target folder.
pub const FILE: &str = "ci/flakes.jsonl"; // fixed: next to history.jsonl

/// The full name of a rerun test: the step's `<package>::<test>` that ends with it, else the
/// test alone.
fn full_name(test: &str, failed: &[String]) -> String {
    failed
        .iter()
        .find(|name| {
            name.strip_suffix(test)
                .is_some_and(|owner| owner.ends_with("::"))
        })
        .cloned()
        .unwrap_or_else(|| test.to_string())
}

/// Appends one line per unstable test of `run`; the number of lines written.
///
/// # Errors
/// A message when the file cannot be written.
pub fn record(target: &Path, run: &RunRecord) -> Result<usize, String> {
    let mut lines = Vec::new();
    for step in &run.steps {
        for retried in step.retried.iter().filter(|r| r.class == Class::Unstable) {
            let row = Json::Object(vec![
                (
                    "test".to_string(),
                    Json::Str(full_name(&retried.test, &step.failed_tests)),
                ),
                ("step".to_string(), Json::Str(step.name.clone())),
                ("tier".to_string(), Json::Str(run.tier.clone())),
                ("commit".to_string(), Json::Str(run.commit.clone())),
                (
                    "started_unix".to_string(),
                    Json::Int(i64::try_from(run.started_unix).unwrap_or(0)),
                ),
                (
                    "branches".to_string(),
                    Json::Array(run.branches.iter().cloned().map(Json::Str).collect()),
                ),
            ]);
            lines.push(crate::pyjson::dumps(&row));
        }
    }
    if lines.is_empty() {
        return Ok(0);
    }
    let path = target.join(FILE);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|e| format!("cannot open {}: {e}", path.display()))?;
    for line in &lines {
        writeln!(file, "{line}").map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    }
    Ok(lines.len())
}

/// What the record says of one test.
#[derive(Default)]
struct Seen {
    count: usize,
    steps: Vec<String>,
    newest: (i64, String),
}

/// One line per test of the record `text`: how often it was unstable, its steps and the newest
/// commit, most frequent first (then by name). A line that is not a record is skipped.
pub fn listing(text: &str) -> Vec<String> {
    let mut tests: BTreeMap<String, Seen> = BTreeMap::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let Ok(row) = atlas_mcp::parse(line) else {
            continue;
        };
        let word = |key: &str| match row.get(key) {
            Some(Json::Str(s)) => Some(s.clone()),
            _ => None,
        };
        let (Some(name), Some(step)) = (word("test"), word("step")) else {
            continue;
        };
        let started = match row.get("started_unix") {
            Some(Json::Int(at)) => *at,
            _ => 0,
        };
        let seen = tests.entry(name).or_default();
        seen.count += 1;
        if !seen.steps.contains(&step) {
            seen.steps.push(step);
        }
        if started >= seen.newest.0 {
            seen.newest = (started, word("commit").unwrap_or_default());
        }
    }
    let mut rows: Vec<(String, Seen)> = tests.into_iter().collect();
    rows.sort_by(|a, b| b.1.count.cmp(&a.1.count).then_with(|| a.0.cmp(&b.0)));
    rows.into_iter()
        .map(|(test, seen)| {
            format!(
                "{}  {test}  ({}; last {})",
                seen.count,
                seen.steps.join(", "),
                seen.newest.1
            )
        })
        .collect()
}

/// `atlas-ci flakes`: the tests the runs of this checkout found unstable, most frequent first.
///
/// # Errors
/// A message for an argument (it takes none).
pub fn run(repo: &Repo, rest: &[String]) -> Result<Report, String> {
    if let Some(arg) = rest.first() {
        return Err(format!("unknown argument '{arg}' (flakes takes none)"));
    }
    let target = crate::metadata::load(repo)
        .map_or_else(|_| repo.root().join("target"), |m| m.target_directory);
    let text = std::fs::read_to_string(target.join(FILE)).unwrap_or_default();
    let mut report = Report::new();
    let lines = listing(&text);
    if lines.is_empty() {
        report.note("no unstable test recorded");
    }
    for line in lines {
        report.note(&line);
    }
    Ok(report)
}

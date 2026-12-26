//! `atlas-ci coverage`: line coverage of the engine crates, reported per crate (formerly
//! `scripts/coverage.ps1`, audit action Q3).
//!
//! ```text
//! atlas-ci coverage                summary per crate, HTML report in target/llvm-cov/html
//! atlas-ci coverage --floor 70     also fail when a crate is under 70 percent of its lines
//! ```
//!
//! Needs `cargo install cargo-llvm-cov --locked` and `rustup component add llvm-tools-preview`
//! (versions recorded in `docs/archive/audits/quality-scorecard-2026-10-09.md`). Examples and the test files
//! themselves are excluded from the measurement. Crates that need a window, a GPU or the profiler
//! feature to run most of their code (`atlas-platform`, `atlas-profile`; change them with
//! `--exempt a,b`) are exempt from the floor; their number is still printed.

use std::collections::BTreeMap;
use std::fs;

use atlas_mcp::Json;

use crate::repo::Repo;
use crate::report::Report;

/// Files that are not measured: test files, benches and examples (a regular expression for
/// `cargo llvm-cov`).
const IGNORE: &str =
    r"(_tests\.rs|[\\/]tests\.rs|[\\/]tests[\\/]|[\\/]benches[\\/]|[\\/]examples[\\/])"; // fixed: what counts as test code
/// Crates exempt from the floor unless `--exempt` says otherwise.
const DEFAULT_EXEMPT: [&str; 2] = ["atlas-platform", "atlas-profile"]; // fixed: need a window, a GPU or a feature

/// What the command line asks for.
#[derive(Debug, PartialEq)]
pub struct Args {
    /// A crate under this percentage fails (0 never fails).
    pub floor: f64,
    /// Crates exempt from the floor.
    pub exempt: Vec<String>,
}

/// Parses the arguments after `coverage`.
///
/// # Errors
/// A message for an unknown argument or a malformed number.
pub fn parse_args(rest: &[String]) -> Result<Args, String> {
    let mut args = Args {
        floor: 0.0,
        exempt: DEFAULT_EXEMPT.iter().map(|s| (*s).to_string()).collect(),
    };
    let mut iter = rest.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--floor" => {
                let value = iter.next().ok_or("--floor needs a percentage")?;
                let percent: f64 = value
                    .parse()
                    .map_err(|_| format!("--floor needs a number, not '{value}'"))?;
                if !(0.0..=100.0).contains(&percent) {
                    return Err(format!("--floor must be between 0 and 100, not '{value}'"));
                }
                args.floor = percent;
            }
            "--exempt" => {
                let value = iter.next().ok_or("--exempt needs crate names")?;
                args.exempt = value
                    .split(',')
                    .filter(|n| !n.is_empty())
                    .map(str::to_string)
                    .collect();
            }
            other => return Err(format!("unknown argument '{other}'")),
        }
    }
    Ok(args)
}

/// The crate a source file belongs to: the `atlas-...` folder in `crates/<family>/<crate>/`.
pub fn crate_of(filename: &str) -> Option<String> {
    let path = filename.to_ascii_lowercase();
    let is_sep = |c: char| c == '/' || c == '\\';
    for (at, _) in path.match_indices("crates") {
        let rest = &path[at + "crates".len()..];
        let Some(rest) = rest.strip_prefix(is_sep) else {
            continue;
        };
        let family = rest.chars().take_while(char::is_ascii_lowercase).count();
        if family == 0 {
            continue;
        }
        let Some(rest) = rest[family..].strip_prefix(is_sep) else {
            continue;
        };
        let Some(tail) = rest.strip_prefix("atlas-") else {
            continue;
        };
        let name = tail
            .chars()
            .take_while(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '-')
            .count();
        if name > 0 && tail[name..].starts_with(is_sep) {
            return Some(format!("atlas-{}", &tail[..name]));
        }
    }
    None
}

#[expect(clippy::cast_precision_loss, reason = "line counts are far below 2^53")]
fn number(json: Option<&Json>) -> f64 {
    match json {
        Some(Json::Int(n)) => *n as f64,
        Some(Json::Float(f)) => *f,
        _ => 0.0,
    }
}

/// Rounds to one decimal the way `[math]::Round(x, 1)` does (ties to even).
fn one_decimal(value: f64) -> f64 {
    (value * 10.0).round_ties_even() / 10.0 // fixed: one decimal
}

fn line(name: &str, percent: f64, covered: f64, total: f64) -> String {
    format!("{name:<20} {percent:>6}%  ({covered} of {total} lines)")
}

/// Judges the `--summary-only` JSON of `cargo llvm-cov`: one line per crate (by name), the total,
/// and a failure when a non-exempt crate is under the floor.
///
/// # Errors
/// A message when the text is not the expected JSON.
pub fn summarize(json: &str, args: &Args) -> Result<Report, String> {
    let value = atlas_mcp::parse(json).map_err(|e| format!("cannot read the summary: {e:?}"))?;
    let Some(Json::Array(data)) = value.get("data") else {
        return Err("the summary has no 'data' list".to_string());
    };
    let data = data.first().ok_or("the summary 'data' list is empty")?;
    let mut per_crate: BTreeMap<String, (f64, f64)> = BTreeMap::new();
    if let Some(Json::Array(files)) = data.get("files") {
        for file in files {
            let Some(Json::Str(filename)) = file.get("filename") else {
                continue;
            };
            let Some(name) = crate_of(filename) else {
                continue;
            };
            let lines = file.get("summary").and_then(|s| s.get("lines"));
            let entry = per_crate.entry(name).or_insert((0.0, 0.0));
            entry.0 += number(lines.and_then(|l| l.get("covered")));
            entry.1 += number(lines.and_then(|l| l.get("count")));
        }
    }
    let mut report = Report::new();
    let mut low = Vec::new();
    for (name, (covered, total)) in &per_crate {
        let percent = if *total == 0.0 {
            100.0 // fixed: a crate with no lines has nothing uncovered
        } else {
            one_decimal(100.0 * covered / total) // fixed: percent
        };
        report.note(line(name, percent, *covered, *total));
        if percent < args.floor && !args.exempt.contains(name) {
            low.push(format!("{name} {percent}%"));
        }
    }
    let totals = data.get("totals").and_then(|t| t.get("lines"));
    report.note(line(
        "total",
        one_decimal(number(totals.and_then(|t| t.get("percent")))),
        number(totals.and_then(|t| t.get("covered"))),
        number(totals.and_then(|t| t.get("count"))),
    ));
    if !low.is_empty() {
        report.finding(format!(
            "under the floor of {} percent: {}",
            args.floor,
            low.join(", ")
        ));
    }
    Ok(report)
}

fn cargo(repo: &Repo, args: &[&str]) -> Result<bool, String> {
    crate::quiet::command("cargo")
        .args(args)
        .current_dir(repo.root())
        .status()
        .map(|s| s.success())
        .map_err(|e| format!("cannot start cargo: {e}"))
}

/// The `coverage` command.
///
/// # Errors
/// A message for bad arguments, a failing `cargo llvm-cov` or an unreadable summary.
pub fn run(repo: &Repo, rest: &[String]) -> Result<Report, String> {
    let args = parse_args(rest)?;
    let json = repo.path("target/llvm-cov/summary.json");
    if let Some(folder) = json.parent() {
        fs::create_dir_all(folder)
            .map_err(|e| format!("cannot create {}: {e}", folder.display()))?;
    }
    let output = json.to_string_lossy().to_string();
    if !cargo(
        repo,
        &[
            "llvm-cov",
            "--workspace",
            "--exclude-from-report",
            "example-*",
            "--ignore-filename-regex",
            IGNORE,
            "--json",
            "--summary-only",
            "--output-path",
            &output,
        ],
    )? {
        return Err("cargo llvm-cov failed".to_string());
    }
    // The HTML report is a convenience; its failure does not change the verdict.
    let _ = cargo(
        repo,
        &[
            "llvm-cov",
            "report",
            "--ignore-filename-regex",
            IGNORE,
            "--html",
        ],
    );
    let text = fs::read_to_string(&json).map_err(|e| format!("cannot read the summary: {e}"))?;
    summarize(&text, &args)
}

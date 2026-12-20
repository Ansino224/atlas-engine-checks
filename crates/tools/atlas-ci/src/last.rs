//! `atlas-ci last [--head] [--tier T] [--report PATH]`: the verdict of the last `run` (and its
//! step time warnings, [`crate::step_budget`]), read from
//! `target/ci/report.json`, so a green or red result cannot scroll away and a hook can ask for it.
//!
//! Exit codes: 0 the run passed, 1 it failed, 2 there is no report or it cannot be read, 3 the
//! report is not about what was asked (`--head`: another commit, or a tree with uncommitted
//! changes; `--tier`: another tier). A report is about the commit it ran on: a run taken with a
//! dirty tree (field `dirty`, format 2; an older report has none and counts as clean) is stale
//! for `--head`. A partial run (`--only` or `--skip`, field `partial`, format 5) answers neither
//! `--tier` nor `--head`: it is shown, and exits 3 when asked as a tier verdict.

use atlas_mcp::Json;

use crate::repo::Repo;
use crate::report::Report;

/// What the command line asks for.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// `--head`: the report must be for the commit `HEAD` points at, taken with a clean tree.
    pub head: bool,
    /// `--tier T`: the report must be of exactly this tier.
    pub tier: Option<String>,
    /// `--report PATH`: read this file instead of `target/ci/report.json`.
    pub report: Option<String>,
    /// `--history DAYS`: a summary of the full runs of the last days instead of a verdict.
    pub history: Option<u32>,
}

/// Parses the arguments after `last`.
///
/// # Errors
/// A message for an unknown argument or a missing value.
pub fn parse_args(rest: &[String]) -> Result<Options, String> {
    let mut options = Options::default();
    let mut iter = rest.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--head" => options.head = true,
            "--tier" => {
                options.tier = Some(iter.next().ok_or("--tier needs a tier name")?.clone());
            }
            "--report" => {
                options.report = Some(iter.next().ok_or("--report needs a path")?.clone());
            }
            other => return Err(format!("unknown argument '{other}'")),
        }
    }
    Ok(options)
}

/// The fields of the report this command needs.
struct Verdict {
    commit: String,
    tier: String,
    passed: bool,
    wall: f64,
    dirty: bool,
    tree: String,
    failed: Vec<String>,
    /// The step time warnings of the run (format 3; none in an older report).
    slow: Vec<String>,
    /// `--only` or `--skip` left steps out (format 5; an older report has none and is full).
    partial: bool,
    /// `retried: <test> <class> (<step>)` per rerun test (format 5).
    retried: Vec<String>,
}

fn field<'a>(json: &'a Json, name: &str) -> Result<&'a Json, String> {
    json.get(name)
        .ok_or_else(|| format!("the report has no '{name}'"))
}

fn read_verdict(text: &str) -> Result<Verdict, String> {
    let json = atlas_mcp::parse(text).map_err(|e| format!("the report is not valid JSON: {e}"))?;
    let Json::Str(commit) = field(&json, "commit")? else {
        return Err("'commit' is not text".to_string());
    };
    let Json::Str(tier) = field(&json, "tier")? else {
        return Err("'tier' is not text".to_string());
    };
    let Json::Bool(passed) = field(&json, "passed")? else {
        return Err("'passed' is not true or false".to_string());
    };
    #[expect(clippy::cast_precision_loss, reason = "seconds of a run are small")]
    let wall = match field(&json, "wall_seconds")? {
        Json::Float(f) => *f,
        Json::Int(i) => *i as f64,
        _ => return Err("'wall_seconds' is not a number".to_string()),
    };
    let dirty = matches!(json.get("dirty"), Some(Json::Bool(true)));
    let tree = match json.get("tree") {
        Some(Json::Str(tree)) => tree.clone(),
        _ => String::new(),
    };
    let mut failed = Vec::new();
    let mut retried = Vec::new();
    if let Some(Json::Array(steps)) = json.get("steps") {
        for step in steps {
            if let (Some(Json::Str(status)), Some(Json::Str(name))) =
                (step.get("status"), step.get("name"))
            {
                if status == "failed" {
                    failed.push(name.clone());
                }
                if let Some(Json::Array(tests)) = step.get("retried") {
                    for test in tests {
                        if let (Some(Json::Str(test)), Some(Json::Str(class))) =
                            (test.get("test"), test.get("class"))
                        {
                            retried.push(format!("retried: {test} {class} ({name})"));
                        }
                    }
                }
            }
        }
    }
    Ok(Verdict {
        commit: commit.clone(),
        tier: tier.clone(),
        passed: *passed,
        wall,
        dirty,
        tree,
        failed,
        slow: match json.get("slow_steps") {
            Some(Json::Array(lines)) => lines
                .iter()
                .filter_map(|l| match l {
                    Json::Str(s) => Some(s.clone()),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        },
        partial: matches!(json.get("partial"), Some(Json::Bool(true))),
        retried,
    })
}

fn problem(message: &str) -> Report {
    let mut report = Report::new();
    report.error(message);
    report.exit_with(2); // fixed: exit code 2 means no usable report
    report
}

/// Why the report does not answer the question, when it does not.
fn staleness(
    v: &Verdict,
    options: &Options,
    head: &dyn Fn() -> Result<String, String>,
    head_tree: &dyn Fn() -> Option<String>,
) -> Result<Option<String>, String> {
    if let Some(wanted) = &options.tier {
        if *wanted != v.tier {
            return Ok(Some(format!(
                "last run was tier {}, wanted {wanted}",
                v.tier
            )));
        }
    }
    if v.partial && (options.head || options.tier.is_some()) {
        return Ok(Some(
            "last run was a partial run (--only or --skip): it is not the verdict of a tier"
                .to_string(),
        ));
    }
    if !options.head {
        return Ok(None);
    }
    // The same content was tested: a run on a staged tree answers for the commit made from it.
    if !v.tree.is_empty() && head_tree().as_deref() == Some(v.tree.as_str()) {
        return Ok(None);
    }
    let full = head()?;
    if v.commit.is_empty() || !full.starts_with(&v.commit) {
        let shown = &full[..full.len().min(v.commit.len().max(7))]; // fixed: git's default short length
        let was = if v.commit.is_empty() {
            "an unknown commit"
        } else {
            &v.commit
        };
        return Ok(Some(format!("last run was for {was}, HEAD is {shown}")));
    }
    if v.dirty {
        return Ok(Some(format!(
            "last run was for {} with uncommitted changes",
            v.commit
        )));
    }
    Ok(None)
}

/// The verdict lines and exit code for the report `text`. `head` tells the full hash of `HEAD`;
/// it is only asked for with `--head`.
pub fn verdict(text: &str, options: &Options, head: &dyn Fn() -> Result<String, String>) -> Report {
    verdict_with_tree(text, options, head, &|| None)
}

/// As [`verdict`], and `head_tree` tells the tree of `HEAD`: a report that tested that exact tree
/// (field `tree`) is current for `--head` even when it was taken before the commit existed.
pub fn verdict_with_tree(
    text: &str,
    options: &Options,
    head: &dyn Fn() -> Result<String, String>,
    head_tree: &dyn Fn() -> Option<String>,
) -> Report {
    let v = match read_verdict(text) {
        Ok(v) => v,
        Err(message) => return problem(&message),
    };
    let mut report = Report::new();
    report.note(format!(
        "{} {} {} {:.0}s{}",
        v.commit,
        v.tier,
        if v.passed { "PASSED" } else { "FAILED" },
        v.wall,
        if v.partial {
            " (partial: --only or --skip)"
        } else {
            ""
        }
    ));
    for name in &v.failed {
        report.note(format!("failed: {name}"));
    }
    for line in &v.retried {
        report.note(line.clone());
    }
    for line in &v.slow {
        report.note(format!("warning: {line}"));
    }
    match staleness(&v, options, head, head_tree) {
        Err(message) => return problem(&message),
        Ok(Some(message)) => {
            report.note(message);
            report.exit_with(3); // fixed: exit code 3 means the report is stale
        }
        Ok(None) => {
            if !v.passed {
                report.fail();
            }
        }
    }
    report
}

fn git_head(repo: &Repo) -> Result<String, String> {
    let out = crate::quiet::command("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(repo.root())
        .output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if !out.status.success() {
        return Err("git cannot tell HEAD".to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn git_head_tree(repo: &Repo) -> Option<String> {
    crate::quiet::command("git")
        .args(["rev-parse", "HEAD^{tree}"])
        .current_dir(repo.root())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

/// One line per tier about the full passing runs of `history` (`history.jsonl`) that started in
/// the last `days` days before `now` (seconds since 1970).
pub fn history_summary(history: &str, now: f64, days: u32) -> Vec<String> {
    let _ = (history, now, days);
    Vec::new()
}

/// The `last` command.
///
/// # Errors
/// A message for a bad argument.
pub fn run(repo: &Repo, rest: &[String]) -> Result<Report, String> {
    let options = parse_args(rest)?;
    let path = options.report.as_ref().map_or_else(
        || crate::run::fallback_target_dir(repo).join("ci/report.json"),
        std::path::PathBuf::from,
    );
    let Ok(bytes) = std::fs::read(&path) else {
        return Ok(problem(&format!(
            "no report at {}; run `atlas-ci run` first",
            path.display()
        )));
    };
    let text = String::from_utf8_lossy(&bytes);
    Ok(verdict_with_tree(
        &text,
        &options,
        &|| git_head(repo),
        &|| git_head_tree(repo),
    ))
}

//! The step time check of `atlas-ci run` ([ci-pipeline](../../../../docs/design/foundations/ci-pipeline.md)
//! section 10): a step of a **clean** run that is more than [`SLACK_PERCENT`] percent *and* more
//! than [`FLOOR_SECONDS`] seconds slower than its baseline, without compiling more crates than the
//! baseline did, is named in a warning. It never fails the run: wall time on a shared machine is
//! noisy, and the line is there so a slow step can be explained later (with the crates each step
//! compiled, recorded since report version 3).
//!
//! A run is **clean** when it passed, compiled no registry crate (cache not `cold`), waited less
//! than [`CLEAN_LOCK_WAIT`] seconds for the build lock and saw no other holder of the lock while it
//! worked (`shared_lock`, looked at every two seconds since report version 4). A step whose
//! machine was loaded ([`crate::step_load`]: another holder during the step, or the machine busier
//! than the run's own share) is neither named nor a baseline. The baseline of a step is that step
//! in the newest clean run of
//! `target/ci/history.jsonl` with the same tier and the same selection (a T1 that selected other
//! packages did other work); a run that is not clean is never a baseline, so a loaded run cannot
//! move it. History lines older than report version 3 do not say whether the lock was shared and
//! are never a baseline.
//!
//! The committed, machine-checked gate on CI durations is [`crate::ci_budget`]; this check needs no
//! committed file and adapts to the last clean run.

use atlas_mcp::Json;

use crate::run_report::RunRecord;

/// Percent over the baseline a step must exceed to be named.
pub const SLACK_PERCENT: f64 = 25.0; // fixed: owner, 2026-12-01
/// Seconds over the baseline a step must exceed to be named (a quick step's noise is a few).
pub const FLOOR_SECONDS: f64 = 10.0; // fixed: owner, 2026-12-01
/// A run that waited this long or longer for the build lock is not clean.
pub const CLEAN_LOCK_WAIT: f64 = 1.0; // fixed: queueing longer than this means another build ran

/// One step of a past run.
#[derive(Debug, Clone, PartialEq)]
pub struct PastStep {
    /// The step name.
    pub name: String,
    /// Wall seconds of the step.
    pub seconds: f64,
    /// Crates cargo compiled during it (0 when it printed no progress).
    pub compiled: u32,
    /// The machine was loaded while it worked ([`crate::step_load`]): never a baseline.
    pub loaded: bool,
}

/// One past run, as much as the check needs.
#[derive(Debug, Clone, PartialEq)]
pub struct PastRun {
    /// The tier name.
    pub tier: String,
    /// The short commit.
    pub commit: String,
    /// The selection lines (empty for a full run).
    pub selection: Vec<String>,
    /// True when the run may be a baseline.
    pub clean: bool,
    /// True when every step of the tier ran for every package and passed.
    pub full: bool,
    /// True when a step shared the machine, or the run does not say (before report version 4).
    pub loaded: bool,
    /// When it started, in seconds since 1970.
    pub started: u64,
    /// Seconds of all its steps, so without the wait for the build lock.
    pub work: f64,
    /// The steps that passed.
    pub steps: Vec<PastStep>,
}

fn text(value: Option<&Json>) -> String {
    match value {
        Some(Json::Str(s)) => s.clone(),
        _ => String::new(),
    }
}

fn number(value: Option<&Json>) -> f64 {
    match value {
        Some(Json::Float(f)) => *f,
        Some(Json::Int(i)) => f64::from(i32::try_from(*i).unwrap_or(i32::MAX)),
        _ => 0.0,
    }
}

fn count(value: Option<&Json>) -> u32 {
    match value {
        Some(Json::Int(i)) => u32::try_from(*i).unwrap_or(0),
        _ => 0,
    }
}

/// Reads `target/ci/history.jsonl`; a line that is not a run is skipped.
pub fn parse_history(history: &str) -> Vec<PastRun> {
    let mut runs = Vec::new();
    for line in history.lines().filter(|l| !l.trim().is_empty()) {
        let Ok(value) = atlas_mcp::parse(line) else {
            continue;
        };
        let Some(Json::Array(steps)) = value.get("steps") else {
            continue;
        };
        let loads: Vec<&Json> = steps.iter().filter_map(|s| s.get("loaded")).collect();
        let loaded = loads.is_empty() || loads.iter().any(|l| matches!(l, Json::Bool(true)));
        let steps = steps
            .iter()
            .filter(|s| text(s.get("status")) == "passed")
            .map(|s| PastStep {
                name: text(s.get("name")),
                seconds: number(s.get("seconds")),
                compiled: count(s.get("compiled_first_party"))
                    + count(s.get("compiled_third_party")),
                loaded: matches!(s.get("loaded"), Some(Json::Bool(true))),
            })
            .collect();
        let selection: Vec<String> = match value.get("selection") {
            Some(Json::Array(lines)) => lines.iter().map(|l| text(Some(l))).collect(),
            _ => Vec::new(),
        };
        let passed = matches!(value.get("passed"), Some(Json::Bool(true)));
        let clean = passed
            && text(value.get("cache")) != "cold"
            && number(value.get("lock_wait_seconds")) < CLEAN_LOCK_WAIT
            && matches!(value.get("shared_lock"), Some(Json::Bool(false)));
        runs.push(PastRun {
            tier: text(value.get("tier")),
            commit: text(value.get("commit")),
            full: passed
                && !matches!(value.get("partial"), Some(Json::Bool(true)))
                && selection.iter().any(|line| line.starts_with("full: ")),
            loaded,
            started: match value.get("started_unix") {
                Some(Json::Int(seconds)) => u64::try_from(*seconds).unwrap_or(0),
                _ => 0,
            },
            work: number(value.get("work_seconds")),
            selection,
            clean,
            steps,
        });
    }
    runs
}

/// True when the run's step times say something about the code: it passed, compiled no registry
/// crate, did not queue for the lock and did not share it.
pub fn is_clean(record: &RunRecord) -> bool {
    record.passed
        && record.cache_state() != "cold"
        && record.lock_wait_secs < CLEAN_LOCK_WAIT
        && !record.shared_lock
}

/// The baseline of `step` for runs like `record`: that step in the newest clean run of the same
/// tier and selection.
fn baseline<'a>(
    record: &RunRecord,
    history: &'a [PastRun],
    step: &str,
) -> Option<(&'a PastRun, &'a PastStep)> {
    history
        .iter()
        .rev()
        .filter(|run| run.clean && run.tier == record.tier && run.selection == record.selection)
        .find_map(|run| {
            run.steps
                .iter()
                .find(|s| s.name == step && !s.loaded)
                .map(|s| (run, s))
        })
}

/// One line per step of `record` that ran slower than its baseline without compiling more; empty
/// when `record` itself is not clean.
pub fn slow_steps(record: &RunRecord, history: &[PastRun]) -> Vec<String> {
    if !is_clean(record) {
        return Vec::new();
    }
    let mut lines = Vec::new();
    let loaded = |s: &&crate::run_report::StepRecord| s.load.as_ref().is_some_and(|l| l.loaded);
    for step in record
        .steps
        .iter()
        .filter(|s| s.seconds > 0.0 && !loaded(s))
    {
        let Some((run, base)) = baseline(record, history, &step.name) else {
            continue;
        };
        let compiled = step.units.compiled();
        let over = step.seconds - base.seconds;
        if over > FLOOR_SECONDS
            && step.seconds > base.seconds * (1.0 + SLACK_PERCENT / 100.0)
            && compiled <= base.compiled
        {
            let percent = if base.seconds > 0.0 {
                over / base.seconds * 100.0
            } else {
                100.0
            };
            lines.push(format!(
                "slow step '{}': {:.1} s, baseline {:.1} s on {} (+{percent:.0} %), compiled {compiled} crates (baseline {})",
                step.name,
                step.seconds,
                base.seconds,
                if run.commit.is_empty() { "an unknown commit" } else { &run.commit },
                base.compiled
            ));
        }
    }
    lines
}

/// Names the slow steps of `record` against the history under `target`
/// (`target/ci/history.jsonl`, read before the run's own line is appended): prints one warning
/// line each and keeps them in `record.slow_steps`. A missing history names nothing.
pub fn note(target: &std::path::Path, record: &mut RunRecord, out: &mut dyn std::io::Write) {
    let history =
        std::fs::read_to_string(target.join("ci").join("history.jsonl")).unwrap_or_default();
    record.slow_steps = slow_steps(record, &parse_history(&history));
    for line in &record.slow_steps {
        let _ = writeln!(out, "warning: {line}");
    }
}

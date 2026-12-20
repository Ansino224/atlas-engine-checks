//! `atlas-ci ci-budget`: the duration regression gate of the CI itself
//! ([ci-pipeline](../../../../docs/design/foundations/ci-pipeline.md) section 10), the same
//! pattern as the benchmark and build-time gates.
//!
//! Every `atlas-ci run` appends one line to `target/ci/history.jsonl` (see
//! [`crate::run_report`]). The gate takes the last `--runs` (default 3) runs of a tier that
//! **passed with a warm cache**, keeps for every step its **fastest** time (the least disturbed
//! run, as the benchmark gate does) and compares it with the committed baseline
//! `scripts/ci-budget.json`. A step regresses when it is more than `slack_percent` over the
//! baseline *and* more than `floor_seconds` over it (a fraction of a second on a quick step is
//! noise). Lock wait is never part of a step time. The baseline holds the machine it was taken
//! on; the gate refuses to compare on another machine unless `--force`.
//!
//! `--update` writes the baseline for the tier from the same runs: run it on the reference
//! machine, idle, after at least `--runs` warm passing runs.

use std::collections::BTreeMap;

use atlas_mcp::Json;

use crate::pyjson;
use crate::repo::Repo;
use crate::report::Report;
use crate::tier::Tier;

/// The committed baseline.
pub const BASELINE: &str = "scripts/ci-budget.json"; // fixed: the committed baseline file
/// Percent over the baseline that counts as a regression (the build-time gate uses 30 as well).
pub const SLACK_PERCENT: f64 = 30.0; // fixed: same slack as the build-time gate
/// Seconds over the baseline below which a step never regresses (timer and scheduling noise).
pub const FLOOR_SECONDS: f64 = 2.0; // fixed: noise of a shared machine on a quick step
/// How many recent runs the fastest time is taken from.
pub const DEFAULT_RUNS: usize = 3; // fixed: enough to drop one disturbed run

/// One recorded run, as much as the gate needs.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    /// `t0` to `t3`.
    pub tier: String,
    /// `cold`, `partial`, `warm` or `unknown`.
    pub cache: String,
    /// True when no step failed.
    pub passed: bool,
    /// Seconds per step that ran.
    pub steps: Vec<(String, f64)>,
    /// Sum of the step seconds.
    pub work: f64,
}

fn text_of(value: Option<&Json>) -> String {
    match value {
        Some(Json::Str(s)) => s.clone(),
        _ => String::new(),
    }
}

fn number_of(value: Option<&Json>) -> f64 {
    match value {
        Some(Json::Float(f)) => *f,
        Some(Json::Int(i)) => f64::from(i32::try_from(*i).unwrap_or(i32::MAX)),
        _ => 0.0,
    }
}

/// Reads the history file; lines that are not a run are skipped.
pub fn parse_history(text: &str) -> Vec<Run> {
    let mut runs = Vec::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let Ok(value) = atlas_mcp::parse(line) else {
            continue;
        };
        let Some(Json::Array(steps)) = value.get("steps") else {
            continue;
        };
        let steps = steps
            .iter()
            .filter(|s| text_of(s.get("status")) == "passed")
            .map(|s| (text_of(s.get("name")), number_of(s.get("seconds"))))
            .collect();
        runs.push(Run {
            tier: text_of(value.get("tier")),
            cache: text_of(value.get("cache")),
            passed: matches!(value.get("passed"), Some(Json::Bool(true))),
            steps,
            work: number_of(value.get("work_seconds")),
        });
    }
    runs
}

/// The last `count` runs of `tier` that passed with a warm cache, oldest first.
pub fn usable<'a>(runs: &'a [Run], tier: &str, count: usize) -> Vec<&'a Run> {
    let mut chosen: Vec<&Run> = runs
        .iter()
        .rev()
        .filter(|r| r.tier == tier && r.passed && r.cache == "warm")
        .take(count)
        .collect();
    chosen.reverse();
    chosen
}

/// For every step the fastest time among the runs, and the fastest total.
pub fn fastest(runs: &[&Run]) -> (BTreeMap<String, f64>, f64) {
    let mut steps: BTreeMap<String, f64> = BTreeMap::new();
    for run in runs {
        for (name, seconds) in &run.steps {
            let slot = steps.entry(name.clone()).or_insert(*seconds);
            if *seconds < *slot {
                *slot = *seconds;
            }
        }
    }
    let total = runs.iter().map(|r| r.work).fold(f64::INFINITY, f64::min);
    (steps, if total.is_finite() { total } else { 0.0 })
}

/// True when `now` is a regression against `base`.
pub fn regressed(base: f64, now: f64, slack_percent: f64, floor: f64) -> bool {
    now > base * (1.0 + slack_percent / 100.0) && now - base > floor
}

/// The committed numbers for one tier.
#[derive(Debug, Clone, PartialEq)]
pub struct TierBudget {
    /// Seconds per step.
    pub steps: BTreeMap<String, f64>,
    /// Seconds of the whole run.
    pub total: f64,
}

/// The messages for every step (and the total) that regressed, and notes for steps with no
/// baseline.
pub fn compare(
    budget: &TierBudget,
    now: &BTreeMap<String, f64>,
    total_now: f64,
    slack_percent: f64,
    floor: f64,
) -> (Vec<String>, Vec<String>) {
    let mut regressions = Vec::new();
    let mut notes = Vec::new();
    for (name, seconds) in now {
        match budget.steps.get(name) {
            Some(base) if regressed(*base, *seconds, slack_percent, floor) => {
                regressions.push(format!(
                    "{name}: {seconds:.1} s against {base:.1} s ({:+.0} percent, limit {slack_percent:.0} percent and {floor:.0} s)",
                    (seconds / base - 1.0) * 100.0
                ));
            }
            Some(_) => {}
            None => notes.push(format!(
                "{name}: no baseline ({seconds:.1} s); run --update"
            )),
        }
    }
    if regressed(budget.total, total_now, slack_percent, floor) {
        regressions.push(format!(
            "total: {total_now:.1} s against {:.1} s",
            budget.total
        ));
    }
    (regressions, notes)
}

/// The machine this runs on: host name and thread count.
pub fn machine_id() -> String {
    let host = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "unknown-host".to_string());
    let threads = std::thread::available_parallelism().map_or(0, std::num::NonZeroUsize::get);
    format!("{host}/{threads}-threads")
}

/// The baseline document as written to disk.
pub fn baseline_json(machine: &str, tiers: &BTreeMap<String, TierBudget>) -> Json {
    let tier_fields = tiers
        .iter()
        .map(|(tier, budget)| {
            let steps = budget
                .steps
                .iter()
                .map(|(n, s)| (n.clone(), Json::Float(pyjson::round_to(*s, 1))))
                .collect();
            (
                tier.clone(),
                Json::Object(vec![
                    ("steps".to_string(), Json::Object(steps)),
                    (
                        "total".to_string(),
                        Json::Float(pyjson::round_to(budget.total, 1)),
                    ),
                ]),
            )
        })
        .collect();
    Json::Object(vec![
        ("machine".to_string(), Json::Str(machine.to_string())),
        ("slack_percent".to_string(), Json::Float(SLACK_PERCENT)),
        ("floor_seconds".to_string(), Json::Float(FLOOR_SECONDS)),
        ("tiers".to_string(), Json::Object(tier_fields)),
    ])
}

/// Reads the baseline: the machine and the budget of every tier.
///
/// # Errors
/// A message when the text is not a baseline.
pub fn parse_baseline(text: &str) -> Result<(String, BTreeMap<String, TierBudget>), String> {
    let value = atlas_mcp::parse(text).map_err(|e| format!("{BASELINE}: {e:?}"))?;
    let machine = text_of(value.get("machine"));
    let Some(Json::Object(tiers)) = value.get("tiers") else {
        return Err(format!("{BASELINE}: no 'tiers' object"));
    };
    let mut result = BTreeMap::new();
    for (tier, body) in tiers {
        let mut steps = BTreeMap::new();
        if let Some(Json::Object(list)) = body.get("steps") {
            for (name, seconds) in list {
                steps.insert(name.clone(), number_of(Some(seconds)));
            }
        }
        result.insert(
            tier.clone(),
            TierBudget {
                steps,
                total: number_of(body.get("total")),
            },
        );
    }
    Ok((machine, result))
}

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
pub struct Args {
    /// The tier to judge.
    pub tier: Tier,
    /// How many recent runs.
    pub runs: usize,
    /// Write the baseline instead of comparing.
    pub update: bool,
    /// Compare or update even on another machine.
    pub force: bool,
}

/// Parses the arguments.
///
/// # Errors
/// A message for an unknown argument or a bad value.
pub fn parse_args(rest: &[String]) -> Result<Args, String> {
    let mut args = Args {
        tier: Tier::T2,
        runs: DEFAULT_RUNS,
        update: false,
        force: false,
    };
    let mut iter = rest.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--update" => args.update = true,
            "--force" => args.force = true,
            "--tier" => args.tier = Tier::parse(iter.next().ok_or("--tier needs a tier")?)?,
            "--runs" => {
                let value = iter.next().ok_or("--runs needs a number")?;
                args.runs = value
                    .parse()
                    .ok()
                    .filter(|n| *n > 0)
                    .ok_or_else(|| format!("--runs needs a positive number, got '{value}'"))?;
            }
            other => {
                return Err(format!(
                    "unknown argument '{other}' (use --tier, --runs, --update or --force)"
                ))
            }
        }
    }
    Ok(args)
}

/// The command entry point.
///
/// # Errors
/// A message when there is not enough history, the baseline is unreadable or the machine is not
/// the reference machine.
pub fn run(repo: &Repo, rest: &[String]) -> Result<Report, String> {
    let args = parse_args(rest)?;
    let target = crate::run::fallback_target_dir(repo);
    let history =
        std::fs::read_to_string(target.join("ci").join("history.jsonl")).map_err(|_| {
            "no history yet: run 'atlas-ci run' first (target/ci/history.jsonl)".to_string()
        })?;
    let runs = parse_history(&history);
    let chosen = usable(&runs, args.tier.name(), args.runs);
    if chosen.len() < args.runs {
        return Err(format!(
            "need {} warm passing runs of {} in the history, found {}; run it again",
            args.runs,
            args.tier,
            chosen.len()
        ));
    }
    let (now, total_now) = fastest(&chosen);
    let machine = machine_id();
    let mut report = Report::new();
    let existing = if repo.is_file(BASELINE) {
        Some(parse_baseline(&repo.read_text(BASELINE)?)?)
    } else {
        None
    };
    if let Some((reference, _)) = &existing {
        if *reference != machine && !args.force {
            return Err(format!(
                "the baseline is for '{reference}', this is '{machine}'; the gate compares only on the reference machine (use --force to override)"
            ));
        }
    }
    if args.update {
        let mut tiers = existing.map(|(_, t)| t).unwrap_or_default();
        tiers.insert(
            args.tier.name().to_string(),
            TierBudget {
                steps: now,
                total: total_now,
            },
        );
        let mut text = pyjson::dump_pretty(&baseline_json(&machine, &tiers));
        text.push('\n');
        std::fs::write(repo.path(BASELINE), text)
            .map_err(|e| format!("cannot write {BASELINE}: {e}"))?;
        report.note(format!(
            "{BASELINE}: {} baseline written from the fastest of {} runs ({total_now:.1} s)",
            args.tier, args.runs
        ));
        return Ok(report);
    }
    let Some((_, tiers)) = existing else {
        return Err(format!(
            "{BASELINE} does not exist: run with --update on the reference machine"
        ));
    };
    let Some(budget) = tiers.get(args.tier.name()) else {
        return Err(format!(
            "{BASELINE} has no baseline for {}: run with --update",
            args.tier
        ));
    };
    let (regressions, notes) = compare(budget, &now, total_now, SLACK_PERCENT, FLOOR_SECONDS);
    for note in notes {
        report.warn(&note);
    }
    for line in &regressions {
        report.finding(format!("regression: {line}"));
    }
    report.note(format!(
        "ci-budget {}: {} steps compared, total {total_now:.1} s against {:.1} s, {} regressions",
        args.tier,
        now.len(),
        budget.total,
        regressions.len()
    ));
    Ok(report)
}

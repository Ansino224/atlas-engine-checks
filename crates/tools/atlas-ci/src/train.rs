//! `atlas-ci train`: up to [`MAX_BATCH`] finished branches merged into one temporary branch from
//! `main`, **one** T2 on its head, and an exact blame when it is red (WF-1, 2026-12-18; the
//! [research](../../../../docs/design/strategy/research/fast-merge-workflows-2026-12-18.md),
//! ranked change 1).
//!
//! This module is the logic, with every side effect behind [`Host`] (the real one is
//! [`crate::train_host`]):
//!
//! 1. **Plan** ([`plan_groups`]): branches are taken in the order given, at most four to a train; a
//!    branch whose change reaches every build or the gate itself ([`never_batch_reason`]: the root
//!    manifest or lock, `.cargo`, the toolchain, the CI tool, a base crate) runs alone.
//! 2. **Gate**: the train merges each branch (one merge commit each, first parent the train),
//!    regenerates the generated files, and runs one T2 on its head. Green lands it: `main` moves
//!    to the train by a fast-forward. Nothing is pushed.
//! 3. **Blame** ([`run_group`]): on red, the failed step's verdict gives the cause class
//!    ([`Verdict::cause`]). Only a `real` failure is bisected: an `unstable` one reruns the step
//!    once at the head (green there: a flake, nobody is blamed and nothing lands, red stays red;
//!    red again: real), `tooling` and `budget` stop with the class. The suspects are the branches
//!    whose change selects the failing test's package ([`crate::select`], the reverse
//!    dependencies of `cargo metadata`); the probes run **only the failed step**, at its own tier
//!    with its selection against `main`, on the first-parent merge commits ([`find_culprit`],
//!    suspects first, then a binary search). The culprit is dropped and the rest gets one more T2.
//!
//! The line `culprit: <branch>, step <step>, test <test>, cause <class>` is printed and recorded.

use crate::select::{is_ci_package, ExtraInput, Selection, Workspace};
use crate::tier::Tier;

/// The most branches in one train (the research's estimate: four saves most of the T2 time, eight
/// little more while a package waits for seven others).
pub const MAX_BATCH: usize = 4; // fixed: research section 2.3

/// Crates most of the workspace depends on: a change to one of them never shares a train.
pub const BASE_CRATES: [&str; 4] = ["atlas-core", "atlas-ecs", "atlas-format", "atlas-scene"]; // fixed: the base crates of the merge rule (.claude/commands/merge.md)

/// Root files and folders whose change reaches every build.
const NEVER_BATCH_PATHS: [&str; 5] = [
    "Cargo.toml",
    "Cargo.lock",
    "rust-toolchain.toml",
    ".cargo/",
    ".github/",
]; // fixed: the build configuration of every package

/// One branch that asks to merge.
#[derive(Debug, Clone)]
pub struct Candidate {
    /// The branch name.
    pub branch: String,
    /// The paths it changed against the base.
    pub changed: Vec<String>,
    /// The packages its change reaches (the T1 selection of the change alone).
    pub selection: Selection,
    /// Why it never shares a train, if it does not.
    pub never_batch: Option<String>,
}

impl Candidate {
    /// The candidate for `changed` paths in `ws`.
    pub fn new(branch: &str, changed: Vec<String>, ws: &Workspace, extras: &[ExtraInput]) -> Self {
        let selection = crate::select::select(&changed, ws, extras, &[]);
        let never_batch = never_batch_reason(&changed, ws);
        Self {
            branch: branch.to_string(),
            changed,
            selection,
            never_batch,
        }
    }

    /// True when its change can explain a failure of `package` (`None`: a failure without a
    /// package, which any change that reaches a package or the whole run can explain).
    pub fn suspect_for(&self, package: Option<&str>) -> bool {
        match (package, &self.selection) {
            (_, Selection::Full(_)) => true,
            (Some(name), selection) => selection.contains(name),
            (None, Selection::Packages(set)) => !set.is_empty(),
        }
    }
}

/// Why a change never shares a train: the first changed path that reaches every build or the
/// gate itself, with the reason.
pub fn never_batch_reason(changed: &[String], ws: &Workspace) -> Option<String> {
    changed.iter().find_map(|path| {
        if let Some(root) = NEVER_BATCH_PATHS
            .iter()
            .find(|p| path == *p || (p.ends_with('/') && path.starts_with(*p)))
        {
            return Some(format!("{path} changed ({root} reaches every build)"));
        }
        let package = ws.package_of(path)?;
        if is_ci_package(&package.name) {
            Some(format!("{path} changed (atlas-ci is the gate itself)"))
        } else if BASE_CRATES.contains(&package.name.as_str()) {
            Some(format!("{path} changed ({} is a base crate)", package.name))
        } else {
            None
        }
    })
}

/// The trains of the candidates, in order: the batchable ones in groups of at most
/// [`MAX_BATCH`], then each never-batch one alone.
pub fn plan_groups<'a>(candidates: &[&'a Candidate]) -> Vec<Vec<&'a Candidate>> {
    let batchable: Vec<&Candidate> = candidates
        .iter()
        .copied()
        .filter(|c| c.never_batch.is_none())
        .collect();
    let mut groups: Vec<Vec<&Candidate>> = batchable.chunks(MAX_BATCH).map(<[_]>::to_vec).collect();
    groups.extend(
        candidates
            .iter()
            .filter(|c| c.never_batch.is_some())
            .map(|c| vec![*c]),
    );
    groups
}

/// One failed test of a run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FailedTest {
    /// The package of its test binary (empty when unknown).
    pub package: String,
    /// The test name.
    pub test: String,
    /// It passed on its rerun.
    pub unstable: bool,
}

impl FailedTest {
    /// `<package>::<test>`, or the test alone.
    pub fn full_name(&self) -> String {
        if self.package.is_empty() {
            self.test.clone()
        } else {
            format!("{}::{}", self.package, self.test)
        }
    }
}

/// What a run said, from its report.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Verdict {
    /// The run passed.
    pub passed: bool,
    /// The first failed step (empty when none failed).
    pub step: String,
    /// The note of that step (its error).
    pub note: String,
    /// The failed tests of that step.
    pub tests: Vec<FailedTest>,
}

/// The class of a red run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    /// A real failure: bisected.
    Real,
    /// Every failed test passed on its rerun.
    Unstable,
    /// The tools failed (the environment step, no failed step, a run that could not start).
    Tooling,
    /// A time budget ran out.
    Budget,
}

impl Cause {
    /// The word of the blame line.
    pub fn word(self) -> &'static str {
        match self {
            Cause::Real => "real",
            Cause::Unstable => "unstable",
            Cause::Tooling => "tooling",
            Cause::Budget => "budget",
        }
    }
}

/// Steps whose failure is the machine or the tools, never a change.
const TOOLING_STEPS: [&str; 1] = ["environment"]; // fixed: the step that checks the toolchain and disk

impl Verdict {
    /// The class of the failure ([`Cause`]).
    pub fn cause(&self) -> Cause {
        let note = self.note.to_lowercase();
        if self.step.is_empty()
            || TOOLING_STEPS.contains(&self.step.as_str())
            || note.contains("build lock")
        {
            Cause::Tooling
        } else if note.contains("budget") || note.contains("timed out") {
            Cause::Budget
        } else if !self.tests.is_empty() && self.tests.iter().all(|t| t.unstable) {
            Cause::Unstable
        } else {
            Cause::Real
        }
    }

    /// The verdict of a run report (`target/ci/report.json`, version 6: the step's
    /// `failed_tests` are `<package>::<test>`, its `retried` tests say which were unstable).
    ///
    /// # Errors
    /// A message when the text is not a report.
    pub fn from_report(text: &str) -> Result<Self, String> {
        use atlas_mcp::Json;
        let json = atlas_mcp::parse(text).map_err(|e| format!("the report is not JSON: {e}"))?;
        let Some(Json::Bool(passed)) = json.get("passed") else {
            return Err("the report has no 'passed'".to_string());
        };
        let words = |value: Option<&Json>| -> Vec<String> {
            match value {
                Some(Json::Array(items)) => items
                    .iter()
                    .filter_map(|i| match i {
                        Json::Str(s) => Some(s.clone()),
                        _ => None,
                    })
                    .collect(),
                _ => Vec::new(),
            }
        };
        let mut verdict = Verdict {
            passed: *passed,
            ..Verdict::default()
        };
        let steps = match json.get("steps") {
            Some(Json::Array(steps)) => steps.as_slice(),
            _ => &[],
        };
        let failed = steps
            .iter()
            .find(|s| matches!(s.get("status"), Some(Json::Str(w)) if w == "failed"));
        let Some(step) = failed else {
            return Ok(verdict);
        };
        let text_of = |key: &str| match step.get(key) {
            Some(Json::Str(s)) => s.clone(),
            _ => String::new(),
        };
        verdict.step = text_of("name");
        verdict.note = text_of("note");
        let unstable: Vec<String> = match step.get("retried") {
            Some(Json::Array(rows)) => rows
                .iter()
                .filter(|r| matches!(r.get("class"), Some(Json::Str(c)) if c == "unstable"))
                .filter_map(|r| match r.get("test") {
                    Some(Json::Str(t)) => Some(t.clone()),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        };
        verdict.tests = words(step.get("failed_tests"))
            .into_iter()
            .map(|name| {
                let (package, short) = name
                    .split_once("::")
                    .map_or((String::new(), name.clone()), |(p, t)| {
                        (p.to_string(), t.to_string())
                    });
                FailedTest {
                    package,
                    unstable: unstable.contains(&short),
                    test: short,
                }
            })
            .collect();
        Ok(verdict)
    }
}

/// A run of one step: the probe of a bisection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Probe {
    /// The step (`--only`).
    pub step: String,
    /// Its own tier, so the step runs with its selection (`--tier`).
    pub tier: Tier,
    /// The base of the selection (`--base`).
    pub base: String,
}

/// Who broke a train, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Blame {
    /// The culprit branch; `None` when the cause names none (a flake, the tools).
    pub branch: Option<String>,
    /// The failed step.
    pub step: String,
    /// The first failed test (`<package>::<test>`), empty when the step named none.
    pub test: String,
    /// The class of the failure.
    pub cause: Cause,
}

/// `culprit: <branch>, step <step>, test <test>, cause <class>`.
pub fn blame_line(blame: &Blame) -> String {
    let test = if blame.test.is_empty() {
        "none"
    } else {
        &blame.test
    };
    format!(
        "culprit: {}, step {}, test {test}, cause {}",
        blame.branch.as_deref().unwrap_or("none"),
        blame.step,
        blame.cause.word()
    )
}

/// What one train did.
#[derive(Debug, Clone, Default)]
pub struct GroupResult {
    /// The branches that landed on `main`.
    pub landed: Vec<String>,
    /// The blame of a red train.
    pub blame: Option<Blame>,
    /// The suspects the failing package named, in train order.
    pub suspects: Vec<String>,
    /// What happened, line by line.
    pub lines: Vec<String>,
    /// Full T2 runs.
    pub gates: usize,
    /// Step runs (probes and the rerun of an unstable step).
    pub probes: usize,
}

/// The side effects of a train; the real one is [`crate::train_host::RealHost`].
pub trait Host {
    /// Starts a fresh train branch from the base and checks it out.
    ///
    /// # Errors
    /// A git failure.
    fn start(&mut self) -> Result<(), String>;
    /// Merges `branch` into the train as one commit; returns the merge commit.
    ///
    /// # Errors
    /// A conflict it does not resolve, or a refused merge.
    fn merge(&mut self, branch: &str) -> Result<String, String>;
    /// Regenerates the generated files and folds the change into the last merge commit.
    ///
    /// # Errors
    /// A tool failure.
    fn regenerate(&mut self) -> Result<(), String>;
    /// One T2 on the train's head, naming `branches` in its history row.
    ///
    /// # Errors
    /// The run could not start or left no report.
    fn gate(&mut self, branches: &[String]) -> Result<Verdict, String>;
    /// Runs one step at `commit`.
    ///
    /// # Errors
    /// The run could not start or left no report.
    fn probe(&mut self, commit: &str, probe: &Probe) -> Result<Verdict, String>;
    /// Moves `main` to the train (fast-forward) and deletes the train branch.
    ///
    /// # Errors
    /// A git failure.
    fn land(&mut self) -> Result<(), String>;
    /// Goes back to `main` and keeps the train branch for a look.
    ///
    /// # Errors
    /// A git failure.
    fn stop(&mut self) -> Result<(), String>;
}

/// The tier a step belongs to (T2 for a name the table does not know).
pub fn tier_of(step: &str) -> Tier {
    crate::steps::STEPS
        .iter()
        .find(|s| s.name == step)
        .map_or(Tier::T2, |s| s.tier)
}

/// The base every probe's selection is taken against.
const BASE: &str = "main"; // fixed: trains start from main

/// The first red merge of `n` (merge `k` is red when the tree after merging the first `k` is):
/// merge 0 (the base) is green and merge `n` red. `green(k)` probes merge `k`. Each suspect (in
/// order, 1-based) is tried first: the merge before it, then itself when that one is the last
/// known green; then a binary search. Returns the culprit (1-based) and the number of probes.
///
/// # Errors
/// A probe that could not run.
pub fn find_culprit(
    n: usize,
    suspects: &[usize],
    green: &mut dyn FnMut(usize) -> Result<bool, String>,
) -> Result<(usize, usize), String> {
    let (mut lo, mut hi, mut probes) = (0, n, 0);
    while hi - lo > 1 {
        let at = match suspects.iter().find(|&&k| k > lo && k <= hi) {
            Some(&k) if k - 1 > lo => k - 1,
            Some(&k) if k < hi => k,
            _ => lo + (hi - lo) / 2,
        };
        probes += 1;
        if green(at)? {
            lo = at;
        } else {
            hi = at;
        }
    }
    Ok((hi, probes))
}

/// Merges `group` into a fresh train and gates it once; on red, names the culprit, drops it and
/// gates the rest once more. Lands every green train; never pushes.
///
/// # Errors
/// A host failure (a merge conflict, a run that could not start).
pub fn run_group(host: &mut dyn Host, group: &[&Candidate]) -> Result<GroupResult, String> {
    let mut result = GroupResult::default();
    let names: Vec<String> = group.iter().map(|c| c.branch.clone()).collect();
    let (commits, verdict) = merge_and_gate(host, &names, &mut result)?;
    if verdict.passed {
        host.land()?;
        result.landed = names;
        result
            .lines
            .push(format!("landed: {}", result.landed.join(", ")));
        return Ok(result);
    }
    let mut cause = verdict.cause();
    let first_test = verdict
        .tests
        .first()
        .map(FailedTest::full_name)
        .unwrap_or_default();
    let probe = Probe {
        step: verdict.step.clone(),
        tier: tier_of(&verdict.step),
        base: BASE.to_string(),
    };
    if cause == Cause::Unstable {
        result.probes += 1;
        let head = commits.last().cloned().unwrap_or_default();
        let again = host.probe(&head, &probe)?;
        if again.passed {
            return finish_without_culprit(host, result, &verdict, first_test, Cause::Unstable);
        }
        cause = Cause::Real;
    }
    if cause != Cause::Real {
        return finish_without_culprit(host, result, &verdict, first_test, cause);
    }
    let packages: Vec<Option<&str>> = if verdict.tests.is_empty() {
        vec![None]
    } else {
        verdict
            .tests
            .iter()
            .map(|t| (!t.package.is_empty()).then_some(t.package.as_str()))
            .collect()
    };
    let suspects: Vec<usize> = group
        .iter()
        .enumerate()
        .filter(|(_, c)| packages.iter().any(|p| c.suspect_for(*p)))
        .map(|(i, _)| i + 1)
        .collect();
    result.suspects = suspects.iter().map(|k| names[k - 1].clone()).collect();
    result
        .lines
        .push(format!("suspects: {}", result.suspects.join(", ")));
    let (culprit, probes) = find_culprit(names.len(), &suspects, &mut |k| {
        Ok(host.probe(&commits[k - 1], &probe)?.passed)
    })?;
    result.probes += probes;
    let blame = Blame {
        branch: Some(names[culprit - 1].clone()),
        step: verdict.step.clone(),
        test: first_test,
        cause: Cause::Real,
    };
    result.lines.push(blame_line(&blame));
    result.blame = Some(blame);
    let rest: Vec<String> = names
        .iter()
        .enumerate()
        .filter(|(i, _)| i + 1 != culprit)
        .map(|(_, n)| n.clone())
        .collect();
    if rest.is_empty() {
        host.stop()?;
        return Ok(result);
    }
    let (_, again) = merge_and_gate(host, &rest, &mut result)?;
    if again.passed {
        host.land()?;
        result.landed = rest;
        result
            .lines
            .push(format!("landed: {}", result.landed.join(", ")));
    } else {
        host.stop()?;
        result.lines.push(format!(
            "red again without the culprit: step {}, cause {}; nothing landed",
            again.step,
            again.cause().word()
        ));
    }
    Ok(result)
}

/// Starts a train, merges `names` in order, regenerates and runs one T2.
fn merge_and_gate(
    host: &mut dyn Host,
    names: &[String],
    result: &mut GroupResult,
) -> Result<(Vec<String>, Verdict), String> {
    host.start()?;
    let mut commits = Vec::new();
    for name in names {
        commits.push(host.merge(name)?);
    }
    host.regenerate()?;
    result.gates += 1;
    let verdict = host.gate(names)?;
    result.lines.push(if verdict.passed {
        format!("T2 passed: {}", names.join(", "))
    } else {
        format!(
            "T2 failed: {} (step {}: {})",
            names.join(", "),
            verdict.step,
            verdict.note
        )
    });
    Ok((commits, verdict))
}

/// A red train with no culprit to name: recorded, kept, nothing lands.
fn finish_without_culprit(
    host: &mut dyn Host,
    mut result: GroupResult,
    verdict: &Verdict,
    test: String,
    cause: Cause,
) -> Result<GroupResult, String> {
    host.stop()?;
    let blame = Blame {
        branch: None,
        step: verdict.step.clone(),
        test,
        cause,
    };
    result.lines.push(blame_line(&blame));
    result.blame = Some(blame);
    Ok(result)
}

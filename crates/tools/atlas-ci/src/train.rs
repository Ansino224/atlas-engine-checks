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
//!    manifest or lock, `.cargo`, the toolchain, the CI tool, a base crate) runs alone. A root
//!    manifest or lock change that [`crate::narrow`] places on packages shares a train
//!    ([`Candidate::with_root`]).
//! 2. **Dry check** (WF-16, 2026-12-19): the train merges each branch (one merge commit each,
//!    first parent the train), regenerates the generated files, and runs the T0 checks and every
//!    clippy leg on its head. A red dry check starts no T2 and is blamed like a red T2.
//!    With `--hosted` (WF-31) a train takes up to [`MAX_HOSTED_BATCH`] branches and its head then runs
//!    every check on GitHub's machines. A red one starts no T2: the branches its failed tests name
//!    ([`drop_named`]) are dropped and the rest is checked again from the start.
//! 3. **Gate**: one T2 on the same head. Green lands it: `main` moves to the train by a
//!    fast-forward. Nothing is pushed.
//! 4. **Blame** ([`run_group`]): on red, the failed step's verdict gives the cause class
//!    ([`Verdict::cause`]). Only a `real` failure is bisected: an `unstable` one reruns the step
//!    once at the head (green there: a flake, nobody is blamed and nothing lands, red stays red;
//!    red again: real), `tooling` and `budget` stop with the class. The suspects are the branches
//!    whose change selects the failing test's package ([`crate::select`], the reverse
//!    dependencies of `cargo metadata`); the probes run **only the failed step**, at its own tier
//!    with its selection against `main`, on the first-parent merge commits ([`find_culprit`],
//!    suspects first, then a binary search). The culprit is dropped and the rest gets one more T2.
//!
//! The line `culprit: <branch>, step <step>, test <test>, cause <class>` is printed and recorded.

use crate::select::{is_ci_package, ExtraInput, RootNarrow, Selection, Workspace};
use crate::tier::Tier;

/// The most branches in one train (the research's estimate: four saves most of the T2 time, eight
/// little more while a package waits for seven others).
pub const MAX_BATCH: usize = 4; // fixed: research section 2.3

/// The most branches in one train that a full hosted run checks before its T2: what is red there
/// costs this machine nothing, so one T2 can carry many more.
pub const MAX_HOSTED_BATCH: usize = 20; // fixed: docs/plans/workflow-100-2026-12-24.md, WF-31

/// The most branches in one train, with or without `--hosted`.
pub fn batch_limit(hosted: bool) -> usize {
    if hosted {
        MAX_HOSTED_BATCH
    } else {
        MAX_BATCH
    }
}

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

/// The root files a placed change of which shares a train ([`Candidate::with_root`]).
pub const ROOT_CARGO_FILES: [&str; 2] = ["Cargo.toml", "Cargo.lock"]; // fixed: the files `narrow` compares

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
        Self::with_root(branch, changed, ws, extras, None)
    }

    /// [`Candidate::new`] with the packages its change of the root `Cargo.toml` and `Cargo.lock`
    /// touches ([`crate::narrow`]). Placed on packages, that change shares a train: it has
    /// suspects like any other, and the dry check builds the merged lock (`--locked`) before the
    /// T2. One that cannot be placed (a profile, a lint table) still runs alone.
    pub fn with_root(
        branch: &str,
        changed: Vec<String>,
        ws: &Workspace,
        extras: &[ExtraInput],
        root: Option<&RootNarrow>,
    ) -> Self {
        let selection = crate::select::select_with(&changed, ws, extras, &[], root);
        let placed = matches!(root, Some(Ok(_)));
        let alone: Vec<String> = changed
            .iter()
            .filter(|path| !(placed && ROOT_CARGO_FILES.contains(&path.as_str())))
            .cloned()
            .collect();
        let never_batch = never_batch_reason(&alone, ws);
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

/// Crates where a wrong line loses data or breaks determinism or a format: a package that touches
/// one runs its own T1 and mutation (the list of the worker brief, section 5).
pub const CRITICAL_CRATES: [&str; 10] = [
    "atlas-math",
    "atlas-replay",
    "atlas-wire",
    "atlas-format",
    "atlas-history",
    "atlas-command",
    "atlas-project",
    "atlas-vm",
    "atlas-ecs",
    "atlas-sim",
]; // fixed: docs/plans/worker-brief.md section 5, compared by a test

/// The size of the packages that may leave their T1 to the train.
pub const HANDOFF_SIZE: &str = "S"; // fixed: WF-18, owner 2026-12-19

/// Why a change of a package of `size` may not leave its T1 to the train (WF-18): a size that is
/// not [`HANDOFF_SIZE`] or unknown, a never-batch file (the root manifest and lock too, whatever
/// they place), a crate of [`CRITICAL_CRATES`].
pub fn handoff_refusal(changed: &[String], size: Option<&str>, ws: &Workspace) -> Option<String> {
    if size != Some(HANDOFF_SIZE) {
        return Some(format!(
            "only a package of size {HANDOFF_SIZE} may, and this one is of size {}",
            size.unwrap_or("unknown")
        ));
    }
    never_batch_reason(changed, ws).or_else(|| {
        changed.iter().find_map(|path| {
            let name = &ws.package_of(path)?.name;
            CRITICAL_CRATES
                .contains(&name.as_str())
                .then(|| format!("{path} changed ({name} is a critical-logic crate)"))
        })
    })
}

/// What a branch is taken on: its green T1, or a green handoff nothing refuses.
///
/// # Errors
/// Why it is left out.
pub fn taken_on(
    t1: Option<&str>,
    handoff: Option<&str>,
    refusal: Option<&str>,
) -> Result<String, String> {
    match (t1, handoff, refusal) {
        (Some(commit), _, _) => Ok(format!("T1 passed at {commit}")),
        (None, Some(commit), None) => Ok(format!("handoff passed at {commit}")),
        (None, Some(_), Some(why)) => Err(format!("its handoff needs a T1: {why}")),
        (None, None, _) => Err("no green T1 or handoff of its head".to_string()),
    }
}

/// Why a hosted T1 of a change is not enough (WF-30): the tests of the CI tool do not run there.
pub fn hosted_refusal(changed: &[String], ws: &Workspace) -> Option<String> {
    let own = |path: &&String| ws.package_of(path).is_some_and(|p| is_ci_package(&p.name));
    let path = changed.iter().find(own)?;
    Some(format!(
        "{path} changed (the tests of atlas-ci run only here)"
    ))
}

/// [`taken_on`] with the green hosted check of the head (`hosted`, its commit), which counts only
/// beside a green local T0 (`t0`): the public copy has neither the documents nor the scripts.
///
/// # Errors
/// Why it is left out.
pub fn taken_hosted(
    taken: Result<String, String>,
    hosted: Option<&str>,
    t0: Option<&str>,
    refusal: Option<&str>,
) -> Result<String, String> {
    match (&taken, hosted, t0, refusal) {
        (Ok(_), ..) | (_, None, ..) => taken,
        (_, Some(at), None, _) => Err(format!(
            "its hosted check of {at} needs a green T0 of the same commit here"
        )),
        (_, _, _, Some(why)) => Err(format!("its hosted check needs a T1 here: {why}")),
        (_, Some(at), Some(_), None) => Ok(format!("hosted check passed at {at}, T0 here")),
    }
}

/// The `[[package]]` tables of a TOML text: the id and the size of each.
fn package_rows(text: &str) -> Vec<(String, String)> {
    let mut rows = Vec::new();
    let mut inside = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            inside = line == "[[package]]";
            if inside {
                rows.push((String::new(), String::new()));
            }
            continue;
        }
        let value = |key: &str| {
            let rest = line.strip_prefix(key)?.trim_start().strip_prefix('=')?;
            let rest = rest.trim_start().strip_prefix('"')?;
            Some(rest.split('"').next().unwrap_or_default().to_string())
        };
        if let Some(row) = rows.last_mut().filter(|_| inside) {
            if let Some(id) = value("id") {
                row.0 = id;
            } else if let Some(size) = value("size") {
                row.1 = size;
            }
        }
    }
    rows
}

/// The size of the packages a branch finishes: the ones its `notes` name, or the one called like
/// the branch (`agent/wf-15` is `WF-15`), as `docs/packages.toml` (`packages`) says. Of several,
/// the first that is not [`HANDOFF_SIZE`]; `None` when one of them has no row or no size.
pub fn size_of(branch: &str, notes: Option<&str>, packages: &str) -> Option<String> {
    let mut ids: Vec<String> = package_rows(notes.unwrap_or_default())
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    if ids.is_empty() {
        ids.push(branch.rsplit('/').next().unwrap_or(branch).to_string());
    }
    let rows = package_rows(packages);
    let sizes: Vec<String> = ids
        .iter()
        .map(|id| {
            rows.iter()
                .find(|(row, size)| row.eq_ignore_ascii_case(id) && !size.is_empty())
                .map(|(_, size)| size.clone())
        })
        .collect::<Option<_>>()?;
    let other = sizes.iter().find(|s| *s != HANDOFF_SIZE);
    other.or(sizes.first()).cloned()
}

/// The trains of the candidates, in order: the batchable ones in groups of at most
/// `limit` ([`batch_limit`]), then each never-batch one alone.
pub fn plan_groups<'a>(candidates: &[&'a Candidate], limit: usize) -> Vec<Vec<&'a Candidate>> {
    let batchable: Vec<&Candidate> = candidates
        .iter()
        .copied()
        .filter(|c| c.never_batch.is_none())
        .collect();
    let mut groups: Vec<Vec<&Candidate>> = batchable.chunks(limit).map(<[_]>::to_vec).collect();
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
    /// The branches a red hosted run dropped, in the order it did.
    pub dropped: Vec<String>,
    /// Full hosted runs.
    pub hosted: usize,
    /// Dry checks (T0 and the clippy legs on the merged batch).
    pub dry_checks: usize,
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
    /// The T0 checks and every clippy leg on the train's head.
    ///
    /// # Errors
    /// The run could not start or left no report.
    fn dry_check(&mut self, branches: &[String]) -> Result<Verdict, String>;
    /// Every check of the hosted machines on the train's head; `None` without `--hosted`.
    ///
    /// # Errors
    /// The run could not start.
    fn hosted(&mut self, branches: &[String]) -> Result<Option<Verdict>, String>;
    /// One T2 on the train's head, naming `branches` in its history row and testing the crates
    /// `first` before the others.
    ///
    /// # Errors
    /// The run could not start or left no report.
    fn gate(&mut self, branches: &[String], first: &[String]) -> Result<Verdict, String>;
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

/// Merges `group` into a fresh train, checks it and gates it once; on red, names the culprit, drops
/// it and does the same once more for the rest. Lands every green train; never pushes.
///
/// # Errors
/// A host failure (a merge conflict, a run that could not start).
pub fn run_group(host: &mut dyn Host, group: &[&Candidate]) -> Result<GroupResult, String> {
    let mut result = GroupResult::default();
    let mut group = group.to_vec();
    let Some((commits, verdict)) = merge_and_gate(host, &mut group, &mut result)? else {
        return Ok(result);
    };
    let names = branches(&group);
    if verdict.passed {
        host.land()?;
        result.landed = names;
        result
            .lines
            .push(format!("landed: {}", result.landed.join(", ")));
        return Ok(result);
    }
    let mut cause = verdict.cause();
    if verdict.tests.len() > 1 {
        let all: Vec<String> = verdict.tests.iter().map(FailedTest::full_name).collect();
        result
            .lines
            .push(format!("failed tests: {}", all.join(", ")));
    }
    let probe = probe_of(&verdict);
    if cause == Cause::Unstable {
        result.probes += 1;
        let head = commits.last().cloned().unwrap_or_default();
        let again = host.probe(&head, &probe)?;
        if again.passed {
            finish_without_culprit(host, &mut result, &verdict, Cause::Unstable)?;
            return Ok(result);
        }
        cause = Cause::Real;
    }
    if cause != Cause::Real {
        finish_without_culprit(host, &mut result, &verdict, cause)?;
        return Ok(result);
    }
    let mut suspects: Vec<usize> = failed_packages(&verdict)
        .iter()
        .flat_map(|package| suspects_of(&group, *package))
        .collect();
    suspects.sort_unstable();
    suspects.dedup();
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
        test: first_test(&verdict),
        cause: Cause::Real,
    };
    result.lines.push(blame_line(&blame));
    result.blame = Some(blame);
    group.remove(culprit - 1);
    if group.is_empty() {
        host.stop()?;
        return Ok(result);
    }
    let Some((_, again)) = merge_and_gate(host, &mut group, &mut result)? else {
        return Ok(result);
    };
    if again.passed {
        host.land()?;
        result.landed = branches(&group);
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

/// The names of the branches of a group.
fn branches(group: &[&Candidate]) -> Vec<String> {
    group.iter().map(|c| c.branch.clone()).collect()
}

/// The full name of the first failed test, empty when the step named none.
fn first_test(verdict: &Verdict) -> String {
    verdict
        .tests
        .first()
        .map(FailedTest::full_name)
        .unwrap_or_default()
}

/// The failed step alone, to run it again at a merge of the train.
fn probe_of(verdict: &Verdict) -> Probe {
    Probe {
        step: verdict.step.clone(),
        tier: tier_of(&verdict.step),
        base: BASE.to_string(),
    }
}

/// The package of each failed test; one unknown package for a step that named no test.
fn failed_packages(verdict: &Verdict) -> Vec<Option<&str>> {
    if verdict.tests.is_empty() {
        return vec![None];
    }
    let packages = verdict.tests.iter().map(|t| t.package.as_str());
    packages.map(|p| (!p.is_empty()).then_some(p)).collect()
}

/// The branches of `group` (1-based) whose change can explain a failure of `package`.
fn suspects_of(group: &[&Candidate], package: Option<&str>) -> Vec<usize> {
    let explains = |(_, c): &(usize, &&Candidate)| c.suspect_for(package);
    let found = group.iter().enumerate().filter(explains);
    found.map(|(i, _)| i + 1).collect()
}

/// Drops from `group` the branches a red hosted run names; false when it names none and the train
/// stops. A test only one branch reaches names it, with no work here. When no test does, the failed
/// step runs here at the head: red, it is bisected as after a red T2; green, it fails only there.
fn drop_named(
    host: &mut dyn Host,
    group: &mut Vec<&Candidate>,
    commits: &[String],
    red: &Verdict,
    result: &mut GroupResult,
) -> Result<bool, String> {
    let mut cause = red.cause();
    let mut named = std::collections::BTreeMap::<usize, String>::new();
    if cause == Cause::Real {
        let packages = failed_packages(red);
        for (i, package) in packages.iter().enumerate() {
            if let [only] = suspects_of(group, *package).as_slice() {
                let test = red.tests.get(i).map(FailedTest::full_name);
                named.entry(*only).or_insert(test.unwrap_or_default());
            }
        }
        let runs_here = crate::steps::STEPS.iter().any(|s| s.name == red.step);
        if named.is_empty() && runs_here {
            let (probe, head) = (probe_of(red), commits.len());
            result.probes += 1;
            if host.probe(&commits[head - 1], &probe)?.passed {
                cause = Cause::Unstable;
            } else {
                let suspects: Vec<usize> = packages
                    .iter()
                    .flat_map(|package| suspects_of(group, *package))
                    .collect();
                let (culprit, probes) = find_culprit(head, &suspects, &mut |k| {
                    Ok(host.probe(&commits[k - 1], &probe)?.passed)
                })?;
                result.probes += probes;
                named.insert(culprit, first_test(red));
            }
        }
    }
    if named.is_empty() {
        finish_without_culprit(host, result, red, cause)?;
        return Ok(false);
    }
    for (at, test) in &named {
        let blame = Blame {
            branch: Some(group[at - 1].branch.clone()),
            step: red.step.clone(),
            test: test.clone(),
            cause: Cause::Real,
        };
        result.lines.push(blame_line(&blame));
        result.dropped.extend(blame.branch.clone());
        result.blame = Some(blame);
    }
    let mut at = 0;
    group.retain(|_| {
        at += 1;
        !named.contains_key(&at)
    });
    if group.is_empty() {
        host.stop()?;
    }
    Ok(!group.is_empty())
}

/// `<check> passed: <branches>` or `<check> failed: <branches> (step <step>: <note>)`.
fn verdict_line(check: &str, names: &[String], verdict: &Verdict) -> String {
    let names = names.join(", ");
    if verdict.passed {
        format!("{check} passed: {names}")
    } else {
        format!(
            "{check} failed: {names} (step {}: {})",
            verdict.step, verdict.note
        )
    }
}

/// The crates two or more branches of `group` change themselves, in name order.
pub fn shared_crates(group: &[&Candidate]) -> Vec<String> {
    let mut seen = std::collections::BTreeMap::<String, usize>::new();
    for name in group.iter().filter_map(|c| c.selection.changed()).flatten() {
        *seen.entry(name).or_default() += 1;
    }
    seen.into_iter()
        .filter(|(_, branches)| *branches > 1)
        .map(|(name, _)| name)
        .collect()
}

/// Starts a train, merges `group` in order, regenerates, runs the dry check, then with `--hosted`
/// every check on the hosted machines and, when all is green, one T2. A red hosted run drops the
/// branches it names from `group` and starts over. The merge commits and the verdict of the last
/// check that ran here; `None` when a red hosted run left nothing to test.
fn merge_and_gate(
    host: &mut dyn Host,
    group: &mut Vec<&Candidate>,
    result: &mut GroupResult,
) -> Result<Option<(Vec<String>, Verdict)>, String> {
    loop {
        let names = branches(group);
        host.start()?;
        let mut commits = Vec::new();
        for name in &names {
            commits.push(host.merge(name)?);
        }
        host.regenerate()?;
        result.dry_checks += 1;
        let dry = host.dry_check(&names)?;
        result.lines.push(verdict_line("dry check", &names, &dry));
        if !dry.passed {
            return Ok(Some((commits, dry)));
        }
        // A batch that reaches no package (pages, scripts) has nothing to run there.
        if group.iter().any(|c| c.suspect_for(None)) {
            if let Some(there) = host.hosted(&names)? {
                result.hosted += 1;
                result
                    .lines
                    .push(verdict_line("hosted check", &names, &there));
                if !there.passed {
                    if drop_named(host, group, &commits, &there, result)? {
                        continue;
                    }
                    return Ok(None);
                }
            }
        }
        result.gates += 1;
        let verdict = host.gate(&names, &shared_crates(group))?;
        result.lines.push(verdict_line("T2", &names, &verdict));
        return Ok(Some((commits, verdict)));
    }
}

/// A red train with no culprit to name: recorded, kept, nothing lands.
fn finish_without_culprit(
    host: &mut dyn Host,
    result: &mut GroupResult,
    verdict: &Verdict,
    cause: Cause,
) -> Result<(), String> {
    host.stop()?;
    let blame = Blame {
        branch: None,
        step: verdict.step.clone(),
        test: first_test(verdict),
        cause,
    };
    result.lines.push(blame_line(&blame));
    result.blame = Some(blame);
    Ok(())
}

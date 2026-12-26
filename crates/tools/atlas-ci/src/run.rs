//! `atlas-ci run`: the continuous-integration orchestrator (formerly `scripts/ci.ps1`).
//!
//! It runs the steps of [`crate::steps::STEPS`] that the tier selects, in order, prints
//! `== <step>` before each, stops at the first failure and ends with a table of the seconds each
//! step took (slowest first) and `CI passed`. `--tier t0|t1|t2|t3` picks the tier (default `t2`,
//! everything the CI did before tiers), `--list` prints the steps, `--only <step>` runs one step
//! (the exact name, or a part of it that matches only one step; case does not matter), `--explain`
//! prints the plan without running it, `--timings-json <path>` moves the report and
//! `--audit-selection` checks the T1 selection against a full run, `--keep-going` runs every step
//! after a failure and lists each one at the end.
//!
//! `--dry-check` keeps the T0 checks and every clippy leg of the tier: what `atlas-ci train` runs on
//! the merged batch before its T2.
//!
//! `--first a,b` runs the library tests of those packages right after the test build (the step
//! `tests (first)`); `atlas-ci train` names the crates two of its branches changed.
//!
//! `--handoff` is the check of a small package that leaves its T1 to the train (WF-18): the T0
//! checks, the clippy legs the changed packages touch and the tests of those packages, not of
//! their dependants. It takes no lock (`scripts/ci.sh --handoff` gives it two build jobs) and its
//! report says tier `handoff`, which no other command takes for a T1.
//!
//! `--commands` prints, for `--tier t1` or `--handoff`, what `scripts/hosted.py --check` runs on a
//! hosted machine ([`crate::plan::hosted`]) and runs nothing: `leg`, name and shell command, then
//! `left`, name and why, split by tabs.
//!
//! A run with `--only`, `--skip` or `--dry-check` is **partial**: the report says so (`partial`, format 5) and
//! records the steps it left out, and `atlas-ci last --tier` or `--head` never takes it as the
//! verdict of a tier.
//!
//! The checks of this crate run inside the process; every other step starts the program of the
//! step (almost always `cargo`) with the console of the caller, so its output appears live. The T0
//! steps run before the machine lock is taken, so they never queue behind another agent's build.

use std::cell::{Cell, OnceCell};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::time::Instant;

pub use crate::step_loop::{run_steps, summary, RunResult, StepOutcome, Timing};

use crate::commands::COMMANDS;
use crate::console::say;
use crate::exec::Runner;
use crate::layers::{self, Date};
use crate::metadata::Metadata;
use crate::plan::{decide, Action, Ctx, Decision, Mode, Plan, Rule, Scope, Step};
use crate::repo::Repo;
use crate::report::Report;
use crate::run_lock::{attach_loads, share, RunState};
use crate::run_report::{
    append_history, now_unix, read_cache, write_report, CacheReading, CacheUse,
};
use crate::run_report::{RunRecord, Status, StepRecord};
use crate::select::Selection;
use crate::steps::STEPS;
use crate::tier::Tier;

/// The steps a run executes: all of them, or the one `only` names.
///
/// # Errors
/// A message when `only` matches no step or several.
pub fn select<'a>(steps: &'a [Step], only: Option<&str>) -> Result<Vec<&'a Step>, String> {
    let Some(only) = only else {
        return Ok(steps.iter().collect());
    };
    let wanted = only.to_lowercase();
    if let Some(step) = steps.iter().find(|s| s.name.to_lowercase() == wanted) {
        return Ok(vec![step]);
    }
    let matches: Vec<&Step> = steps
        .iter()
        .filter(|s| s.name.to_lowercase().contains(&wanted))
        .collect();
    match matches.as_slice() {
        [one] => Ok(vec![*one]),
        [] => Err(format!("no step matches '{only}' (see --list)")),
        many => Err(format!(
            "'{only}' matches {} steps: {}",
            many.len(),
            many.iter().map(|s| s.name).collect::<Vec<_>>().join(", ")
        )),
    }
}

/// What the command line of `run` asks for.
#[expect(
    clippy::struct_excessive_bools,
    reason = "one flag per command-line switch"
)]
#[derive(Debug, PartialEq, Eq)]
pub struct RunArgs {
    /// `--list`: print the step names and do nothing else.
    pub list: bool,
    /// `--only <step>`.
    pub only: Option<String>,
    /// `--timings-json <path>`: where the report goes (default `target/ci/report.json`).
    pub timings_json: Option<String>,
    /// `--tier t0..t3`; `None` is T2 (T3 with `--audit-selection`).
    pub tier: Option<Tier>,
    /// `--explain`: print the selection and the plan, run nothing.
    pub explain: bool,
    /// `--audit-selection`: run the selected part, then the rest, and fail on a selection miss.
    pub audit: bool,
    /// `--base <rev>`: compare against this revision instead of the merge base with `main`.
    pub base: Option<String>,
    /// `--mutants`: also run the mutation test of the diff in a tier below T2.
    pub mutants: bool,
    /// `--windows`: the windowed examples show their windows and the stress step runs.
    pub windows: bool,
    /// `--skip <step>`: leave this step out (repeatable); the report says so.
    pub skip: Vec<String>,
    /// `--keep-going`: a failed step does not stop the run; every failure is listed at the end.
    pub keep_going: bool,
    /// `--dry-check`: only the T0 steps and the clippy legs ([`crate::steps::in_dry_check`]).
    pub dry_check: bool,
    /// `--first a,b`: test these packages before everything slow ([`crate::steps::FIRST_STEP`]).
    pub first: Vec<String>,
    /// `--handoff`: the check of a package that leaves its T1 to the train.
    pub handoff: bool,
    /// `--commands`: print the check for a hosted machine and run nothing.
    pub commands: bool,
}

/// The tier a `--handoff` run writes in its report and history.
pub const HANDOFF: &str = "handoff"; // fixed: read by atlas-ci train

impl RunArgs {
    /// The tier written in the report of a run of `tier`.
    fn recorded_tier(&self, tier: Tier) -> &'static str {
        if self.handoff {
            HANDOFF
        } else {
            tier.name()
        }
    }

    /// True when `--only`, `--skip` or `--dry-check` left steps out: the run is not the verdict of its tier.
    pub fn partial(&self) -> bool {
        self.only.is_some() || !self.skip.is_empty() || self.dry_check
    }
}

/// The records of the steps of `all` that `chosen` (what `--only` and `--skip` kept) leaves out.
pub fn left_out(all: &[Step], chosen: &[&Step]) -> Vec<StepRecord> {
    all.iter()
        .filter(|step| !chosen.iter().any(|kept| kept.name == step.name))
        .map(|step| StepRecord {
            name: step.name.to_string(),
            status: Status::Skipped,
            seconds: 0.0,
            units: crate::run_report::Units::default(),
            note: "left out by --only or --skip, or not asked for".to_string(),
            load: None,
            retried: Vec::new(),
            failed_tests: Vec::new(),
        })
        .collect()
}

/// Parses the arguments after `run`.
///
/// # Errors
/// A message for an unknown argument or an option without its value.
pub fn parse_args(rest: &[String]) -> Result<RunArgs, String> {
    let mut parsed = RunArgs {
        list: false,
        only: None,
        timings_json: None,
        tier: None,
        explain: false,
        audit: false,
        base: None,
        mutants: false,
        windows: false,
        skip: Vec::new(),
        keep_going: false,
        dry_check: false,
        first: Vec::new(),
        handoff: false,
        commands: false,
    };
    let mut iter = rest.iter();
    while let Some(arg) = iter.next() {
        let (name, inline) = match arg.split_once('=') {
            Some((name, value)) if name.starts_with("--") => (name, Some(value.to_string())),
            _ => (arg.as_str(), None),
        };
        let mut value = |what: &str| {
            inline
                .clone()
                .or_else(|| iter.next().cloned())
                .ok_or(format!("{name} needs {what}"))
        };
        match name {
            "--list" => parsed.list = true,
            "--explain" => parsed.explain = true,
            "--audit-selection" => parsed.audit = true,
            "--only" | "--step" => parsed.only = Some(value("a step name")?),
            "--timings-json" => parsed.timings_json = Some(value("a path")?),
            "--base" => parsed.base = Some(value("a revision")?),
            "--mutants" => parsed.mutants = true,
            "--windows" => parsed.windows = true,
            "--keep-going" => parsed.keep_going = true,
            "--dry-check" => parsed.dry_check = true,
            "--handoff" => parsed.handoff = true,
            "--commands" => parsed.commands = true,
            "--first" => {
                let names = iter.next().ok_or("--first needs package names")?;
                parsed.first = names.split(',').map(str::to_string).collect();
            }
            "--skip" => parsed.skip.push(value("a step name")?),
            "--tier" => parsed.tier = Some(Tier::parse(&value("t0, t1, t2 or t3")?)?),
            _ => {
                return Err(format!(
                    "unknown argument '{arg}' (use --tier, --list, --only <step>, --skip <step>, --mutants, --windows, --keep-going, --dry-check, --first <packages>, --handoff, --commands, --explain, --audit-selection, --base <rev> or --timings-json <path>)"
                ))
            }
        }
    }
    if parsed.commands && !parsed.handoff && parsed.tier != Some(Tier::T1) {
        return Err("--commands needs --tier t1 or --handoff".to_string());
    }
    Ok(parsed)
}

/// True when the `CI` variable has a value: the hosted CI, where nobody is at the keyboard.
pub fn ci_is_set(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_some_and(|v| !v.is_empty())
}

pub use crate::relaunch::{runs_from_default_target, TOOL_TARGET};

/// The decisions of one pass, in table order.
pub fn decisions<'a>(
    steps: &[&'a Step],
    tier: Tier,
    selection: &Selection,
    mode: Mode,
) -> Vec<(&'a Step, Decision)> {
    steps
        .iter()
        .map(|step| (*step, decide(step, tier, selection, mode)))
        .collect()
}

/// Makes a step that belongs to a higher tier run anyway (`--mutants` at T1).
pub fn opt_in(plan: &mut [(&Step, Decision)], name: &str) {
    for (step, decision) in plan.iter_mut() {
        if step.name == name
            && matches!(decision, Decision::Skip(why) if why.starts_with("belongs to tier"))
        {
            *decision = Decision::Run(Scope::Full);
        }
    }
}

/// A human line for a rule.
fn rule_word(rule: Rule) -> String {
    match rule {
        Rule::Always => "always".to_string(),
        Rule::Scoped => "affected packages".to_string(),
        Rule::Built => "affected packages at every tier".to_string(),
        Rule::Scripts => "changed scripts".to_string(),
        Rule::Changed(names) => format!("when {} changed", names.join("/")),
        Rule::Tied(names) | Rule::Affected(names) => format!("when {} affected", names.join("/")),
    }
}

/// The plan as text: one line per step with its decision.
pub fn plan_lines(plan: &[(&Step, Decision)]) -> Vec<String> {
    plan.iter()
        .map(|(step, decision)| match decision {
            Decision::Run(Scope::Full) => format!("run   {}  [{}]", step.name, step.tier),
            Decision::Run(Scope::Packages(names)) => format!(
                "run   {}  [{}, {} packages]",
                step.name,
                step.tier,
                names.len()
            ),
            Decision::Run(Scope::Complement(names)) => format!(
                "run   {}  [{}, all except {} packages]",
                step.name,
                step.tier,
                names.len()
            ),
            Decision::Skip(why) => {
                format!("skip  {}  [{}]: {why}", step.name, rule_word(step.rule))
            }
        })
        .collect()
}

/// Lines for `--list`: the step, its tier and its rule.
pub fn list_lines() -> Vec<String> {
    STEPS
        .iter()
        .map(|s| format!("{}  [{}, {}]", s.name, s.tier, rule_word(s.rule)))
        .collect()
}

/// Everything one pass needs to execute steps.
struct Pass<'a> {
    repo: &'a Repo,
    tier: Tier,
    metadata: &'a Result<Metadata, String>,
    target_dir: PathBuf,
    base: Option<String>,
    windows: bool,
    keep_going: bool,
    explain_built: Cell<bool>,
    /// The counts of the compile cache at the first step that may build, after the wait for the
    /// lock: what other builds did meanwhile is not of this run.
    cache: OnceCell<Option<CacheReading>>,
    first: Vec<String>,
    handoff: bool,
    features: Vec<String>,
}

impl Pass<'_> {
    /// What the compile cache did since the first step that may build; `None` when none ran.
    fn cache_use(&self) -> Option<CacheUse> {
        let before = (*self.cache.get()?)?;
        CacheUse::between(Some(before), read_cache(self.repo.root()))
    }

    fn execute(&self, step: &Step, scope: Scope, out: &mut dyn Write) -> StepOutcome {
        let runner = match watched(Runner::new(self.repo)).with_own_temp() {
            Ok(runner) => runner,
            Err(message) => {
                return StepOutcome::new(crate::run_report::Units::default(), Err(message))
            }
        };
        let plan = Plan {
            tier: self.tier,
            scope,
            target_dir: self.target_dir.clone(),
            base: self.base.clone(),
            windows: self.windows,
            hosted_ci: ci_is_set(std::env::var_os("CI").as_deref()),
            first: self.first.clone(),
            features: self.features.clone(),
        };
        let packages: &[layers::Package] = self
            .metadata
            .as_ref()
            .map_or(&[], |meta| meta.packages.as_slice());
        let ctx = Ctx {
            repo: self.repo,
            plan: &plan,
            runner: &runner,
            packages,
            explain_built: &self.explain_built,
        };
        let (mut retried, mut failed_tests) = (Vec::new(), Vec::new());
        let result = match step.action {
            Action::Check(name) => run_check(self.repo, name, step.name, out),
            Action::Layers => match self.metadata {
                Ok(meta) => layers::check_packages(self.repo, &meta.packages, Date::today())
                    .and_then(|report| finish_report(&report, step.name, out)),
                Err(message) => Err(message.clone()),
            },
            Action::Build(commands) => commands(&plan).iter().try_for_each(|command| {
                if !crate::retry::is_test_run(command) {
                    return runner.run(command);
                }
                let mut first = None;
                let (result, classes) = crate::retry::run_classified(command, &mut |c| {
                    let ran = runner.run_keep_stdout(c);
                    first.get_or_insert_with(|| ran.1.clone());
                    ran
                });
                retried.extend(classes);
                let stdout = first.unwrap_or_default();
                failed_tests.extend(crate::retry::named_failures(&stdout, packages, self.repo));
                result
            }),
            Action::Custom(function) => function(&ctx, out),
        };
        StepOutcome {
            units: runner.units(),
            result,
            retried,
            failed_tests,
        }
    }
}

/// `runner` with the watcher of this very program around every test binary.
fn watched(runner: Runner<'_>) -> Runner<'_> {
    match std::env::current_exe() {
        Ok(me) => runner.with_watch(&me),
        Err(_) => runner,
    }
}

fn finish_report(report: &Report, step: &str, out: &mut dyn Write) -> Result<(), String> {
    for line in report.lines() {
        say(out, line);
    }
    if report.failed() {
        Err(format!("failed: {step}"))
    } else {
        Ok(())
    }
}

fn run_check(repo: &Repo, name: &str, step: &str, out: &mut dyn Write) -> Result<(), String> {
    let command = COMMANDS
        .iter()
        .find(|c| c.name == name)
        .ok_or_else(|| format!("unknown check '{name}'"))?;
    finish_report(&(command.run)(repo, &[])?, step, out)
}

/// The cargo target folder when metadata could not say: `CARGO_TARGET_DIR` or `target/`.
pub fn fallback_target_dir(repo: &Repo) -> PathBuf {
    std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| repo.path("target"), PathBuf::from)
}

/// What a run tested: the commit, whether the working tree differed from it, and the tree of the
/// index when the index held everything on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tested {
    /// The short hash of `HEAD`, empty when git cannot tell.
    pub commit: String,
    /// True when `git status` lists anything (not ignored); git that cannot tell counts as dirty.
    pub dirty: bool,
    /// The tree of the index when it holds everything the run tested: no unstaged change and no
    /// untracked file. Empty when the working tree differs from the index or git cannot tell.
    pub tree: String,
}

/// True when a `git status --porcelain` listing shows no unstaged change and no untracked file:
/// the index then holds everything on disk.
pub fn index_holds_everything(status: &str) -> bool {
    status
        .lines()
        .filter(|line| !line.is_empty())
        .all(|line| !line.starts_with("??") && line.as_bytes().get(1) == Some(&b' '))
}

/// The generated views a branch leaves unstaged (`BRANCH_UNSTAGED` of `scripts/gitsetup.py`); the
/// merge writes them again.
pub const BRANCH_VIEWS: [&str; 11] = [
    "docs/index/ids.tsv",
    "docs/index/sections.tsv",
    "docs/index/pages.tsv",
    "docs/PROGRESS.md",
    "docs/reference/progress.svg",
    "docs/reference/progress.html",
    "docs/reference/progress.json",
    "docs/reference/treemap-code.svg",
    "docs/reference/treemap-tests.svg",
    "docs/reference/treemap-docs.svg",
    "docs/plans/backlog.md",
]; // fixed: the list of the script, compared by a test

/// A `git status --porcelain` listing without the unstaged [`BRANCH_VIEWS`].
pub fn without_views(status: &str) -> String {
    status
        .lines()
        .filter(|line| {
            !line
                .strip_prefix(" M ")
                .is_some_and(|path| BRANCH_VIEWS.contains(&path))
        })
        .fold(String::new(), |text, line| text + line + "\n")
}

/// The output of one git command in the repository, `None` when it fails.
fn git_text(repo: &Repo, args: &[&str]) -> Option<String> {
    crate::quiet::command("git")
        .args(args)
        .current_dir(repo.root())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
}

/// What the repository holds now (three git calls). With `branch` (T0, T1, a handoff) the
/// generated views it leaves unstaged do not count; a T2 tests the tree that is pushed.
fn tested_now(repo: &Repo, branch: bool) -> Tested {
    let commit = git_text(repo, &["rev-parse", "--short", "HEAD"])
        .map(|t| t.trim().to_string())
        .unwrap_or_default();
    let status = git_text(repo, &["status", "--porcelain"]);
    let holds_all = status.as_deref().is_some_and(index_holds_everything);
    let status = status.map(|s| if branch { without_views(&s) } else { s });
    let dirty = status
        .as_deref()
        .is_none_or(|s| !s.bytes().all(|b| b.is_ascii_whitespace()));
    let tree = if holds_all {
        git_text(repo, &["write-tree"])
            .map(|t| t.trim().to_string())
            .unwrap_or_default()
    } else {
        String::new()
    };
    Tested {
        commit,
        dirty,
        tree,
    }
}

/// What the run answers for, from the state at its start and at its end, and whether it changed
/// in between. A change (an edit staged or a commit made during a long run, audit F-002) leaves
/// the start's commit with a dirty tree and no tested tree: the run compiled neither state for
/// sure, so `atlas-ci last` gives it no verdict.
pub fn settle(start: Tested, end: &Tested) -> (Tested, bool) {
    if start == *end {
        return (start, false);
    }
    let kept = Tested {
        commit: start.commit,
        dirty: true,
        tree: String::new(),
    };
    (kept, true)
}

/// [`settle`] against the repository now; says so on `err` when the tree changed.
fn settle_now(repo: &Repo, branch: bool, at_start: Tested, err: &mut dyn Write) -> Tested {
    let (tested, changed) = settle(at_start, &tested_now(repo, branch));
    if changed {
        say(
            err,
            "no verdict: the commit or the working tree changed during the run, so it tested neither state for sure; run it again on a still tree",
        );
    }
    tested
}

/// Writes the report and appends the history line. A failure to write is a warning: the verdict
/// of the run never depends on its own bookkeeping.
fn save_record(
    target: &std::path::Path,
    record: &RunRecord,
    path: Option<&str>,
    out: &mut dyn Write,
) {
    if let Some(line) = record.compile_cache.and_then(|c| c.warning()) {
        say(out, &line);
    }
    let ci = target.join("ci");
    let report = path.map_or_else(|| ci.join("report.json"), PathBuf::from);
    let saved = write_report(&report, record)
        .and_then(|()| append_history(&ci.join("history.jsonl"), record));
    match saved {
        Ok(()) => say(
            out,
            &format!(
                "report: {} (cache {}, lock wait {:.1} s)",
                report.display(),
                record.cache_state(),
                record.lock_wait_secs
            ),
        ),
        Err(message) => say(&mut std::io::stderr(), &format!("warning: {message}")),
    }
}

/// What the start of a run worked out.
struct Setup {
    tier: Tier,
    chosen: Vec<&'static Step>,
    metadata: Result<Metadata, String>,
    target_dir: PathBuf,
    needs_selection: bool,
    selection: Selection,
    features: Vec<String>,
}

impl Setup {
    /// What the passes of this run share.
    fn pass<'a>(&'a self, repo: &'a Repo, args: &RunArgs) -> Pass<'a> {
        Pass {
            repo,
            tier: self.tier,
            metadata: &self.metadata,
            target_dir: self.target_dir.clone(),
            base: args.base.clone(),
            windows: args.windows,
            keep_going: args.keep_going,
            explain_built: Cell::new(false),
            cache: OnceCell::new(),
            first: args.first.clone(),
            handoff: args.handoff,
            features: self.features.clone(),
        }
    }
}

fn setup(repo: &Repo, args: &RunArgs) -> Result<Setup, String> {
    let tier = if args.handoff {
        Tier::T1
    } else {
        args.tier
            .unwrap_or(if args.audit { Tier::T3 } else { Tier::T2 })
    };
    let mut chosen = select(STEPS, args.only.as_deref())?;
    for wanted in &args.skip {
        let gone = select(STEPS, Some(wanted))?;
        chosen.retain(|s| !gone.iter().any(|g| g.name == s.name));
    }
    if args.first.is_empty() {
        chosen.retain(|s| s.name != crate::steps::FIRST_STEP);
    }
    if args.dry_check {
        chosen.retain(|s| crate::steps::in_dry_check(s));
    }
    let metadata = crate::metadata::load(repo);
    let target_dir = metadata.as_ref().map_or_else(
        |_| fallback_target_dir(repo),
        |m| m.target_directory.clone(),
    );
    let needs_selection = tier == Tier::T1 || args.audit;
    let selection = if needs_selection {
        crate::choose::choose(repo, &metadata, &target_dir, args.base.as_deref())
    } else {
        Selection::Full(vec![format!("tier {tier} runs everything")])
    };
    let features = if args.handoff {
        refuse_handoff(repo, args, metadata.as_ref(), &selection)?;
        crate::metadata::load_features(repo)?
    } else {
        Vec::new()
    };
    Ok(Setup {
        tier,
        chosen,
        metadata,
        target_dir,
        needs_selection,
        selection,
        features,
    })
}

/// Refuses a handoff the train would refuse, before anything is built. The size of the package is
/// the train's to check: it has the notes that name it.
fn refuse_handoff(
    repo: &Repo,
    args: &RunArgs,
    metadata: Result<&Metadata, &String>,
    selection: &Selection,
) -> Result<(), String> {
    let why = match selection {
        Selection::Full(reasons) => Some(reasons.join("; ")),
        Selection::Packages(_) => {
            let ws = crate::select::Workspace::from_packages(&metadata?.packages);
            let changed = crate::changes::changed_paths(repo.root(), args.base.as_deref())?;
            crate::train::handoff_refusal(&changed, Some(crate::train::HANDOFF_SIZE), &ws)
        }
    };
    why.map_or(Ok(()), |why| {
        Err(format!("no handoff for this change, run a T1: {why}"))
    })
}

/// Prints what the run is about to do: tier, flags, selection and the skipped steps.
fn print_header(out: &mut dyn Write, setup: &Setup, first: &[(&Step, Decision)]) {
    say(out, &format!("tier: {}", setup.tier));
    if let Ok(flags) = std::env::var("RUSTFLAGS") {
        say(out, &format!("RUSTFLAGS in the environment: {flags}"));
    }
    if std::env::var_os("CARGO_TARGET_DIR").is_some() {
        say(
            out,
            &format!(
                "target folder: {} (CARGO_TARGET_DIR)",
                setup.target_dir.display()
            ),
        );
    }
    if setup.needs_selection {
        say(out, "== selection");
        for line in setup.selection.explain() {
            say(out, &line);
        }
    }
    let mut by_tier = 0;
    for (step, decision) in first {
        match decision {
            Decision::Skip(why) if why.starts_with("belongs to tier") => by_tier += 1,
            Decision::Skip(why) => say(out, &format!("skip  {}: {why}", step.name)),
            Decision::Run(_) => {}
        }
    }
    if by_tier > 0 {
        say(out, &format!("{by_tier} steps belong to a higher tier"));
    }
}

/// Warns when the orchestrator runs from the folder the steps rebuild (a relaunched copy runs
/// from its own folder and needs no warning).
fn warn_if_default_target(repo: &Repo) {
    let relaunched = std::env::var(crate::relaunch::MARKER).is_ok_and(|v| v == "1");
    if !relaunched
        && std::env::current_exe().is_ok_and(|exe| runs_from_default_target(&exe, repo.root()))
    {
        say(
            &mut std::io::stderr(),
            "warning: atlas-ci runs from the default target folder; on Windows a step that rebuilds it fails. Use scripts/ci.ps1 or scripts/ci.sh (they build it in target/ci-tool).",
        );
    }
}

/// The decisions of the first (or only) pass: the tier and the selection, `--mutants`, and the
/// deny step skipped on a machine without its tool.
fn first_pass(repo: &Repo, args: &RunArgs, setup: &Setup) -> Vec<(&'static Step, Decision)> {
    let mode = if args.handoff {
        Mode::Handoff
    } else if args.audit {
        Mode::Selected
    } else {
        Mode::Normal
    };
    let mut first = decisions(&setup.chosen, setup.tier, &setup.selection, mode);
    if args.mutants {
        opt_in(&mut first, crate::steps::MUTANTS_STEP);
    }
    crate::deny::skip_without_tool(&mut first, crate::deny::find_tool(repo.root()).is_some());
    first
}

/// `--commands`: the legs a hosted machine runs and what it leaves, one tab-separated line each.
fn print_commands(
    setup: &Setup,
    decided: &[(&Step, Decision)],
    report: &mut Report,
) -> Result<(), String> {
    let packages = &setup.metadata.as_ref().map_err(Clone::clone)?.packages;
    let check = crate::plan::hosted(decided, packages, &setup.features);
    for (word, rows) in [("leg", &check.legs), ("left", &check.left)] {
        for (name, what) in rows {
            report.note(format!("{word}\t{name}\t{what}"));
        }
    }
    Ok(())
}

/// The `run` command.
///
/// # Errors
/// A message for bad arguments or an unknown step name, or when the lock cannot be taken.
pub fn run(repo: &Repo, rest: &[String]) -> Result<Report, String> {
    let args = parse_args(rest)?;
    let mut report = Report::new();
    if args.list {
        for line in list_lines() {
            report.note(line);
        }
        return Ok(report);
    }
    warn_if_default_target(repo);
    let started_unix = now_unix();
    let wall = Instant::now();
    let setup = setup(repo, &args)?;
    let first = first_pass(repo, &args, &setup);
    let second = if args.audit {
        decisions(&setup.chosen, setup.tier, &setup.selection, Mode::Rest)
    } else {
        Vec::new()
    };
    if args.commands {
        print_commands(&setup, &first, &mut report)?;
        return Ok(report);
    }
    let mut out = std::io::stdout();
    if args.explain {
        print_header(&mut out, &setup, &[]);
        report.note("== plan");
        for line in plan_lines(&first) {
            report.note(line);
        }
        if args.audit {
            report.note("== audit pass (what the selection left out)");
            for line in plan_lines(&second) {
                report.note(line);
            }
        }
        return Ok(report);
    }
    print_header(&mut out, &setup, &first);
    // The tree is taken before the first step and compared at the end (audit F-002).
    let branch = setup.tier <= Tier::T1;
    let at_start = tested_now(repo, branch);
    let pass = setup.pass(repo, &args);
    let mut state = RunState::start(setup.tier);
    let mut err = std::io::stderr();
    let mut records = Vec::new();
    let mut passed = run_pass(&pass, &first, &mut state, &mut out, &mut err, &mut records);
    let mut audit_failed = false;
    if passed && args.audit {
        say(&mut out, "== selection audit: the rest of the workspace");
        if !run_pass(&pass, &second, &mut state, &mut out, &mut err, &mut records) {
            audit_failed = true;
            passed = false;
            say(
                &mut err,
                "SELECTION MISS: a step failed outside the selected packages; add the rule that would have selected it",
            );
        }
    }
    let lock = &mut state.lock;
    lock.show_wait(&mut out);
    records.extend(skipped_records(&first));
    records.extend(left_out(STEPS, &setup.chosen));
    lock.look();
    let tested = settle_now(repo, branch, at_start, &mut err);
    let mut record = RunRecord {
        tier: args.recorded_tier(setup.tier).to_string(),
        started_unix,
        commit: tested.commit,
        lock_wait_secs: lock.waited,
        wall_secs: wall.elapsed().as_secs_f64(),
        steps: records,
        passed,
        selection: setup.selection.explain(),
        selection_miss: audit_failed,
        dirty: tested.dirty,
        tree: tested.tree,
        shared_lock: lock.shared,
        slow_steps: Vec::new(),
        partial: args.partial(),
        branches: crate::run_report::branches_now(repo.root()),
        compile_cache: pass.cache_use(),
    };
    crate::step_budget::note(&setup.target_dir, &mut record, &mut out);
    save_record(
        &setup.target_dir,
        &record,
        args.timings_json.as_deref(),
        &mut out,
    );
    if let Err(message) = crate::flakes::record(&setup.target_dir, &record) {
        say(&mut err, &format!("warning: {message}"));
    }
    remember_failure(&setup, passed, audit_failed);
    if !passed {
        report.fail();
    }
    Ok(report)
}

/// The records of the steps the plan left out.
fn skipped_records(first: &[(&Step, Decision)]) -> Vec<StepRecord> {
    first
        .iter()
        .filter_map(|(step, decision)| match decision {
            Decision::Skip(why) => Some(StepRecord {
                name: step.name.to_string(),
                status: Status::Skipped,
                seconds: 0.0,
                units: crate::run_report::Units::default(),
                note: why.clone(),
                load: None,
                retried: Vec::new(),
                failed_tests: Vec::new(),
            }),
            Decision::Run(_) => None,
        })
        .collect()
}

/// Drafting: a failed run with a selection is remembered, a passing run forgets.
fn remember_failure(setup: &Setup, passed: bool, audit_failed: bool) {
    let Some(names) = setup.selection.names() else {
        return;
    };
    if passed {
        crate::drafting::clear(&setup.target_dir);
    } else if !audit_failed {
        let _ = crate::drafting::save(&setup.target_dir, &names);
    }
}

/// Runs the steps a pass decided to run; records what happened.
fn run_pass(
    pass: &Pass<'_>,
    decided: &[(&Step, Decision)],
    state: &mut RunState,
    out: &mut dyn Write,
    err: &mut dyn Write,
    records: &mut Vec<StepRecord>,
) -> bool {
    let RunState { lock, watch } = state;
    let mut spans = Vec::new();
    let scopes: BTreeMap<&str, Scope> = decided
        .iter()
        .filter_map(|(step, decision)| match decision {
            Decision::Run(scope) => Some((step.name, scope.clone())),
            Decision::Skip(_) => None,
        })
        .collect();
    let steps: Vec<&Step> = decided
        .iter()
        .filter(|(_, d)| matches!(d, Decision::Run(_)))
        .map(|(s, _)| *s)
        .collect();
    let result = run_steps(
        &steps,
        pass.keep_going,
        &mut |step| {
            lock.look();
            if step.needs_lock() {
                if !pass.handoff {
                    lock.ensure()?;
                }
                pass.cache.get_or_init(|| read_cache(pass.repo.root()));
            }
            Ok(())
        },
        &mut |step, out| {
            let scope = scopes.get(step.name).cloned().unwrap_or(Scope::Full);
            let span = watch.begin();
            let result = pass.execute(step, scope, out);
            spans.push((step.name.to_string(), watch.end(span)));
            result
        },
        out,
        err,
    );
    let mut ran = result.records;
    let looks = watch.looks();
    lock.shared |= attach_loads(&mut ran, &spans, &looks, lock.mine(), share());
    records.extend(ran);
    result.passed
}

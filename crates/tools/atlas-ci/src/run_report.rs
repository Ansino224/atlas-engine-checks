//! What one `atlas-ci run` records about itself: the wall time of every step, how long the run
//! waited for the machine lock (kept apart, it is queueing and not work), and whether anything
//! was compiled. The record is written as `target/ci/report.json` (or the path of
//! `--timings-json`) and one compact line is appended to `target/ci/history.jsonl`; both live
//! under `target/`, so neither is committed.
//!
//! "Cold or warm" comes from cargo's own output: every `Compiling` or `Checking` line is a unit
//! that was not fresh. A line with a `(path)` is a crate of this workspace, a line without is a
//! registry crate. Commands run with `-q` print nothing, so a step that only ran quiet commands is
//! `observed = false` and says nothing about the cache; a run in which no step was observed is
//! `unknown`.

use std::io::Write;
use std::path::Path;

use atlas_mcp::Json;

use crate::pyjson;
use crate::retry::{class_word, Retried};
use crate::step_load::StepLoad;

/// The report format: 2 added `dirty`; 3 added `shared_lock`, `slow_steps` and the `compiled`
/// names of every step; 4 added the load of every step (`machine_busy`, `others_holding`,
/// `loaded`); 5 added `partial` (the run had `--only` or `--skip`) and the `retried` tests of a
/// step; 6 added `branches` and `failed_tests` (of the run and of each step, WF-1); 7 added
/// `compile_cache` (WF-34). Readers treat a missing field as absent, never as an error.
pub const REPORT_VERSION: i64 = 7; // fixed: the format version of target/ci/report.json

/// Units cargo reported as not fresh during a step.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Units {
    /// Workspace crates that were compiled or checked.
    pub first_party: u32,
    /// Registry crates that were compiled or checked.
    pub third_party: u32,
    /// True when cargo printed progress for the step (not `-q`, not an in-process check).
    pub observed: bool,
    /// The names of the crates, in the order cargo printed them (one per counted line).
    pub crates: Vec<String>,
}

impl Units {
    /// Adds another step's counts and names.
    pub fn add(&mut self, other: &Units) {
        self.first_party += other.first_party;
        self.third_party += other.third_party;
        self.observed |= other.observed;
        self.crates.extend(other.crates.iter().cloned());
    }

    /// Every crate counted, workspace and registry.
    pub fn compiled(&self) -> u32 {
        self.first_party + self.third_party
    }
}

/// Removes ANSI colour sequences (`ESC [ ... m`) from a line.
fn strip_ansi(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' && chars.peek() == Some(&'[') {
            for next in chars.by_ref() {
                if next.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Counts one line of cargo's standard error into `units`.
pub fn count_line(line: &str, units: &mut Units) {
    let clean = strip_ansi(line);
    let text = clean.trim_start();
    let Some(rest) = text
        .strip_prefix("Compiling ")
        .or_else(|| text.strip_prefix("Checking "))
    else {
        return;
    };
    if rest.contains(" (") && rest.trim_end().ends_with(')') {
        units.first_party += 1;
    } else {
        units.third_party += 1;
    }
    if let Some(name) = rest.split_whitespace().next() {
        units.crates.push(name.to_string());
    }
}

/// What the server of the compile cache (`sccache`) has counted since it started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CacheReading {
    requests: i64,
    hits: i64,
    misses: i64,
    size: i64,
    limit: i64,
}

impl CacheReading {
    /// Reads `sccache --show-stats --stats-format=json`; `None` when a field is missing.
    pub fn parse(text: &str) -> Option<Self> {
        let json = atlas_mcp::parse(text).ok()?;
        let whole = |value: Option<&Json>| match value {
            Some(Json::Int(n)) => Some(*n),
            _ => None,
        };
        let stats = json.get("stats")?;
        let of_every_language = |key: &str| match stats.get(key)?.get("counts")? {
            Json::Object(counts) => counts.iter().map(|(_, n)| whole(Some(n))).sum(),
            _ => None,
        };
        Some(Self {
            requests: whole(stats.get("compile_requests"))?,
            hits: of_every_language("cache_hits")?,
            misses: of_every_language("cache_misses")?,
            size: whole(json.get("cache_size"))?,
            limit: whole(json.get("max_cache_size"))?,
        })
    }
}

/// Asks the compile cache of the checkout `root` for its counts; `None` without the tool. The
/// question starts the server when none runs, with the settings a build would give it.
pub fn read_cache(root: &Path) -> Option<CacheReading> {
    let settings = crate::exec::compile_cache(root);
    let (_, program) = settings.iter().find(|(name, _)| *name == "RUSTC_WRAPPER")?;
    let out = crate::quiet::command(program)
        .args(["--show-stats", "--stats-format=json"])
        .envs(settings.iter().cloned())
        .output()
        .ok()?;
    CacheReading::parse(&String::from_utf8_lossy(&out.stdout))
}

/// What the compile cache did during a run. One server works for every checkout, so a build
/// beside the run (`shared_lock`) is counted too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CacheUse {
    /// Compilations it answered.
    pub hits: i64,
    /// Compilations it had to run.
    pub misses: i64,
    /// Bytes it holds at the end of the run.
    pub size: i64,
    /// Bytes it may hold.
    pub limit: i64,
}

/// The share of its limit from which the cache is called full: it then drops old entries for new.
const CACHE_FULL_PERCENT: i64 = 95; // fixed: WF-34

impl CacheUse {
    /// The difference of two readings; `None` when one is missing or a count fell (the server
    /// started again in between).
    pub fn between(before: Option<CacheReading>, after: Option<CacheReading>) -> Option<Self> {
        let (before, after) = (before?, after?);
        let used = Self {
            hits: after.hits - before.hits,
            misses: after.misses - before.misses,
            size: after.size,
            limit: after.limit,
        };
        (after.requests >= before.requests && used.hits >= 0 && used.misses >= 0).then_some(used)
    }

    /// A line when the cache holds [`CACHE_FULL_PERCENT`] of its limit or more.
    pub fn warning(&self) -> Option<String> {
        let percent = self.size.saturating_mul(100) / self.limit.max(1);
        (percent >= CACHE_FULL_PERCENT).then(|| {
            format!("warning: the compile cache holds {percent} % of its limit and drops old entries for new ones")
        })
    }

    /// The object of the report.
    fn to_json(self) -> Json {
        let fields = [
            ("hits", self.hits),
            ("misses", self.misses),
            ("size_bytes", self.size),
            ("limit_bytes", self.limit),
        ];
        Json::Object(fields.map(|(k, n)| (k.to_string(), Json::Int(n))).into())
    }
}

/// How a step ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// It ran and passed.
    Passed,
    /// It ran and failed.
    Failed,
    /// The tier or the selection left it out.
    Skipped,
}

impl Status {
    /// The word in the report.
    pub fn word(self) -> &'static str {
        match self {
            Status::Passed => "passed",
            Status::Failed => "failed",
            Status::Skipped => "skipped",
        }
    }
}

/// One step of a run.
#[derive(Debug, Clone, PartialEq)]
pub struct StepRecord {
    /// The step name.
    pub name: String,
    /// How it ended.
    pub status: Status,
    /// Wall seconds of the step itself (a skipped step has 0).
    pub seconds: f64,
    /// What cargo compiled during it.
    pub units: Units,
    /// Why a step was skipped or failed, empty otherwise.
    pub note: String,
    /// The machine load while the step worked ([`crate::step_load`]); `None` when not measured.
    pub load: Option<StepLoad>,
    /// The failed tests the step ran once more and how each rerun ended ([`crate::retry`]).
    pub retried: Vec<Retried>,
    /// Every test the step's first run named as failed, as `<package>::<test>` (the test binary's
    /// name when its package is unknown).
    pub failed_tests: Vec<String>,
}

/// A whole run.
#[derive(Debug, Clone, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts of the report, one field each"
)]
pub struct RunRecord {
    /// The tier name (`t0` to `t3`).
    pub tier: String,
    /// Start of the run, seconds since the Unix epoch.
    pub started_unix: u64,
    /// Short commit hash, empty when git could not tell.
    pub commit: String,
    /// Seconds spent waiting for the machine lock, never part of a step.
    pub lock_wait_secs: f64,
    /// Seconds of the whole run from start to end, lock wait included.
    pub wall_secs: f64,
    /// The steps in order.
    pub steps: Vec<StepRecord>,
    /// True when no step failed.
    pub passed: bool,
    /// The selection, one line per package (or per reason of a full run); empty at T0, T2, T3.
    pub selection: Vec<String>,
    /// True when the selection audit found a failure outside the selected packages.
    pub selection_miss: bool,
    /// True when the working tree had uncommitted changes (tracked or untracked, not ignored)
    /// when the run ended: the verdict then belongs to the tree, not to the commit.
    pub dirty: bool,
    /// The git tree of what the run tested, when everything tested was staged or committed (no
    /// unstaged change, no untracked file); empty otherwise. A commit made from that index has
    /// this tree, so the verdict carries over to it without a second run.
    pub tree: String,
    /// True when another holder of the build lock was seen while the run worked (a second
    /// permit): its step times shared the machine.
    pub shared_lock: bool,
    /// The steps that ran slower than their baseline without compiling more
    /// ([`crate::step_budget`]), one line each; a warning, never a failure.
    pub slow_steps: Vec<String>,
    /// True when `--only` or `--skip` left steps out: the run answers for the steps it ran, never
    /// for its tier.
    pub partial: bool,
    /// The branches the tested tree merged (`ATLAS_CI_BRANCHES`, else the checked-out branch).
    pub branches: Vec<String>,
    /// What the compile cache did; `None` for a run that builds nothing, without the tool, or when
    /// its server started again during the run.
    pub compile_cache: Option<CacheUse>,
}

impl RunRecord {
    /// Sum of the step seconds (without the lock wait).
    pub fn work_secs(&self) -> f64 {
        self.steps.iter().map(|s| s.seconds).sum()
    }

    /// Every failed test of the run, step by step, as `<package>::<test>`.
    pub fn failed_tests(&self) -> Vec<String> {
        self.steps
            .iter()
            .flat_map(|s| s.failed_tests.iter().cloned())
            .collect()
    }

    /// The units of the whole run.
    pub fn units(&self) -> Units {
        let mut total = Units::default();
        for step in &self.steps {
            total.add(&step.units);
        }
        total
    }

    /// `cold` (a registry crate was compiled), `partial` (only workspace crates), `warm`
    /// (nothing compiled) or `unknown` (no step printed cargo progress).
    pub fn cache_state(&self) -> &'static str {
        let units = self.units();
        if !units.observed {
            "unknown"
        } else if units.third_party > 0 {
            "cold"
        } else if units.first_party > 0 {
            "partial"
        } else {
            "warm"
        }
    }

    /// The report document.
    pub fn to_json(&self) -> Json {
        let units = self.units();
        let steps = self.steps.iter().map(step_json).collect();
        Json::Object(vec![
            ("tier".to_string(), Json::Str(self.tier.clone())),
            (
                "started_unix".to_string(),
                Json::Int(i64::try_from(self.started_unix).unwrap_or(0)),
            ),
            ("commit".to_string(), Json::Str(self.commit.clone())),
            ("passed".to_string(), Json::Bool(self.passed)),
            (
                "cache".to_string(),
                Json::Str(self.cache_state().to_string()),
            ),
            (
                "lock_wait_seconds".to_string(),
                Json::Float(pyjson::round_to(self.lock_wait_secs, 3)),
            ),
            (
                "work_seconds".to_string(),
                Json::Float(pyjson::round_to(self.work_secs(), 3)),
            ),
            (
                "wall_seconds".to_string(),
                Json::Float(pyjson::round_to(self.wall_secs, 3)),
            ),
            (
                "compiled_first_party".to_string(),
                count_json(units.observed, units.first_party),
            ),
            (
                "compiled_third_party".to_string(),
                count_json(units.observed, units.third_party),
            ),
            (
                "selection".to_string(),
                Json::Array(self.selection.iter().cloned().map(Json::Str).collect()),
            ),
            (
                "selection_miss".to_string(),
                Json::Bool(self.selection_miss),
            ),
            ("dirty".to_string(), Json::Bool(self.dirty)),
            ("tree".to_string(), Json::Str(self.tree.clone())),
            ("shared_lock".to_string(), Json::Bool(self.shared_lock)),
            ("partial".to_string(), Json::Bool(self.partial)),
            (
                "slow_steps".to_string(),
                Json::Array(self.slow_steps.iter().cloned().map(Json::Str).collect()),
            ),
            ("branches".to_string(), strings(&self.branches)),
            (
                "compile_cache".to_string(),
                self.compile_cache.map_or(Json::Null, CacheUse::to_json),
            ),
            ("failed_tests".to_string(), strings(&self.failed_tests())),
            ("report_version".to_string(), Json::Int(REPORT_VERSION)),
            ("steps".to_string(), Json::Array(steps)),
        ])
    }
}

/// One step of the report document.
fn step_json(s: &StepRecord) -> Json {
    let mut fields = vec![
        ("name".to_string(), Json::Str(s.name.clone())),
        ("status".to_string(), Json::Str(s.status.word().to_string())),
        (
            "seconds".to_string(),
            Json::Float(pyjson::round_to(s.seconds, 3)),
        ),
        (
            "compiled_first_party".to_string(),
            count_json(s.units.observed, s.units.first_party),
        ),
        (
            "compiled_third_party".to_string(),
            count_json(s.units.observed, s.units.third_party),
        ),
    ];
    if s.units.observed {
        fields.push((
            "compiled".to_string(),
            Json::Array(s.units.crates.iter().cloned().map(Json::Str).collect()),
        ));
    }
    if !s.note.is_empty() {
        fields.push(("note".to_string(), Json::Str(s.note.clone())));
    }
    if !s.failed_tests.is_empty() {
        fields.push(("failed_tests".to_string(), strings(&s.failed_tests)));
    }
    if !s.retried.is_empty() {
        let tests = s.retried.iter().map(|r| {
            Json::Object(vec![
                ("class".to_string(), Json::Str(class_word(r.class).into())),
                ("test".to_string(), Json::Str(r.test.clone())),
            ])
        });
        fields.push(("retried".to_string(), Json::Array(tests.collect())));
    }
    if let Some(load) = &s.load {
        fields.push((
            "machine_busy".to_string(),
            load.busy
                .map_or(Json::Null, |b| Json::Float(pyjson::round_to(b, 3))),
        ));
        fields.push((
            "others_holding".to_string(),
            Json::Int(i64::try_from(load.others).unwrap_or(i64::MAX)),
        ));
        fields.push(("loaded".to_string(), Json::Bool(load.loaded)));
    }
    Json::Object(fields)
}

fn strings(list: &[String]) -> Json {
    Json::Array(list.iter().cloned().map(Json::Str).collect())
}

fn count_json(observed: bool, count: u32) -> Json {
    if observed {
        Json::Int(i64::from(count))
    } else {
        Json::Null
    }
}

/// Writes the report (pretty, keys sorted) to `path`, creating its folder.
///
/// # Errors
/// A message when the file cannot be written.
pub fn write_report(path: &Path, record: &RunRecord) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
    }
    let mut text = pyjson::dump_pretty(&record.to_json());
    text.push('\n');
    std::fs::write(path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

/// Appends the record as one compact line to the history file.
///
/// # Errors
/// A message when the file cannot be written.
pub fn append_history(path: &Path, record: &RunRecord) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| format!("cannot open {}: {e}", path.display()))?;
    writeln!(file, "{}", pyjson::dumps(&record.to_json()))
        .map_err(|e| format!("cannot write {}: {e}", path.display()))
}

/// The variable through which `atlas-ci train` names the branches its tree merged.
pub const BRANCHES_VAR: &str = "ATLAS_CI_BRANCHES"; // fixed: set by atlas-ci train, read by run

/// The branches a run tested: the comma-separated `listed` (`ATLAS_CI_BRANCHES`) when given, else
/// the checked-out branch unless it is `main` or a detached `HEAD` (whose merges have no name).
pub fn branches_of(listed: Option<&str>, checked_out: &str) -> Vec<String> {
    if let Some(list) = listed.filter(|l| !l.trim().is_empty()) {
        return list
            .split(',')
            .map(str::trim)
            .filter(|b| !b.is_empty())
            .map(str::to_string)
            .collect();
    }
    match checked_out.trim() {
        "" | "main" | "HEAD" => Vec::new(),
        branch => vec![branch.to_string()],
    }
}

/// [`branches_of`] for the repository and environment now.
pub fn branches_now(root: &Path) -> Vec<String> {
    let checked_out = crate::quiet::command("git")
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .current_dir(root)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    branches_of(std::env::var(BRANCHES_VAR).ok().as_deref(), &checked_out)
}

/// Seconds since the Unix epoch (0 when the clock is before it).
pub fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

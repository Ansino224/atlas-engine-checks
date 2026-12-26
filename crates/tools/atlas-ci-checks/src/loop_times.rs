//! `atlas-ci loop-times`: developer-loop timings, how long a typical edit-and-rebuild cycle takes
//! (formerly `scripts/loop_times.py`).
//!
//! Every loop appends a snippet to one source file, times one cargo command and puts the original
//! bytes back. The first run of each loop is a warm-up and is not counted; the reported number is the
//! minimum of N runs (default 5) because other work on the machine only ever makes a run slower. The
//! machine's CPU busy fraction is measured over the whole window and printed next to the result: a
//! result taken at more than 20 percent load is marked noisy.
//!
//! ```text
//! atlas-ci loop-times                       all loops, 5 runs each
//! atlas-ci loop-times --only check,test     loops whose name contains one of the words
//! atlas-ci loop-times --runs 3
//! atlas-ci loop-times --env CARGO_PROFILE_DEV_DEBUG=0 --label nodebug
//!                                           measure a variant without editing Cargo.toml
//! atlas-ci loop-times --target-dir target/variant-a   keep variants from invalidating each other
//! atlas-ci loop-times --json out.jsonl      append one JSON line per loop
//! atlas-ci loop-times --edit body|api|comment   kind of edit (default api: a new public function,
//!                                           the pessimistic case; body: a private function;
//!                                           comment: nothing the compiler keeps)
//! ```
//!
//! Loops (edited file in brackets): `check_math`, `check_sim`, `testrun_sim`, `testlink_sim`,
//! `testlink_math`, `example_math`, `example_sim`, `example_render`, `ws_testlink`, `ws_test`.
//!
//! **Interrupted runs.** The script restored the file in a `finally` block, which also ran on
//! Ctrl+C. Rust without `unsafe` or a dependency cannot catch Ctrl+C, so the original bytes are
//! saved to `target/loop-times-backup/` before every edit and removed after the restore; the next
//! run of the command (any loop) puts back whatever an interrupted run left and says so.

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use atlas_mcp::Json;

use crate::console::say;
use crate::machine_load::{fmt, sample, Sampler};
use crate::pyjson::{dumps, optional};
use crate::repo::Repo;
use crate::report::Report;

const MATH: &str = "crates/core/atlas-math/src/lib.rs"; // fixed: the base crate
const SIM: &str = "crates/framework/atlas-sim/src/lib.rs"; // fixed: a framework crate
const RENDER: &str = "crates/services/atlas-render/src/lib.rs"; // fixed: a service crate
/// A result taken above this machine load is marked noisy.
const NOISY: f64 = 0.20; // fixed: the script's rule

/// A loop: name, cargo arguments and the file the edit goes into.
pub type Loop = (&'static str, &'static [&'static str], &'static str);

/// The loops.
pub const LOOPS: [Loop; 10] = [
    ("check_math", &["check", "-p", "atlas-math", "-q"], MATH),
    ("check_sim", &["check", "-p", "atlas-sim", "-q"], SIM),
    ("testrun_sim", &["test", "-p", "atlas-sim", "-q"], SIM),
    (
        "testlink_sim",
        &["test", "-p", "atlas-sim", "--no-run", "-q"],
        SIM,
    ),
    (
        "testlink_math",
        &["test", "-p", "atlas-math", "--no-run", "-q"],
        MATH,
    ),
    (
        "example_math",
        &["build", "-p", "example-boids-10k", "-q"],
        MATH,
    ),
    (
        "example_sim",
        &["build", "-p", "example-headless-sim", "-q"],
        SIM,
    ),
    (
        "example_render",
        &["build", "-p", "example-boids-10k", "-q"],
        RENDER,
    ),
    (
        "ws_testlink",
        &["test", "--workspace", "--no-run", "-q"],
        MATH,
    ),
    ("ws_test", &["test", "--workspace", "-q"], MATH),
]; // fixed: the loops of the developer's day

/// The kind of edit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edit {
    /// A comment: nothing the compiler keeps.
    Comment,
    /// A private function: this crate recompiles, its interface is unchanged.
    Body,
    /// A new public item: the crate and its dependents recompile (pessimistic).
    Api,
}

impl Edit {
    /// The text appended to the file; `n` makes every edit different.
    pub fn snippet(self, n: u128) -> String {
        match self {
            Self::Comment => format!("\n// loop_times {n}\n"),
            Self::Body => {
                format!("\n#[allow(dead_code)]\nfn loop_times_probe() -> u64 {{ {n} }}\n")
            }
            Self::Api => format!("\n#[doc(hidden)]\npub fn loop_times_probe() -> u64 {{ {n} }}\n"),
        }
    }
}

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
pub struct Options {
    /// `--runs N`.
    pub runs: usize,
    /// `--only a,b`.
    pub only: Vec<String>,
    /// `--env K=V`, repeatable.
    pub env: Vec<(String, String)>,
    /// `--label`.
    pub label: String,
    /// `--json file`.
    pub json: Option<String>,
    /// `--target-dir`.
    pub target_dir: Option<String>,
    /// `--edit`.
    pub edit: Edit,
}

/// Parses the arguments after `loop-times`.
///
/// # Errors
/// A message for an unknown argument or a missing or bad value.
pub fn parse_args(rest: &[String]) -> Result<Options, String> {
    let mut o = Options {
        runs: 5, // fixed: the script's default
        only: Vec::new(),
        env: Vec::new(),
        label: String::new(),
        json: None,
        target_dir: None,
        edit: Edit::Api,
    };
    let mut iter = rest.iter();
    while let Some(arg) = iter.next() {
        let mut value = |what: &str| iter.next().cloned().ok_or(format!("{arg} needs {what}"));
        match arg.as_str() {
            "--runs" => {
                let v = value("a number")?;
                o.runs = v
                    .parse()
                    .ok()
                    .filter(|n| *n > 0)
                    .ok_or_else(|| format!("--runs needs a positive number, not '{v}'"))?;
            }
            "--only" => o.only = value("words")?.split(',').map(str::to_string).collect(),
            "--env" => {
                let v = value("KEY=VALUE")?;
                let (k, val) = v
                    .split_once('=')
                    .ok_or_else(|| format!("--env needs KEY=VALUE, not '{v}'"))?;
                o.env.push((k.to_string(), val.to_string()));
            }
            "--label" => o.label = value("a text")?,
            "--json" => o.json = Some(value("a file")?),
            "--target-dir" => o.target_dir = Some(value("a folder")?),
            "--edit" => {
                o.edit = match value("body, api or comment")?.as_str() {
                    "comment" => Edit::Comment,
                    "body" => Edit::Body,
                    "api" => Edit::Api,
                    other => {
                        return Err(format!(
                            "--edit must be body, api or comment, not '{other}'"
                        ))
                    }
                };
            }
            other => return Err(format!("unknown argument '{other}'")),
        }
    }
    Ok(o)
}

/// The loops selected by `--only` (every loop when it is empty).
pub fn selected(only: &[String]) -> Vec<Loop> {
    LOOPS
        .iter()
        .copied()
        .filter(|(name, _, _)| only.is_empty() || only.iter().any(|w| name.contains(w.as_str())))
        .collect()
}

/// One loop's result.
#[derive(Debug, Clone, PartialEq)]
pub struct Timing {
    /// Loop name.
    pub name: String,
    /// Seconds of every counted run.
    pub times: Vec<f64>,
    /// Machine load over the whole window.
    pub load: Option<f64>,
}

impl Timing {
    /// The fastest run.
    pub fn min(&self) -> f64 {
        self.times.iter().copied().fold(f64::MAX, f64::min)
    }

    /// The median run (the upper middle one for an even count, like the script).
    pub fn median(&self) -> f64 {
        let mut sorted = self.times.clone();
        sorted.sort_by(f64::total_cmp);
        sorted[sorted.len() / 2]
    }

    /// The slowest run.
    pub fn max(&self) -> f64 {
        self.times.iter().copied().fold(f64::MIN, f64::max)
    }

    /// The line printed for this loop.
    pub fn line(&self) -> String {
        let flag = if self.load.unwrap_or(0.0) > NOISY {
            " NOISY"
        } else {
            ""
        };
        format!(
            "{:14} min {:6.2} s  median {:6.2}  max {:6.2}  load {}{flag}",
            self.name,
            self.min(),
            self.median(),
            self.max(),
            fmt(self.load)
        )
    }

    /// The JSON line appended with `--json` (`json.dumps` of the script's dictionary).
    pub fn json_line(&self, label: &str, before: Option<f64>, after: Option<f64>) -> String {
        let runs = self
            .times
            .iter()
            .map(|t| Json::Float(crate::pyjson::round_to(*t, 2)))
            .collect();
        dumps(&Json::Object(vec![
            ("loop".into(), Json::Str(self.name.clone())),
            ("min".into(), Json::Float(self.min())),
            ("median".into(), Json::Float(self.median())),
            ("max".into(), Json::Float(self.max())),
            ("runs".into(), Json::Array(runs)),
            ("load".into(), optional(self.load)),
            ("label".into(), Json::Str(label.to_string())),
            ("load_before".into(), optional(before)),
            ("load_after".into(), optional(after)),
        ]))
    }
}

fn backup_dir(repo: &Repo) -> PathBuf {
    repo.path("target/loop-times-backup")
}

fn backup_path(repo: &Repo, rel: &str) -> PathBuf {
    backup_dir(repo).join(rel.replace('/', "__"))
}

/// Puts back the files an interrupted run left edited. Returns the paths restored.
pub fn restore_interrupted(repo: &Repo) -> Vec<String> {
    let mut restored = Vec::new();
    let Ok(entries) = fs::read_dir(backup_dir(repo)) else {
        return restored;
    };
    for entry in entries.filter_map(Result::ok) {
        let rel = entry.file_name().to_string_lossy().replace("__", "/");
        if let Ok(bytes) = fs::read(entry.path()) {
            if fs::write(repo.path(&rel), bytes).is_ok() {
                let _ = fs::remove_file(entry.path());
                restored.push(rel);
            }
        }
    }
    restored.sort();
    restored
}

/// An edit in progress: restores the original bytes when dropped.
struct Edited<'a> {
    repo: &'a Repo,
    rel: &'a str,
    original: Vec<u8>,
}

impl<'a> Edited<'a> {
    fn begin(repo: &'a Repo, rel: &'a str, edit: Edit) -> Result<Self, String> {
        let path = repo.path(rel);
        let original = fs::read(&path).map_err(|e| format!("cannot read {rel}: {e}"))?;
        let backup = backup_path(repo, rel);
        if let Some(folder) = backup.parent() {
            fs::create_dir_all(folder)
                .map_err(|e| format!("cannot create the backup folder: {e}"))?;
        }
        fs::write(&backup, &original).map_err(|e| format!("cannot save {rel}: {e}"))?;
        let n = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let mut edited = original.clone();
        edited.extend_from_slice(edit.snippet(n).as_bytes());
        fs::write(&path, edited).map_err(|e| format!("cannot edit {rel}: {e}"))?;
        Ok(Self {
            repo,
            rel,
            original,
        })
    }
}

impl Drop for Edited<'_> {
    fn drop(&mut self) {
        if fs::write(self.repo.path(self.rel), &self.original).is_ok() {
            let _ = fs::remove_file(backup_path(self.repo, self.rel));
        }
    }
}

fn run_cargo(repo: &Repo, args: &[&str], env: &[(String, String)]) -> Result<f64, String> {
    let start = Instant::now();
    let output = crate::quiet::command("cargo")
        .args(args)
        .envs(env.iter().map(|(k, v)| (k, v)))
        .current_dir(repo.root())
        .output()
        .map_err(|e| format!("cannot start cargo: {e}"))?;
    let elapsed = start.elapsed().as_secs_f64();
    if output.status.success() {
        Ok(elapsed)
    } else {
        let text = String::from_utf8_lossy(&output.stdout).into_owned()
            + &String::from_utf8_lossy(&output.stderr);
        let chars: Vec<char> = text.chars().collect();
        Err(format!(
            "{}\ncargo {} failed",
            chars[chars.len().saturating_sub(1500)..]
                .iter()
                .collect::<String>(), // fixed: the script showed 1500 characters
            args.join(" ")
        ))
    }
}

fn edited_run(
    repo: &Repo,
    args: &[&str],
    rel: &str,
    edit: Edit,
    env: &[(String, String)],
) -> Result<f64, String> {
    let _guard = Edited::begin(repo, rel, edit)?;
    run_cargo(repo, args, env)
}

fn measure(
    repo: &Repo,
    spec: Loop,
    options: &Options,
    env: &[(String, String)],
) -> Result<Timing, String> {
    let (name, args, rel) = spec;
    let meter = Sampler::start();
    edited_run(repo, args, rel, options.edit, env)?; // warm-up: builds whatever the variant needs
    run_cargo(repo, args, env)?; // restore pass: the revert changed the file again
    let mut times = Vec::new();
    for _ in 0..options.runs {
        times.push(edited_run(repo, args, rel, options.edit, env)?);
    }
    Ok(Timing {
        name: name.to_string(),
        times,
        load: meter.stop(),
    })
}

/// The `loop-times` command.
///
/// # Errors
/// A message for bad arguments, a failing cargo or an unwritable `--json` file.
pub fn run(repo: &Repo, rest: &[String]) -> Result<Report, String> {
    let options = parse_args(rest)?;
    let out: &mut dyn Write = &mut std::io::stdout();
    for rel in restore_interrupted(repo) {
        say(out, &format!("restored {rel} from an interrupted run"));
    }
    let mut env = options.env.clone();
    if let Some(dir) = &options.target_dir {
        env.push((
            "CARGO_TARGET_DIR".to_string(),
            repo.path(dir).to_string_lossy().to_string(),
        ));
    }
    let before = sample(2.0);
    say(
        out,
        &format!(
            "label \"{}\", {} runs, machine busy before: {}",
            options.label,
            options.runs,
            fmt(before)
        ),
    );
    let mut lines = Vec::new();
    let mut timings = Vec::new();
    for spec in selected(&options.only) {
        let timing = measure(repo, spec, &options, &env)?;
        say(out, &timing.line());
        timings.push(timing);
    }
    let after = sample(2.0);
    say(out, &format!("machine busy after: {}", fmt(after)));
    if let Some(path) = &options.json {
        for timing in &timings {
            lines.push(timing.json_line(&options.label, before, after));
        }
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .map_err(|e| format!("cannot open {path}: {e}"))?;
        for line in lines {
            writeln!(file, "{line}").map_err(|e| format!("cannot write {path}: {e}"))?;
        }
    }
    Ok(Report::new())
}

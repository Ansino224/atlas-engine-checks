//! The command `atlas-ci train` and its real [`Host`]: git in the main checkout, `scripts/merge.py
//! --train` for each merge (generated-file conflicts, the Lead notes, the merge commit), the CI
//! tool built from the tree under test into `target/ci-train`, and every run through
//! `scripts/res.py` (the machine is the owner's own computer).
//!
//! ```text
//! atlas-ci train [--dry-run] [--base REV] [--notes DIR] [--jobs N] [--skip-t1-check] <branch>...
//! ```
//!
//! - `--dry-run` prints the plan (each branch's change, never-batch reason, T1 evidence and
//!   notes; the trains) and changes nothing; it runs anywhere.
//! - `--notes DIR` holds, for a branch `agent/x`, the Lead notes `agent-x.toml` (the input of
//!   `scripts/record.py`) and the merge message `agent-x.txt` (one line).
//! - A branch is taken only with a green T1 of its head (a passed, complete `t1` row of the
//!   history of the worktree that has it checked out, for its commit or its tree);
//!   `--skip-t1-check` takes it anyway.
//!
//! The outcome of every train is appended to `target/ci/train.jsonl`.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use atlas_mcp::Json;

use crate::console::say;
use crate::repo::Repo;
use crate::report::Report;
use crate::select::Workspace;
use crate::train::{plan_groups, run_group, Candidate, GroupResult, Host, Probe, Verdict};

/// Where the tool under test is built (not `target/ci-tool`, which may be the running program).
const TOOL_DIR: &str = "target/ci-train"; // fixed: the train's own build of atlas-ci
/// The record of the trains, under the target folder.
const RECORD: &str = "ci/train.jsonl"; // fixed: next to history.jsonl
/// The reports of the train's runs, under the target folder.
const REPORTS: &str = "ci/train"; // fixed: one report per run of a train
/// Build jobs of the train's builds and runs unless `--jobs` says otherwise.
const DEFAULT_JOBS: &str = "6"; // fixed: half of the 12 threads (owner decision 17)

/// The command line of `train`.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct TrainArgs {
    /// `--dry-run`.
    pub dry_run: bool,
    /// `--base REV` (default `main`).
    pub base: String,
    /// `--notes DIR`.
    pub notes: Option<PathBuf>,
    /// `--jobs N`.
    pub jobs: String,
    /// `--skip-t1-check`.
    pub skip_t1_check: bool,
    /// The branches, in order.
    pub branches: Vec<String>,
}

/// Parses the arguments after `train`.
///
/// # Errors
/// A message for an unknown option, an option without its value, or no branch.
pub fn parse_args(rest: &[String]) -> Result<TrainArgs, String> {
    let mut args = TrainArgs {
        base: "main".to_string(),
        jobs: DEFAULT_JOBS.to_string(),
        ..TrainArgs::default()
    };
    let mut words = rest.iter();
    while let Some(word) = words.next() {
        let mut value = |name: &str| {
            words
                .next()
                .cloned()
                .ok_or_else(|| format!("{name} needs a value"))
        };
        match word.as_str() {
            "--dry-run" => args.dry_run = true,
            "--skip-t1-check" => args.skip_t1_check = true,
            "--base" => args.base = value("--base")?,
            "--notes" => args.notes = Some(PathBuf::from(value("--notes")?)),
            "--jobs" => args.jobs = value("--jobs")?,
            other if other.starts_with("--") => {
                return Err(format!(
                    "unknown argument '{other}' (use --dry-run, --base, --notes, --jobs or --skip-t1-check)"
                ))
            }
            branch => args.branches.push(branch.to_string()),
        }
    }
    if args.branches.is_empty() {
        return Err("name at least one branch".to_string());
    }
    Ok(args)
}

fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    let out = crate::quiet::command("git")
        .args(args)
        .current_dir(root)
        .output()
        .map_err(|e| format!("cannot start git: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(format!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

/// The file stem of a branch's notes: `agent/x` is `agent-x`.
pub fn notes_stem(branch: &str) -> String {
    branch.replace(['/', '\\'], "-")
}

/// A passed, complete T1 row of `history` (JSON lines) for the commit `head` (full hash) or the
/// tree `tree`: its commit, or `None`.
pub fn t1_evidence(history: &str, head: &str, tree: &str) -> Option<String> {
    history.lines().rev().find_map(|line| {
        let row = atlas_mcp::parse(line).ok()?;
        let word = |key: &str| match row.get(key) {
            Some(Json::Str(s)) => s.clone(),
            _ => String::new(),
        };
        let flag = |key: &str| matches!(row.get(key), Some(Json::Bool(true)));
        let commit = word("commit");
        let ours = (!commit.is_empty() && head.starts_with(&commit) && !flag("dirty"))
            || (!tree.is_empty() && word("tree") == tree);
        (word("tier") == "t1" && flag("passed") && !flag("partial") && ours).then_some(commit)
    })
}

/// The worktree folders by branch, from `git worktree list --porcelain`.
fn worktrees(root: &Path) -> Vec<(String, PathBuf)> {
    let text = git(root, &["worktree", "list", "--porcelain"]).unwrap_or_default();
    let mut found = Vec::new();
    let mut path = None;
    for line in text.lines() {
        if let Some(p) = line.strip_prefix("worktree ") {
            path = Some(PathBuf::from(p));
        } else if let Some(b) = line.strip_prefix("branch refs/heads/") {
            if let Some(p) = path.take() {
                found.push((b.to_string(), p));
            }
        }
    }
    found
}

/// What the plan knows of one branch.
struct Entry {
    candidate: Candidate,
    head: String,
    t1: Option<String>,
    notes: Option<(PathBuf, String)>,
}

fn gather(repo: &Repo, args: &TrainArgs) -> Result<Vec<Entry>, String> {
    let root = repo.root();
    let metadata = crate::metadata::load(repo)?;
    let ws = Workspace::from_packages(&metadata.packages);
    let extras = crate::inputs::load(repo)?;
    let trees = worktrees(root);
    let mut entries = Vec::new();
    for branch in &args.branches {
        let head = git(root, &["rev-parse", "--verify", branch])?
            .trim()
            .to_string();
        let tree = git(root, &["rev-parse", &format!("{branch}^{{tree}}")])?
            .trim()
            .to_string();
        let range = format!("{}...{branch}", args.base);
        let changed: Vec<String> = git(root, &["diff", "--name-only", &range])?
            .lines()
            .map(str::to_string)
            .collect();
        let t1 = trees
            .iter()
            .filter(|(b, _)| b == branch)
            .find_map(|(_, dir)| {
                let history = std::fs::read_to_string(dir.join("target/ci/history.jsonl")).ok()?;
                t1_evidence(&history, &head, &tree)
            });
        let notes = args.notes.as_ref().and_then(|dir| {
            let stem = notes_stem(branch);
            let message = std::fs::read_to_string(dir.join(format!("{stem}.txt"))).ok()?;
            Some((dir.join(format!("{stem}.toml")), message.trim().to_string()))
        });
        entries.push(Entry {
            candidate: Candidate::new(branch, changed, &ws, &extras),
            head,
            t1,
            notes,
        });
    }
    Ok(entries)
}

/// The plan lines of the entries and why a branch is left out (`None`: it may go).
fn plan_lines(entries: &[Entry], args: &TrainArgs, out: &mut Vec<String>) -> Vec<Option<String>> {
    out.push(format!("train plan (base {})", args.base));
    let mut refused = Vec::new();
    for e in entries {
        let c = &e.candidate;
        let reach = match c.selection.names() {
            None => "every package".to_string(),
            Some(names) if names.is_empty() => "no package (T0 only)".to_string(),
            Some(names) => format!("{} packages: {}", names.len(), names.join(", ")),
        };
        let t1 =
            e.t1.as_ref()
                .map_or_else(|| "none found".to_string(), |c| format!("passed at {c}"));
        let notes =
            e.notes.as_ref().map_or(
                "missing",
                |(p, _)| {
                    if p.is_file() {
                        "found"
                    } else {
                        "missing"
                    }
                },
            );
        out.push(format!(
            "  {} {}: {} files; reaches {reach}; T1 {t1}; notes {notes}",
            c.branch,
            e.head.get(..8).unwrap_or(&e.head),
            c.changed.len()
        ));
        if let Some(why) = &c.never_batch {
            out.push(format!("    never batched: {why}"));
        }
        let refuse = if c.changed.is_empty() {
            Some("no change against the base".to_string())
        } else if e.t1.is_none() && !args.skip_t1_check {
            Some("no green T1 of its head (--skip-t1-check takes it anyway)".to_string())
        } else if !args.dry_run && notes != "found" {
            Some("no notes (--notes DIR with <branch>.toml and <branch>.txt)".to_string())
        } else {
            None
        };
        if let Some(why) = &refuse {
            out.push(format!("    left out: {why}"));
        }
        refused.push(refuse);
    }
    refused
}

/// `atlas-ci train`.
///
/// # Errors
/// A message for bad arguments, or when the repository is not ready (not on `main`, a dirty
/// tree, a merge in progress).
pub fn run(repo: &Repo, rest: &[String]) -> Result<Report, String> {
    let args = parse_args(rest)?;
    let mut lines = Vec::new();
    let entries = gather(repo, &args)?;
    let refused = plan_lines(&entries, &args, &mut lines);
    let taken: Vec<&Candidate> = entries
        .iter()
        .zip(&refused)
        .filter(|(_, r)| r.is_none())
        .map(|(e, _)| &e.candidate)
        .collect();
    let groups = plan_groups(&taken);
    for (i, group) in groups.iter().enumerate() {
        let names: Vec<&str> = group.iter().map(|c| c.branch.as_str()).collect();
        let alone = group
            .first()
            .and_then(|c| c.never_batch.as_ref())
            .map_or(String::new(), |_| " (alone)".to_string());
        lines.push(format!("train {}: {}{alone}", i + 1, names.join(", ")));
    }
    let mut report = Report::new();
    if args.dry_run {
        lines.push("each train: merge every branch with scripts/merge.py --train onto train/<stamp>, regenerate, one T2; green: main fast-forwards to it (no push)".to_string());
        lines.push("red: suspects from the failing test's package, the failed step probed on the merge commits, the culprit dropped, one T2 for the rest".to_string());
        lines.push("dry run: nothing merged".to_string());
        for line in lines {
            report.note(line);
        }
        return Ok(report);
    }
    preflight(repo.root())?;
    let mut out = std::io::stdout();
    for line in &lines {
        say(&mut out, line);
    }
    let mut host = RealHost::new(repo.root(), &args, &entries);
    let mut red = false;
    for group in &groups {
        let result = run_group(&mut host, group)?;
        for line in &result.lines {
            say(&mut out, line);
        }
        host.record(group, &result);
        red |= result.blame.is_some();
        if result.blame.is_some() && result.landed.is_empty() {
            say(&mut out, "train stopped: the next trains wait for this one");
            break;
        }
    }
    if red {
        report.fail();
    }
    Ok(report)
}

fn preflight(root: &Path) -> Result<(), String> {
    let branch = git(root, &["rev-parse", "--abbrev-ref", "HEAD"])?;
    if branch.trim() != "main" {
        return Err(format!("refused: on '{}', not main", branch.trim()));
    }
    if !git(root, &["status", "--porcelain"])?.trim().is_empty() {
        return Err("refused: the working tree is not clean".to_string());
    }
    let merge_head = git(root, &["rev-parse", "--git-path", "MERGE_HEAD"])?;
    if root.join(merge_head.trim()).exists() {
        return Err("refused: a merge is in progress".to_string());
    }
    Ok(())
}

/// The real side effects of a train.
pub struct RealHost {
    root: PathBuf,
    base: String,
    jobs: String,
    train: String,
    notes: Vec<(String, PathBuf, String)>,
    tool: PathBuf,
    runs: usize,
    /// The last merge commit before `regenerate` amended it, and after.
    amended: Option<(String, String)>,
}

impl RealHost {
    fn new(root: &Path, args: &TrainArgs, entries: &[Entry]) -> Self {
        let exe = if cfg!(windows) {
            "atlas-ci.exe"
        } else {
            "atlas-ci"
        };
        Self {
            root: root.to_path_buf(),
            base: args.base.clone(),
            jobs: args.jobs.clone(),
            train: format!("train/{}", crate::run_report::now_unix()),
            notes: entries
                .iter()
                .filter_map(|e| {
                    let (toml, message) = e.notes.clone()?;
                    Some((e.candidate.branch.clone(), toml, message))
                })
                .collect(),
            tool: root.join(TOOL_DIR).join("debug").join(exe),
            runs: 0,
            amended: None,
        }
    }

    fn git(&self, args: &[&str]) -> Result<String, String> {
        git(&self.root, args)
    }

    /// A command at the train's share of the machine (`res.py`: below-normal priority).
    fn shared(&self, program: &str, args: &[String]) -> Command {
        let mut command = crate::quiet::command(crate::steps::PYTHON);
        command
            .args(["-I", "scripts/res.py", "--jobs", &self.jobs, program])
            .args(args)
            .current_dir(&self.root)
            .env("ATLAS_SKIP_HOOKS", "1");
        command
    }

    fn must(mut command: Command, what: &str) -> Result<(), String> {
        let status = command
            .status()
            .map_err(|e| format!("cannot start {what}: {e}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("{what} failed ({status})"))
        }
    }

    fn build_tool(&self) -> Result<(), String> {
        let args: Vec<String> = [
            "build",
            "-q",
            "--locked",
            "-p",
            "atlas-ci",
            "--target-dir",
            TOOL_DIR,
        ]
        .iter()
        .map(|s| (*s).to_string())
        .collect();
        Self::must(self.shared("cargo", &args), "the build of atlas-ci")
    }

    /// Runs the tool under test with `args` and reads its report.
    fn ci_run(&mut self, args: &[String], branches: &str) -> Verdict {
        self.runs += 1;
        let report = self.root.join("target").join(REPORTS).join(format!(
            "{}-{}.json",
            self.train.replace('/', "-"),
            self.runs
        ));
        let _ = std::fs::remove_file(&report);
        let mut all: Vec<String> = vec!["run".to_string()];
        all.extend(args.iter().cloned());
        all.extend(["--timings-json".to_string(), report.display().to_string()]);
        let tool = self.tool.display().to_string();
        let mut command = self.shared(&tool, &all);
        command
            .env(crate::run_report::BRANCHES_VAR, branches)
            .env("ATLAS_LOCK_PRIORITY", "high");
        let started = command.status();
        let text = std::fs::read_to_string(&report).unwrap_or_default();
        Verdict::from_report(&text).unwrap_or_else(|why| Verdict {
            passed: false,
            step: String::new(),
            note: format!(
                "no report ({why}); the run {}",
                started.map_or_else(|e| format!("could not start: {e}"), |s| s.to_string())
            ),
            tests: Vec::new(),
        })
    }

    /// Appends the outcome of one train to `target/ci/train.jsonl`.
    fn record(&self, group: &[&Candidate], result: &GroupResult) {
        let strings = |list: Vec<String>| Json::Array(list.into_iter().map(Json::Str).collect());
        let blame = result.blame.as_ref();
        let text = |f: &dyn Fn(&crate::train::Blame) -> String| {
            Json::Str(blame.map(f).unwrap_or_default())
        };
        let row = Json::Object(vec![
            (
                "started_unix".to_string(),
                Json::Int(i64::try_from(crate::run_report::now_unix()).unwrap_or(0)),
            ),
            ("train".to_string(), Json::Str(self.train.clone())),
            (
                "branches".to_string(),
                strings(group.iter().map(|c| c.branch.clone()).collect()),
            ),
            ("landed".to_string(), strings(result.landed.clone())),
            (
                "culprit".to_string(),
                text(&|b| b.branch.clone().unwrap_or_default()),
            ),
            ("step".to_string(), text(&|b| b.step.clone())),
            ("test".to_string(), text(&|b| b.test.clone())),
            ("cause".to_string(), text(&|b| b.cause.word().to_string())),
            (
                "gates".to_string(),
                Json::Int(i64::try_from(result.gates).unwrap_or(0)),
            ),
            (
                "probes".to_string(),
                Json::Int(i64::try_from(result.probes).unwrap_or(0)),
            ),
        ]);
        let path = self.root.join("target").join(RECORD);
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| {
                std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&path)
            })
            .and_then(|mut f| writeln!(f, "{}", crate::pyjson::dumps(&row)));
        if let Err(e) = written {
            say(
                &mut std::io::stderr(),
                &format!("warning: cannot write {}: {e}", path.display()),
            );
        }
    }
}

impl Host for RealHost {
    fn start(&mut self) -> Result<(), String> {
        self.amended = None;
        self.git(&["checkout", "-q", "-B", &self.train, &self.base])
            .map(|_| ())
    }

    fn merge(&mut self, branch: &str) -> Result<String, String> {
        let Some((_, toml, message)) = self.notes.iter().find(|(b, _, _)| b == branch) else {
            return Err(format!("no notes for {branch}"));
        };
        let mut command = crate::quiet::command(crate::steps::PYTHON);
        command
            .args(["-I", "scripts/merge.py", branch, "--notes"])
            .arg(toml)
            .args(["--message", message, "--train"])
            .current_dir(&self.root)
            .env("ATLAS_SKIP_HOOKS", "1");
        Self::must(
            command,
            &format!("merge.py {branch} (exit 2 is a conflict to resolve by hand)"),
        )?;
        Ok(self.git(&["rev-parse", "HEAD"])?.trim().to_string())
    }

    fn regenerate(&mut self) -> Result<(), String> {
        self.build_tool()?;
        let tool = self.tool.display().to_string();
        Self::must(self.shared(&tool, &["regen".to_string()]), "atlas-ci regen")?;
        for view in ["all", "index"] {
            let mut command = crate::quiet::command(crate::steps::PYTHON);
            command
                .args(["-I", "scripts/views.py", view])
                .current_dir(&self.root);
            Self::must(command, &format!("views.py {view}"))?;
        }
        let mut fmt = crate::quiet::command("cargo");
        fmt.args(["fmt", "--all"]).current_dir(&self.root);
        Self::must(fmt, "cargo fmt")?;
        if self.git(&["status", "--porcelain"])?.trim().is_empty() {
            return Ok(());
        }
        let before = self.git(&["rev-parse", "HEAD"])?.trim().to_string();
        self.git(&["add", "-A"])?;
        let mut amend = crate::quiet::command("git");
        amend
            .args(["commit", "-q", "--amend", "--no-edit"])
            .current_dir(&self.root)
            .env("ATLAS_SKIP_HOOKS", "1");
        Self::must(amend, "git commit --amend")?;
        let after = self.git(&["rev-parse", "HEAD"])?.trim().to_string();
        self.amended = Some((before, after));
        Ok(())
    }

    fn gate(&mut self, branches: &[String]) -> Result<Verdict, String> {
        Ok(self.ci_run(
            &["--tier".to_string(), "t2".to_string()],
            &branches.join(","),
        ))
    }

    fn probe(&mut self, commit: &str, probe: &Probe) -> Result<Verdict, String> {
        let commit = match &self.amended {
            Some((before, after)) if before == commit => after.clone(),
            _ => commit.to_string(),
        };
        self.git(&["checkout", "-q", "--detach", &commit])?;
        let args = [
            "--tier".to_string(),
            probe.tier.name().to_string(),
            "--only".to_string(),
            probe.step.clone(),
            "--base".to_string(),
            probe.base.clone(),
        ];
        let verdict = self.ci_run(&args, "");
        self.git(&["checkout", "-q", &self.train])?;
        Ok(verdict)
    }

    fn land(&mut self) -> Result<(), String> {
        self.git(&["checkout", "-q", "main"])?;
        self.git(&["merge", "-q", "--ff-only", &self.train])?;
        self.git(&["branch", "-q", "-d", &self.train]).map(|_| ())
    }

    fn stop(&mut self) -> Result<(), String> {
        self.git(&["checkout", "-q", "main"]).map(|_| ())
    }
}

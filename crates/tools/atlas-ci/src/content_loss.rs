//! `atlas-ci content-loss`: guards against overwriting a tracked file by mistake (a new document
//! created over an old one, a script that rewrites a file from a stale copy).
//!
//! Compares the working tree with `HEAD`, or, with `--base <rev>` (a run's `--base`), with the
//! merge base of `<rev>` and `HEAD`, so a loss the branch already committed is seen before the
//! merge: a tracked text file that loses more than half of its
//! lines, and at least 15 lines, fails. A rewrite that is meant is declared by listing the path
//! in `scripts/content-loss-allowed.txt` (one path per line, a reason after `#`), in the same
//! commit; the list is a review item, not a switch to leave on.
//!
//! Differences from `check-content-loss.ps1`: the old line count includes blank lines (the script
//! used `Measure-Object -Line`, which skips them, while git counts them in the removed lines), a
//! failing `git` is an error (exit code 2) instead of a silent pass, and the old version of a
//! file is only read when enough lines were removed to matter.

use crate::repo::Repo;
use crate::report::Report;

/// A file with fewer old lines than this is too small to judge.
const MIN_OLD_LINES: usize = 15; // fixed: the policy of the repository
/// A file must lose at least this many lines to be reported.
const MIN_REMOVED: usize = 15; // fixed: the policy of the repository
/// The file that lists the rewrites that are meant.
const ALLOWED_FILE: &str = "scripts/content-loss-allowed.txt";

/// Where the comparison gets its facts: the change summary and the old size of a file.
pub trait History {
    /// The output of `git diff HEAD --numstat`: `added<TAB>removed<TAB>path` per line.
    ///
    /// # Errors
    /// A message when git cannot run or fails.
    fn numstat(&self) -> Result<String, String>;
    /// The number of lines the file had in `HEAD`, `None` when it did not exist there.
    fn old_line_count(&self, path: &str) -> Option<usize>;
}

/// The history of a real git repository, compared with one revision.
pub struct Git<'a> {
    repo: &'a Repo,
    against: String,
}

impl<'a> Git<'a> {
    /// Looks at the git repository at the root of `repo`, compared with `HEAD`.
    pub fn new(repo: &'a Repo) -> Self {
        Self {
            repo,
            against: "HEAD".to_string(),
        }
    }

    /// Compared with the merge base of `base` and `HEAD`.
    ///
    /// # Errors
    /// A message when git cannot find the merge base.
    pub fn at_merge_base(repo: &'a Repo, base: &str) -> Result<Self, String> {
        let probe = Self::new(repo);
        let output = probe
            .git(&["merge-base", base, "HEAD"])
            .map_err(|error| format!("cannot run git: {error}"))?;
        let commit = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if !output.status.success() || commit.is_empty() {
            return Err(format!(
                "git merge-base {base} HEAD failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        Ok(Self {
            repo,
            against: commit,
        })
    }

    fn git(&self, args: &[&str]) -> std::io::Result<std::process::Output> {
        crate::quiet::command("git")
            .args(["-c", "core.safecrlf=false", "-c", "core.quotepath=false"])
            .args(args)
            .current_dir(self.repo.root())
            .output()
    }
}

impl History for Git<'_> {
    fn numstat(&self) -> Result<String, String> {
        let output = self
            .git(&["diff", &self.against, "--numstat"])
            .map_err(|error| format!("cannot run git: {error}"))?;
        if !output.status.success() {
            return Err(format!(
                "git diff {} failed: {}",
                self.against,
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    }

    fn old_line_count(&self, path: &str) -> Option<usize> {
        let output = self
            .git(&["show", &format!("{}:{path}", self.against)])
            .ok()?;
        if !output.status.success() {
            return None;
        }
        Some(String::from_utf8_lossy(&output.stdout).lines().count())
    }
}

/// The paths listed in the allowed file text: the part before `#`, trimmed, when not empty.
pub fn parse_allowed(text: &str) -> Vec<String> {
    text.lines()
        .map(|line| line.split('#').next().unwrap_or("").trim().to_string())
        .filter(|path| !path.is_empty())
        .collect()
}

/// Runs the check against any history.
///
/// # Errors
/// A message that says why the check could not run.
pub fn check_with(repo: &Repo, history: &dyn History) -> Result<Report, String> {
    check_labelled(repo, history, "HEAD")
}

/// Runs the check against any history; `against` names what the history compares with.
fn check_labelled(repo: &Repo, history: &dyn History, against: &str) -> Result<Report, String> {
    let allowed = if repo.is_file(ALLOWED_FILE) {
        parse_allowed(&repo.read_text(ALLOWED_FILE)?)
    } else {
        Vec::new()
    };
    let numstat = history.numstat()?;
    let mut report = Report::new();
    let mut checked = 0_usize;
    for line in numstat.lines() {
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() < 3 || parts[0] == "-" {
            continue; // binary file or not a numstat line
        }
        let (Ok(added), Ok(removed)) = (parts[0].parse::<usize>(), parts[1].parse::<usize>())
        else {
            continue;
        };
        let path = parts[2];
        checked += 1;
        if removed < MIN_REMOVED || allowed.iter().any(|a| a == path) {
            continue;
        }
        let Some(before) = history.old_line_count(path) else {
            continue;
        };
        if before >= MIN_OLD_LINES && removed * 2 > before {
            report.error(&format!(
                "{path} lost {removed} of {before} lines (and gained {added}); if this rewrite is meant, list the path in {ALLOWED_FILE} with the reason"
            ));
        }
    }
    if !report.failed() {
        report.note(format!(
            "content loss OK ({checked} changed files compared with {against})"
        ));
    }
    Ok(report)
}

/// Runs the check on the real repository.
///
/// # Errors
/// A message that says why the check could not run.
pub fn check(repo: &Repo) -> Result<Report, String> {
    check_with(repo, &Git::new(repo))
}

/// Runs the check against the merge base of `base` and `HEAD` when a base is given, against
/// `HEAD` otherwise.
///
/// # Errors
/// A message that says why the check could not run.
pub fn check_against(repo: &Repo, base: Option<&str>) -> Result<Report, String> {
    match base {
        None => check(repo),
        Some(base) => {
            let git = Git::at_merge_base(repo, base)?;
            check_labelled(repo, &git, &format!("the merge base of {base}"))
        }
    }
}

/// The `content loss` step of a run: against the merge base of the run's `--base` when given.
///
/// # Errors
/// A message when the check cannot run or finds a loss.
pub fn step(ctx: &crate::plan::Ctx<'_>, out: &mut dyn std::io::Write) -> Result<(), String> {
    let report = check_against(ctx.repo, ctx.plan.base.as_deref())?;
    for line in report.lines() {
        crate::console::say(out, line);
    }
    if report.failed() {
        Err("failed: content loss".to_string())
    } else {
        Ok(())
    }
}

/// The command entry point: `atlas-ci content-loss [--base <rev>]`.
///
/// # Errors
/// See [`check_against`]; an unknown argument.
pub fn run(repo: &Repo, args: &[String]) -> Result<Report, String> {
    match args {
        [] => check(repo),
        [flag, base] if flag == "--base" => check_against(repo, Some(base)),
        _ => Err("usage: atlas-ci content-loss [--base <rev>]".to_string()),
    }
}

//! `atlas-ci mutants --in-diff [--base REV]`: mutation testing of the lines a branch changed
//! ([ci-pipeline](../../../../docs/design/foundations/ci-pipeline.md) section 13).
//!
//! It computes the diff of the working tree (committed, staged, unstaged and untracked Rust files)
//! against the merge base with `main` (or `--base`), restricts `cargo mutants` to the packages
//! the diff touches and to the mutants that overlap the changed lines (`--in-diff`), and judges the
//! result: a survivor that is not listed in `scripts/mutants-survivors.txt` fails, a run that
//! leaves no result fails (never "0 survivors"), a mutant that times out counts as a survivor.
//! Equivalent mutants are excluded by `.cargo/mutants.toml`, as in the full run.
//!
//! **The source tree is never mutated.** `cargo mutants` mutates a copy of the tree; its own copy
//! walks the whole folder, which in the main checkout contains `.worktrees/` with other agents'
//! build output (locked files, "access denied"). So the tree is copied here first: exactly the
//! files git knows (tracked and untracked, not ignored), as they are on disk now, into
//! `target/mutants/tree`, and the tool runs there with `--in-place`. The original files are not
//! touched, so there is nothing to restore after a crash or Ctrl+C; the copy is rebuilt at the
//! next run. Build output goes to `target/mutants/cargo-target`, which persists between runs.
//!
//! A diff that only touches test code produces no mutants (cargo-mutants mutates code, not
//! tests): the run says so and passes. That is a limit, not a proof; mutate the code under
//! the changed tests by hand or with `--package`.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use crate::changes;
use crate::console::say;
use crate::mutants::{read_outcome, Outcome};
use crate::repo::Repo;
use crate::report::Report;
use crate::select::Workspace;

/// The committed list of survivors that are accepted, with a reason.
pub const LISTED: &str = "scripts/mutants-survivors.txt"; // fixed: the committed survivors list
/// Where the copy of the tree and the results live (under the cargo target folder of the repo).
const WORK: &str = "mutants"; // fixed: the folder under target/ that holds the mutation work

/// A mutant no test noticed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Survivor {
    /// Source file, relative to the repository (`/` separated).
    pub file: String,
    /// 1-based line of the mutation.
    pub line: u32,
    /// What was changed, as `cargo mutants` words it.
    pub what: String,
}

impl Survivor {
    /// `file:line: mutation`.
    pub fn text(&self) -> String {
        format!("{}:{}: {}", self.file, self.line, self.what)
    }
}

/// Reads the lines of `missed.txt` (`path:line:column: description`).
pub fn parse_missed(lines: &[String]) -> Vec<Survivor> {
    lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|raw| {
            let parts: Vec<&str> = raw.splitn(4, ':').collect();
            if let [file, line, column, what] = parts.as_slice() {
                if let (Ok(line), true) =
                    (line.trim().parse(), column.trim().parse::<u32>().is_ok())
                {
                    return Survivor {
                        file: file.replace('\\', "/"),
                        line,
                        what: what.trim().to_string(),
                    };
                }
            }
            Survivor {
                file: String::new(),
                line: 0,
                what: raw.trim().to_string(),
            }
        })
        .collect()
}

/// A survivor accepted in the committed list. Line numbers are not compared: they move.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    /// Source file.
    pub file: String,
    /// The mutation text.
    pub what: String,
}

/// Reads the committed list: `file | mutation | reason`, `#` for comments.
///
/// # Errors
/// A message naming the line that is not three non-empty fields.
pub fn parse_listed(source: &str) -> Result<Vec<Listed>, String> {
    let mut listed = Vec::new();
    for (index, raw) in source.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let fields: Vec<&str> = line.split(" | ").map(str::trim).collect();
        match fields.as_slice() {
            [file, what, reason] if !file.is_empty() && !what.is_empty() && !reason.is_empty() => {
                listed.push(Listed {
                    file: (*file).to_string(),
                    what: (*what).to_string(),
                });
            }
            _ => {
                return Err(format!(
                    "{LISTED}:{}: expected 'file | mutation | reason'",
                    index + 1
                ))
            }
        }
    }
    Ok(listed)
}

/// Splits survivors into the ones the list does not accept and the ones it does.
pub fn split(survivors: Vec<Survivor>, listed: &[Listed]) -> (Vec<Survivor>, Vec<Survivor>) {
    survivors
        .into_iter()
        .partition(|s| !listed.iter().any(|l| l.file == s.file && l.what == s.what))
}

/// The files a unified diff touches (`+++ b/<path>` lines), sorted and distinct.
pub fn parse_diff_files(diff: &str) -> Vec<String> {
    let mut files: Vec<String> = diff
        .lines()
        .filter_map(|l| l.strip_prefix("+++ b/"))
        .map(|p| p.trim().to_string())
        .collect();
    files.sort();
    files.dedup();
    files
}

/// The diff of a file that is new: every line added.
pub fn new_file_diff(path: &str, text: &str) -> String {
    let count = text.lines().count();
    let mut diff = format!(
        "diff --git a/{path} b/{path}\nnew file mode 100644\n--- /dev/null\n+++ b/{path}\n@@ -0,0 +1,{count} @@\n"
    );
    for line in text.lines() {
        diff.push('+');
        diff.push_str(line);
        diff.push('\n');
    }
    diff
}

/// The packages that own the touched Rust files, sorted.
pub fn touched_packages(files: &[String], ws: &Workspace) -> Vec<String> {
    let mut names: Vec<String> = files
        .iter()
        .filter(|f| Path::new(f.as_str()).extension().is_some_and(|e| e == "rs"))
        .filter_map(|f| ws.package_of(f))
        .map(|p| p.name.clone())
        .collect();
    names.sort();
    names.dedup();
    names
}

fn git(root: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let output = crate::quiet::command("git")
        .args(args)
        .current_dir(root)
        .output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(format!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

/// The diff of every Rust file against the merge base, with zero lines of context so only the
/// changed lines count, plus the untracked Rust files as new files.
///
/// # Errors
/// A message when git cannot compute it.
pub fn diff_text(root: &Path, base: Option<&str>) -> Result<String, String> {
    let from = changes::merge_base(root, base)?;
    let tracked = git(
        root,
        &["diff", "--no-renames", "--unified=0", &from, "--", "*.rs"],
    )?;
    let mut diff = String::from_utf8_lossy(&tracked).replace("\r\n", "\n");
    let untracked = git(
        root,
        &[
            "ls-files",
            "--others",
            "--exclude-standard",
            "-z",
            "--",
            "*.rs",
        ],
    )?;
    for path in changes::parse_names(&untracked) {
        if let Ok(text) = fs::read_to_string(root.join(&path)) {
            diff.push_str(&new_file_diff(&path, &text.replace("\r\n", "\n")));
        }
    }
    Ok(diff)
}

/// Copies the files git knows (tracked and untracked, not ignored) as they are on disk into
/// `dest`, which is emptied first. Returns the number of files.
///
/// # Errors
/// A message naming the file that cannot be copied.
pub fn copy_tree(root: &Path, dest: &Path) -> Result<usize, String> {
    let listing = git(
        root,
        &[
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ],
    )?;
    if dest.exists() {
        fs::remove_dir_all(dest).map_err(|e| format!("cannot clear {}: {e}", dest.display()))?;
    }
    let mut copied = 0;
    for path in changes::parse_names(&listing) {
        let from = root.join(&path);
        if !from.is_file() {
            continue; // deleted in the working tree
        }
        let to = dest.join(&path);
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
        }
        fs::copy(&from, &to).map_err(|e| format!("cannot copy {path}: {e}"))?;
        copied += 1;
    }
    Ok(copied)
}

/// What the command line asks for.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct DiffArgs {
    /// `--base REV`.
    pub base: Option<String>,
    /// `--max-survivors N`: unlisted survivors tolerated (default 0).
    pub max_survivors: usize,
    /// `--package a,b`: mutate only these (still limited to the touched ones when empty).
    pub packages: Vec<String>,
}

/// Runs `cargo mutants` for the copied tree: the tree, the patch file, the packages and the
/// result folder.
pub type ToolFn = dyn Fn(&Path, &Path, &[String], &Path) -> Result<ToolRun, String>;

/// What the tool did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolRun {
    /// It tested the mutants and left result files.
    Ran,
    /// No mutant overlaps the diff (for example it only changes tests): nothing to judge.
    NoMutants,
}

/// Property-test cases per test while a mutant is judged. A mutant only has to be caught by
/// some test, so sixteen cases per property keep the killers (they are deterministic failures) and
/// cut the time of a run several times; a mutant that only a long property run would catch shows
/// as a survivor, never as a false "caught". A caller who set `PROPTEST_CASES` keeps its value.
#[must_use]
pub fn proptest_cases_for_mutation(existing: Option<&str>) -> String {
    existing.unwrap_or("16").to_string()
}

/// Most mutation jobs run at once: more would fight the build lock and the cores.
const MOST_JOBS: usize = 8; // fixed: more jobs fight the build lock and the cores

/// The number of parallel mutation jobs from `ATLAS_MUTANTS_JOBS`: one when it is unset, zero or
/// not a number, at most `MOST_JOBS` (8).
#[must_use]
pub fn jobs_from(value: Option<&str>) -> usize {
    value
        .and_then(|text| text.trim().parse::<usize>().ok())
        .map_or(1, |jobs| jobs.clamp(1, MOST_JOBS))
}

/// The cargo-mutants flags for `jobs` jobs: one job mutates the copy in place with the shared
/// target folder; several jobs let cargo-mutants make one copy per job, each with its own copy of
/// the warm `target/` (a cold target would cost the whole build again in every job).
#[must_use]
pub fn parallel_flags(jobs: usize) -> Vec<String> {
    if jobs <= 1 {
        return vec!["--in-place".to_string()];
    }
    ["--jobs", &jobs.to_string(), "--copy-target", "true"]
        .map(String::from)
        .to_vec()
}

/// True for the half-written files a linker leaves behind (`name.exe.tmp0`); they can stay locked
/// by a running process and are never needed.
fn is_temporary(name: &str) -> bool {
    name.rsplit('.')
        .next()
        .and_then(|ext| ext.strip_prefix("tmp"))
        .is_some_and(|rest| rest.bytes().all(|b| b.is_ascii_digit()))
}

/// Copies the directory `from` into `to` with everything below it. Returns the number of files.
///
/// # Errors
/// A message naming the path that cannot be read or written.
pub fn copy_dir_all(from: &Path, to: &Path) -> Result<usize, String> {
    fs::create_dir_all(to).map_err(|e| format!("cannot create {}: {e}", to.display()))?;
    let mut copied = 0;
    for entry in fs::read_dir(from).map_err(|e| format!("cannot read {}: {e}", from.display()))? {
        let entry = entry.map_err(|e| format!("cannot read {}: {e}", from.display()))?;
        let target = to.join(entry.file_name());
        let kind = entry
            .file_type()
            .map_err(|e| format!("cannot inspect {}: {e}", entry.path().display()))?;
        if kind.is_dir() {
            copied += copy_dir_all(&entry.path(), &target)?;
        } else if kind.is_file() && !is_temporary(&entry.file_name().to_string_lossy()) {
            fs::copy(entry.path(), &target)
                .map_err(|e| format!("cannot copy {}: {e}", entry.path().display()))?;
            copied += 1;
        }
    }
    Ok(copied)
}

/// The real tool: `cargo mutants --in-diff` in the copy, at the priority of the run. With
/// `ATLAS_MUTANTS_JOBS=N` (N above one) the mutants run in N parallel copies.
///
/// # Errors
/// A message when `cargo` cannot start.
pub fn run_tool(
    tree: &Path,
    patch: &Path,
    packages: &[String],
    out_dir: &Path,
) -> Result<ToolRun, String> {
    let jobs = jobs_from(std::env::var("ATLAS_MUTANTS_JOBS").ok().as_deref());
    let mut args = vec!["mutants".to_string()];
    args.extend(parallel_flags(jobs));
    args.extend([
        "--in-diff".to_string(),
        patch.to_string_lossy().into_owned(),
    ]);
    for package in packages {
        args.push("--package".to_string());
        args.push(package.clone());
    }
    let target = out_dir.parent().unwrap_or(tree).join("cargo-target");
    // `--list` builds nothing: an empty list means no mutant overlaps the diff, which is not a
    // missing result.
    let mut list_args = args.clone();
    list_args.push("--list".to_string());
    let listing = crate::locked::prepare("cargo", &list_args, false)
        .current_dir(tree)
        .envs(crate::exec::mutation_cache(tree))
        .env("CARGO_TARGET_DIR", &target)
        .stderr(Stdio::null())
        .output()
        .map_err(|e| format!("cannot start cargo: {e}"))?;
    if listing.status.success() && listing.stdout.iter().all(u8::is_ascii_whitespace) {
        return Ok(ToolRun::NoMutants);
    }
    args.extend(
        ["--output"]
            .map(String::from)
            .into_iter()
            .chain([out_dir.to_string_lossy().into_owned()])
            .chain(["--no-shuffle", "--colors", "never"].map(String::from)),
    );
    // exit 2 = survivors, 3 = timeouts, 0 = all caught: judged from the result files.
    let cases = proptest_cases_for_mutation(std::env::var("PROPTEST_CASES").ok().as_deref());
    let mut command =
        crate::locked::prepare("cargo", &args, crate::locked::low_priority_requested());
    // The mutation builds share the repository's compile cache (L-ci-17).
    command
        .current_dir(tree)
        .envs(crate::exec::mutation_cache(tree))
        .env("PROPTEST_CASES", cases);
    if jobs > 1 {
        // The copies take `tree/target`; seed it from the warm folder of the last run.
        let seed = tree.join("target");
        if target.is_dir() && !seed.exists() {
            copy_dir_all(&target, &seed)?;
        }
    } else {
        command.env("CARGO_TARGET_DIR", &target);
    }
    command
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .status()
        .map_err(|e| format!("cannot start cargo: {e}"))?;
    Ok(ToolRun::Ran)
}

/// Parses the arguments after `--in-diff` mode was chosen.
///
/// # Errors
/// A message for an unknown argument or a missing value.
pub fn parse_args(rest: &[String]) -> Result<DiffArgs, String> {
    let mut args = DiffArgs::default();
    let mut iter = rest.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--in-diff" => {}
            "--base" => args.base = Some(iter.next().ok_or("--base needs a revision")?.clone()),
            "--max-survivors" => {
                let value = iter.next().ok_or("--max-survivors needs a number")?;
                args.max_survivors = value
                    .parse()
                    .map_err(|_| format!("--max-survivors needs a number, not '{value}'"))?;
            }
            "--package" | "-p" => {
                let value = iter.next().ok_or("--package needs a crate name")?;
                args.packages.extend(
                    value
                        .split(',')
                        .filter(|n| !n.is_empty())
                        .map(str::to_string),
                );
            }
            other => return Err(format!("unknown argument '{other}'")),
        }
    }
    Ok(args)
}

/// The work folder: `target/mutants` of the repository (ignored by git, never copied).
fn work_dir(repo: &Repo) -> PathBuf {
    repo.path("target").join(WORK)
}

/// Runs the mutation test of the diff and judges it.
///
/// # Errors
/// A message when the diff, the copy or the tool cannot run.
pub fn run_in_diff(
    repo: &Repo,
    args: &DiffArgs,
    ws: &Workspace,
    tool: &ToolFn,
    out: &mut dyn Write,
) -> Result<Report, String> {
    let mut report = Report::new();
    let diff = diff_text(repo.root(), args.base.as_deref())?;
    let files = parse_diff_files(&diff);
    let mut packages = touched_packages(&files, ws);
    if !args.packages.is_empty() {
        packages.retain(|p| args.packages.contains(p));
    }
    if packages.is_empty() {
        say(
            out,
            "mutants on the diff: no Rust code changed in any package, nothing to mutate",
        );
        return Ok(report);
    }
    let work = work_dir(repo);
    let tree = work.join("tree");
    let results = work.join("in-diff");
    let patch = work.join("in-diff.patch");
    fs::create_dir_all(&work).map_err(|e| format!("cannot create {}: {e}", work.display()))?;
    fs::write(&patch, &diff).map_err(|e| format!("cannot write the patch: {e}"))?;
    let copied = copy_tree(repo.root(), &tree)?;
    say(
        out,
        &format!(
            "== mutants on the diff: {} (copy of {copied} files, tool runs in target/{WORK}/tree)",
            packages.join(", ")
        ),
    );
    if results.exists() {
        let _ = fs::remove_dir_all(&results);
    }
    if tool(&tree, &patch, &packages, &results)? == ToolRun::NoMutants {
        say(
            out,
            "mutants on the diff: no mutant overlaps the changed lines (a diff of tests only has none); nothing to judge",
        );
        return Ok(report);
    }
    judge(repo, args, &results, &mut report, out)?;
    Ok(report)
}

fn judge(
    repo: &Repo,
    args: &DiffArgs,
    results: &Path,
    report: &mut Report,
    out: &mut dyn Write,
) -> Result<(), String> {
    let listed_text = if repo.is_file(LISTED) {
        repo.read_text(LISTED)?
    } else {
        String::new()
    };
    let listed = parse_listed(&listed_text)?;
    match read_outcome(results) {
        Outcome::NoResult => {
            say(out, "cargo-mutants produced no result");
            report.finding("no result from cargo-mutants on the diff");
        }
        Outcome::Survivors(lines) => {
            let mut all = parse_missed(&lines);
            let timeouts = fs::read_to_string(results.join("mutants.out").join("timeout.txt"))
                .unwrap_or_default();
            all.extend(parse_missed(
                &timeouts.lines().map(str::to_string).collect::<Vec<_>>(),
            ));
            let (unlisted, accepted) = split(all, &listed);
            for survivor in &accepted {
                say(out, &format!("listed: {}", survivor.text()));
            }
            for survivor in &unlisted {
                say(out, &format!("survivor: {}", survivor.text()));
            }
            say(
                out,
                &format!(
                    "mutants on the diff: {} survivors not listed, {} listed",
                    unlisted.len(),
                    accepted.len()
                ),
            );
            if unlisted.len() > args.max_survivors {
                report.finding(format!(
                    "{} survivors on the diff (limit {}): add a test, or list the mutation in {LISTED} with a reason",
                    unlisted.len(),
                    args.max_survivors
                ));
            }
        }
    }
    Ok(())
}

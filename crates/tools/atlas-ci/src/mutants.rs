//! `atlas-ci mutants`: automated mutation testing per crate (formerly `scripts/mutants.ps1`,
//! audit action Q4). `cargo mutants` changes the code one small way at a time and checks that a
//! test fails; a mutant no test notices is a "survivor", a behaviour the tests do not pin down.
//! The survivors of each crate are written to `target/mutants/<crate>.txt`.
//!
//! ```text
//! atlas-ci mutants --package atlas-handles            one crate
//! atlas-ci mutants --package atlas-handles,atlas-config
//! atlas-ci mutants --all                              every engine crate (hours; run it at night)
//! atlas-ci mutants --package atlas-sim --max-survivors 0    fail when anything survives
//! ```
//!
//! Needs `cargo install cargo-mutants --locked`. Equivalent mutants (a change that cannot alter
//! behaviour) are listed in `.cargo/mutants.toml` with the reason, never silently skipped.
//!
//! A crate for which `cargo mutants` leaves no `outcomes.json` (for example a denied copy of the
//! tree) counts as failed: that is never "0 survivors". Differences from the script: the progress
//! of `cargo mutants` (standard error) appears live and only the last three lines of its standard
//! output are repeated; a crate without a result is reported on its own line instead of under
//! "too many survivors".

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::Stdio;

use crate::console::say;
use crate::repo::Repo;
use crate::report::Report;

/// What the command line asks for.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Args {
    /// The crates to test, in the order given.
    pub packages: Vec<String>,
    /// `--all`: every crate folder under `crates/*/`.
    pub all: bool,
    /// `--max-survivors N`: fail a crate with more survivors; `None` never fails on survivors.
    pub max_survivors: Option<usize>,
    /// `--in-place`: mutate the real tree instead of a copy of the files git knows.
    pub in_place: bool,
}

/// Parses the arguments after `mutants`.
///
/// # Errors
/// A message for an unknown argument or a missing or malformed value.
pub fn parse_args(rest: &[String]) -> Result<Args, String> {
    let mut args = Args::default();
    let mut iter = rest.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--all" => args.all = true,
            "--in-place" => args.in_place = true,
            "--package" | "-p" => {
                let value = iter.next().ok_or("--package needs a crate name")?;
                args.packages.extend(
                    value
                        .split(',')
                        .filter(|n| !n.is_empty())
                        .map(str::to_string),
                );
            }
            "--max-survivors" => {
                let value = iter.next().ok_or("--max-survivors needs a number")?;
                args.max_survivors = Some(
                    value
                        .parse()
                        .map_err(|_| format!("--max-survivors needs a number, not '{value}'"))?,
                );
            }
            other => return Err(format!("unknown argument '{other}'")),
        }
    }
    Ok(args)
}

/// What `cargo mutants` left for one crate.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// No `outcomes.json`: the tool itself failed.
    NoResult,
    /// The missed mutants, one per line of `missed.txt`.
    Survivors(Vec<String>),
}

/// Reads the result folder of one crate (`<dir>/mutants.out`).
pub fn read_outcome(dir: &Path) -> Outcome {
    let out = dir.join("mutants.out");
    if !out.join("outcomes.json").is_file() {
        return Outcome::NoResult;
    }
    let list = fs::read_to_string(out.join("missed.txt")).unwrap_or_default();
    Outcome::Survivors(list.lines().map(str::to_string).collect())
}

/// The crate folders of the repository: `crates/<family>/<crate>`, by name.
pub fn all_crates(repo: &Repo) -> Vec<String> {
    let mut names = Vec::new();
    let Ok(families) = fs::read_dir(repo.path("crates")) else {
        return names;
    };
    for family in families.filter_map(Result::ok) {
        let Ok(members) = fs::read_dir(family.path()) else {
            continue;
        };
        for member in members.filter_map(Result::ok) {
            if member.path().is_dir() {
                names.push(member.file_name().to_string_lossy().to_string());
            }
        }
    }
    names.sort();
    names
}

/// Runs `cargo mutants` for one crate into `dir`; its standard error is the console, the last
/// lines of its standard output are returned. A non-zero exit is normal (survivors) and is judged
/// from the result files.
fn run_tool(tree: &Repo, name: &str, dir: &Path) -> Result<Vec<String>, String> {
    let output = crate::quiet::command("cargo")
        .args(["mutants", "--in-place", "--package", name, "--output"])
        .arg(dir)
        .args(["--no-shuffle", "--colors", "never"])
        .current_dir(tree.root())
        .envs(crate::exec::mutation_cache(tree.root()))
        .env(
            "PROPTEST_CASES",
            crate::mutants_diff::proptest_cases_for_mutation(
                std::env::var("PROPTEST_CASES").ok().as_deref(),
            ),
        )
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| format!("cannot start cargo: {e}"))?;
    let text = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<String> = text.lines().map(str::to_string).collect();
    Ok(lines[lines.len().saturating_sub(3)..].to_vec()) // fixed: the script showed the last three lines
}

/// Runs `cargo mutants` for one crate: the repository, the crate name and the result folder; returns
/// the lines to show.
pub type ToolFn = dyn Fn(&Repo, &str, &Path) -> Result<Vec<String>, String>;

/// Runs the crates in order and judges them. `tool` runs `cargo mutants` for one crate (a fake in
/// tests); progress goes to `out`.
///
/// # Errors
/// A message when no crate is selected or the tool cannot start.
pub fn run_with(
    repo: &Repo,
    rest: &[String],
    tool: &ToolFn,
    out: &mut dyn Write,
) -> Result<Report, String> {
    let args = parse_args(rest)?;
    let crates = if args.all {
        all_crates(repo)
    } else {
        args.packages
    };
    if crates.is_empty() {
        return Err("give --package <crate> or --all".to_string());
    }
    let results = repo.path("target/mutants");
    fs::create_dir_all(&results).map_err(|e| format!("cannot create target/mutants: {e}"))?;
    let mut report = Report::new();
    let mut too_many = Vec::new();
    let mut no_result = Vec::new();
    for name in &crates {
        say(out, &format!("== mutants: {name} =="));
        let dir = results.join(name);
        for line in tool(repo, name, &dir)? {
            say(out, &line);
        }
        match read_outcome(&dir) {
            Outcome::NoResult => {
                say(out, &format!("{name} : cargo-mutants produced no result"));
                no_result.push(name.as_str());
            }
            Outcome::Survivors(list) => {
                let file = results.join(format!("{name}.txt"));
                let mut text = list.join("\n");
                if !list.is_empty() {
                    text.push('\n');
                }
                fs::write(&file, text).map_err(|e| format!("cannot write {name}.txt: {e}"))?;
                say(
                    out,
                    &format!(
                        "{name} : {} survivors (list: target/mutants/{name}.txt)",
                        list.len()
                    ),
                );
                if args.max_survivors.is_some_and(|max| list.len() > max) {
                    too_many.push(name.as_str());
                }
            }
        }
    }
    if !no_result.is_empty() {
        report.finding(format!(
            "no result from cargo-mutants: {}",
            no_result.join(", ")
        ));
    }
    if !too_many.is_empty() {
        report.finding(format!("too many survivors: {}", too_many.join(", ")));
    }
    Ok(report)
}

/// The `mutants` command.
///
/// # Errors
/// See [`run_with`].
pub fn run(repo: &Repo, rest: &[String]) -> Result<Report, String> {
    crate::lock_queue::mark_lock_as_long(&|name| std::env::var(name).ok());
    if rest.iter().any(|a| a == "--in-diff") {
        let args = crate::mutants_diff::parse_args(rest)?;
        let packages = crate::layers::load_packages(repo)?;
        let ws = crate::select::Workspace::from_packages(&packages);
        return crate::mutants_diff::run_in_diff(
            repo,
            &args,
            &ws,
            &crate::mutants_diff::run_tool,
            &mut std::io::stdout(),
        );
    }
    let tree = prepare_tree(repo, parse_args(rest)?.in_place)?;
    run_with(
        repo,
        rest,
        &move |_, name, dir| run_tool(&tree, name, dir),
        &mut std::io::stdout(),
    )
}

/// The tree `cargo mutants` runs in: the real one with `in_place`, otherwise a copy of exactly the
/// files git knows (tracked, and untracked but not ignored; never `.worktrees/` or a `target/`)
/// in `target/mutants/tree`. `cargo mutants` itself would copy the whole folder, walking other
/// agents' worktrees and failing on a file Windows keeps locked.
///
/// # Errors
/// A message when git cannot list the files or one cannot be copied.
pub fn prepare_tree(repo: &Repo, in_place: bool) -> Result<Repo, String> {
    if in_place {
        return Ok(repo.clone());
    }
    let tree = repo.path("target/mutants/tree");
    crate::mutants_diff::copy_tree(repo.root(), &tree)?;
    Ok(Repo::open(tree))
}

//! `atlas-ci hand-mutants <list>`: breaks the code on purpose, one listed change at a time, and
//! says which test noticed. The list is a text file of `key: text` lines:
//!
//! ```text
//! test: cargo test --locked -p atlas-physics --test rapier surfaces
//! file: crates/services/atlas-physics/src/controller.rs
//! old: skin + 4.0 * DEPTH
//! new: skin
//! ```
//!
//! `test` and `file` hold until the next one, `old` and `new` make one mutant. A text of several
//! lines is the same key again on the next line, an empty `new:` deletes, `#` starts a comment.
//! `old` must occur exactly once in the file.
//!
//! Every command must build, pass and run a test before anything is changed. A mutant is caught
//! only when a test fails by name: one that does not compile, runs out of time or ends its test
//! program without a failed test is said to be that. Exit code 0 means every mutant was caught.
//!
//! The changes are made in a copy of the tree ([`crate::mutants::prepare_tree`]), so stopping the
//! command at any moment leaves the repository as it was. The output of each mutant stays in
//! `target/mutants/hand/<number>.log`. For generated mutants see [`crate::mutants`].

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

use crate::console::say;
use crate::repo::Repo;
use crate::report::Report;

/// A mutant may take this many times the time of its tests without it, and [`EXTRA`] more.
const SLOWER: u32 = 5; // fixed: a mutant that is not hung does about the same work
const EXTRA: Duration = Duration::from_mins(1); // fixed: the noise of a loaded machine

/// How often a running command is looked at.
const TICK: Duration = Duration::from_millis(50); // fixed: nothing next to a test run

/// One change that a test must notice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mutant {
    /// The file, relative to the repository.
    pub file: String,
    /// The text to replace; it occurs once in the file.
    pub old: String,
    /// The text put there.
    pub new: String,
    /// The `cargo test` command that must fail.
    pub test: Vec<String>,
}

/// Runs a command in a tree with its output in a log file: true when it passed, `None` when it
/// was ended at the time limit.
pub type StartFn<'a> =
    dyn FnMut(&Path, &[String], &Path, Option<Duration>) -> Result<Option<bool>, String> + 'a;

/// What the tests said about one mutant.
enum Verdict {
    Caught(Vec<String>),
    Survived,
    NotCompiled(String),
    TimedOut,
    NoTest,
}

/// Puts `line` below `text`.
fn add_line(text: &mut String, line: &str) {
    text.push('\n');
    text.push_str(line);
}

/// Reads a list of mutants.
///
/// # Errors
/// The line of the list that is wrong and why.
pub fn parse_list(text: &str) -> Result<Vec<Mutant>, String> {
    let mut mutants: Vec<Mutant> = Vec::new();
    let (mut command, mut file, mut last) = (Vec::new(), "", "");
    for (number, line) in (1..).zip(text.lines()) {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let wrong = |why: &str| Err(format!("line {number} of the list: {why}"));
        let Some((key, value)) = line.split_once(':') else {
            return wrong("expected `test:`, `file:`, `old:` or `new:`");
        };
        let value = value.strip_prefix(' ').unwrap_or(value);
        if last == "old" && !["old", "new"].contains(&key) {
            return wrong("the `old:` before it has no `new:`");
        }
        match (key, mutants.last_mut()) {
            ("test", _) => {
                command = value.split_whitespace().map(str::to_string).collect();
                if !command.starts_with(&["cargo".to_string(), "test".to_string()]) {
                    return wrong("a test command starts with `cargo test`");
                }
            }
            ("file", _) => file = value.trim(),
            ("old", Some(mutant)) if last == "old" => add_line(&mut mutant.old, value),
            ("old", _) if command.is_empty() => return wrong("no `test:` before it"),
            ("old", _) if file.is_empty() => return wrong("no `file:` before it"),
            ("old", _) => mutants.push(Mutant {
                file: file.to_string(),
                old: value.to_string(),
                new: String::new(),
                test: command.clone(),
            }),
            ("new", Some(mutant)) if last == "old" => mutant.new = value.to_string(),
            ("new", Some(mutant)) if last == "new" => add_line(&mut mutant.new, value),
            ("new", _) => return wrong("no `old:` before it"),
            _ => return wrong("expected `test:`, `file:`, `old:` or `new:`"),
        }
        last = key;
    }
    if last == "old" {
        return Err("the last `old:` of the list has no `new:`".to_string());
    }
    if mutants.is_empty() {
        return Err("the list has no mutant".to_string());
    }
    Ok(mutants)
}

/// The same command, only building.
fn build_only(test: &[String]) -> Vec<String> {
    let mut build = test.to_vec();
    build.insert(2, "--no-run".to_string()); // fixed: after `cargo test`
    build
}

/// How often a build is tried while the program it writes is held.
const HELD_TRIES: usize = 20; // fixed: ten seconds; a scan of one test program takes less
const HELD_WAIT: Duration = Duration::from_millis(500); // fixed: nothing next to a build

/// Builds the tests of the tree. Windows may hold the test program that just ran (an antivirus
/// reads it, a test left it running), and the linker then cannot write the next one. Whatever the
/// linker says, the code did compile, so the build is tried again.
fn builds(
    tree: &Path,
    test: &[String],
    log: &Path,
    start: &mut StartFn<'_>,
) -> Result<bool, String> {
    for _ in 1..HELD_TRIES {
        if start(tree, &build_only(test), log, None)? == Some(true) {
            return Ok(true);
        }
        if !read_log(log).contains("error: linking with") {
            return Ok(false);
        }
        std::thread::sleep(HELD_WAIT);
    }
    Ok(start(tree, &build_only(test), log, None)? == Some(true))
}

fn read_log(log: &Path) -> String {
    String::from_utf8_lossy(&fs::read(log).unwrap_or_default()).into_owned()
}

/// How many tests passed, from libtest's summaries.
fn passed_tests(output: &str) -> usize {
    output
        .lines()
        .filter_map(|line| line.strip_prefix("test result: ok. ")?.split(' ').next())
        .filter_map(|count| count.parse::<usize>().ok())
        .sum()
}

/// Runs `test` on the unchanged tree and gives the time limit of its mutants.
fn baseline(
    tree: &Path,
    test: &[String],
    log: &Path,
    start: &mut StartFn<'_>,
) -> Result<Duration, String> {
    let fail = |why: &str| {
        let (command, log) = (test.join(" "), log.display());
        Err(format!("the baseline {why}: {command} (see {log})"))
    };
    if !builds(tree, test, log, start)? {
        return fail("does not build");
    }
    let began = Instant::now();
    if start(tree, test, log, None)? != Some(true) {
        return fail("is red");
    }
    let took = began.elapsed();
    if passed_tests(&read_log(log)) == 0 {
        return fail("ran no test");
    }
    Ok(took * SLOWER + EXTRA)
}

/// Builds and tests the tree as it is now, with a mutant in it.
fn judge(
    tree: &Path,
    test: &[String],
    log: &Path,
    limit: Duration,
    start: &mut StartFn<'_>,
) -> Result<Verdict, String> {
    if !builds(tree, test, log, start)? {
        let output = read_log(log);
        let error = output.lines().find(|line| line.starts_with("error"));
        return Ok(Verdict::NotCompiled(error.unwrap_or("no error").into()));
    }
    Ok(match start(tree, test, log, Some(limit))? {
        None => Verdict::TimedOut,
        Some(true) => Verdict::Survived,
        Some(false) => match crate::retry::failed_tests(&read_log(log)) {
            names if names.is_empty() => Verdict::NoTest,
            names => Verdict::Caught(names),
        },
    })
}

/// The whole of `mutant.file` with the change made.
fn changed(original: &str, mutant: &Mutant) -> Result<String, String> {
    match original.matches(&mutant.old).count() {
        1 if mutant.old != mutant.new => Ok(original.replace(&mutant.old, &mutant.new)),
        1 => Err(format!("{}: `{}` is not changed", mutant.file, mutant.old)),
        count => Err(format!(
            "{}: the old text occurs {count} times, not once: {}",
            mutant.file, mutant.old
        )),
    }
}

/// Judges every mutant in `tree`, whose files it changes and puts back; says each verdict to
/// `out` and returns the line for the ledger. `start` runs the commands (a fake in tests).
///
/// # Errors
/// A text that is not there once, a baseline that is not green, or a file or program that fails.
pub fn run_with(
    tree: &Path,
    mutants: &[Mutant],
    logs: &Path,
    start: &mut StartFn<'_>,
    out: &mut dyn Write,
) -> Result<Report, String> {
    let io = |file: &Path, e: std::io::Error| format!("{}: {e}", file.display());
    let mut edits = Vec::new();
    for mutant in mutants {
        let path = tree.join(&mutant.file);
        let original = fs::read_to_string(&path).map_err(|e| io(&path, e))?;
        let text = changed(&original, mutant)?;
        edits.push((mutant, path, original, text));
    }
    let _ = fs::remove_dir_all(logs);
    fs::create_dir_all(logs).map_err(|e| io(logs, e))?;
    let mut limits: BTreeMap<&[String], Duration> = BTreeMap::new();
    for Mutant { test, .. } in mutants {
        if !limits.contains_key(test.as_slice()) {
            let log = logs.join(format!("baseline-{}.log", limits.len() + 1));
            limits.insert(test, baseline(tree, test, &log, start)?);
            say(out, &format!("baseline green: {}", test.join(" ")));
        }
    }
    let (mut caught, mut missed) = (0, [0_usize; 4]); // fixed: the four other verdicts
    for (number, (mutant, path, original, text)) in (1..).zip(&edits) {
        fs::write(path, text).map_err(|e| io(path, e))?;
        let log = logs.join(format!("{number}.log"));
        let limit = limits[mutant.test.as_slice()];
        let verdict = judge(tree, &mutant.test, &log, limit, start);
        fs::write(path, original).map_err(|e| io(path, e))?;
        let (other, words) = match verdict? {
            Verdict::Caught(names) => (None, format!("caught by {}", names.join(", "))),
            Verdict::Survived => (Some(0), "SURVIVED".to_string()),
            Verdict::NotCompiled(error) => (Some(1), format!("does not compile ({error})")),
            Verdict::TimedOut => (Some(2), "timed out".to_string()),
            Verdict::NoTest => (Some(3), "the run failed and names no test".to_string()),
        };
        match other {
            None => caught += 1,
            Some(kind) => missed[kind] += 1,
        }
        let shown = mutant.new.lines().next().unwrap_or_default().trim();
        say(out, &format!("{number} {} `{shown}`: {words}", mutant.file));
    }
    let mut counts = vec![format!("{caught} of {} caught", mutants.len())];
    for (count, what) in
        missed
            .iter()
            .zip(["survived", "does not compile", "timed out", "names no test"])
    {
        if *count > 0 {
            counts.push(format!("{count} {what}"));
        }
    }
    let mut report = Report::new();
    report.note(format!("hand mutants: {}", counts.join(", ")));
    if caught < mutants.len() {
        report.fail();
    }
    Ok(report)
}

/// Starts a command of a list as `atlas-ci` starts every long command, with its output in `log`,
/// and ends it with all it started after `limit`.
///
/// # Errors
/// Why it cannot be started or waited for.
pub fn start(
    tree: &Path,
    command: &[String],
    log: &Path,
    limit: Option<Duration>,
) -> Result<Option<bool>, String> {
    let (program, args) = command.split_first().ok_or("an empty command")?;
    let fail = |e: std::io::Error| format!("cannot run {}: {e}", command.join(" "));
    let output = fs::File::create(log).map_err(fail)?;
    let low = crate::locked::low_priority_requested();
    let mut child = crate::locked::prepare(program, args, low)
        .envs(crate::exec::mutation_cache(tree))
        .current_dir(tree)
        .stdin(Stdio::null())
        .stdout(output.try_clone().map_err(fail)?)
        .stderr(output)
        .spawn()
        .map_err(fail)?;
    let began = Instant::now();
    loop {
        if let Some(status) = child.try_wait().map_err(fail)? {
            return Ok(Some(status.success()));
        }
        if limit.is_some_and(|limit| began.elapsed() > limit) {
            crate::watch::end(&mut child);
            child.wait().map_err(fail)?;
            return Ok(None);
        }
        std::thread::sleep(TICK);
    }
}

/// The `hand-mutants` command.
///
/// # Errors
/// No list or a wrong one, or see [`run_with`].
pub fn run(repo: &Repo, rest: &[String]) -> Result<Report, String> {
    let [list] = rest else {
        return Err("give one file: atlas-ci hand-mutants <list>".to_string());
    };
    let text = fs::read_to_string(list).map_err(|e| format!("{list}: {e}"))?;
    let mutants = parse_list(&text)?;
    let tree = crate::mutants::prepare_tree(repo, false)?;
    let logs = repo.path("target/mutants/hand");
    let report = run_with(
        tree.root(),
        &mutants,
        &logs,
        &mut start,
        &mut std::io::stdout(),
    );
    // The copy holds a whole build.
    let _ = fs::remove_dir_all(tree.root());
    report
}

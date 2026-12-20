//! The retry classification of failed tests ([ci-pipeline] section 9, rule 1): after a `cargo
//! test` command fails, only the tests it named as failed run once more, to label each one `real`
//! (it failed again) or `unstable` (it passed the second time). The label is reported; it never
//! changes the verdict: the step and the run fail either way.
//!
//! The names come from libtest's own summary on standard output (the second `failures:` block,
//! one indented name per line), so no structured test format is needed.
//!
//! [ci-pipeline]: ../../../../docs/design/foundations/ci-pipeline.md

use crate::exec::Cmd;
use crate::quarantine::Class;

/// Above this many failed tests nothing is rerun: that many failures is a breakage, not a flake,
/// and a rerun would double the time of a red run.
pub const MAX_RERUN: usize = 20; // fixed: a flake is a handful of tests, not a broken crate

/// The indent libtest puts before each name of its list of failures.
const INDENT: &str = "    "; // fixed: libtest's summary format

/// One failed test and what its rerun showed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Retried {
    /// The test name as libtest printed it.
    pub test: String,
    /// `Real` when it failed again, `Unstable` when it passed the second time.
    pub class: Class,
}

/// The word of a class in the report and on the console.
pub fn class_word(class: Class) -> &'static str {
    match class {
        Class::Real => "real",
        Class::Unstable => "unstable",
    }
}

/// True for a cargo command that runs tests (`cargo test` without `--no-run`).
pub fn is_test_run(cmd: &Cmd) -> bool {
    cmd.program == "cargo"
        && cmd.args.first().is_some_and(|sub| sub == "test")
        && !cmd.args.iter().any(|a| a == "--no-run")
}

/// The failed test names of libtest's summaries in `stdout`, in order, each once.
pub fn failed_tests(stdout: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let mut in_list = false;
    for raw in stdout.lines() {
        let line = raw.trim_end_matches('\r');
        if line == "failures:" {
            in_list = true;
            continue;
        }
        match line.strip_prefix(INDENT) {
            Some(name) if in_list && !name.trim().is_empty() => {
                let name = name.trim().to_string();
                if !names.contains(&name) {
                    names.push(name);
                }
            }
            _ => in_list = false,
        }
    }
    names
}

/// The command that reruns only `tests`, matched exactly.
pub fn rerun_command(cmd: &Cmd, tests: &[String]) -> Cmd {
    let mut again = cmd.clone();
    again.label = format!("{} (rerun of {} failed tests)", cmd.label, tests.len());
    if !again.args.iter().any(|a| a == "--") {
        again.args.push("--".to_string());
    }
    again.args.push("--exact".to_string());
    again.args.extend(tests.iter().cloned());
    again
}

/// The class of every test of `first` from the rerun's outcome and standard output.
pub fn classify_rerun(first: &[String], rerun_passed: bool, rerun_stdout: &str) -> Vec<Retried> {
    let again = failed_tests(rerun_stdout);
    first
        .iter()
        .map(|test| {
            let failed_again = !rerun_passed && (again.is_empty() || again.contains(test));
            Retried {
                test: test.clone(),
                class: crate::quarantine::classify(!failed_again),
            }
        })
        .collect()
}

/// How one command ended and what it printed on standard output.
pub type TestRun = (Result<(), String>, String);

/// Runs `cmd` with `run`; when a test run fails and names at most [`MAX_RERUN`] failed tests,
/// reruns only those once and classifies them. The result is always the first run's: a rerun
/// never turns a failure into a pass.
pub fn run_classified(
    cmd: &Cmd,
    run: &mut dyn FnMut(&Cmd) -> TestRun,
) -> (Result<(), String>, Vec<Retried>) {
    let (first, stdout) = run(cmd);
    let Err(message) = first else {
        return (first, Vec::new());
    };
    let names = failed_tests(&stdout);
    if !is_test_run(cmd) || names.is_empty() || names.len() > MAX_RERUN {
        return (Err(message), Vec::new());
    }
    let (again, again_stdout) = run(&rerun_command(cmd, &names));
    let retried = classify_rerun(&names, again.is_ok(), &again_stdout);
    let unstable = retried
        .iter()
        .filter(|r| r.class == Class::Unstable)
        .count();
    let real = retried.len() - unstable;
    (
        Err(format!(
            "{message} ({real} real, {unstable} unstable on a rerun)"
        )),
        retried,
    )
}

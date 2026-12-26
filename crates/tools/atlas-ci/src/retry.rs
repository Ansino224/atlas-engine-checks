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
    let Err(mut message) = first else {
        return (first, Vec::new());
    };
    if let Some(crash) = crate::watch::crash_note(&stdout) {
        message = format!("{message} ({crash})");
    }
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

/// The failed tests of `stdout` with the test binary that ran each (the line the watcher prints
/// after a failed binary, [`crate::watch::FAILED_BINARY`]); the binary is empty when unknown.
pub fn failed_by_binary(stdout: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut chunk = String::new();
    let flush = |chunk: &mut String, binary: &str, found: &mut Vec<(String, String)>| {
        for test in failed_tests(chunk) {
            found.push((binary.to_string(), test));
        }
        chunk.clear();
    };
    for line in stdout.lines() {
        if let Some(binary) = line
            .trim_end_matches('\r')
            .strip_prefix(crate::watch::FAILED_BINARY)
        {
            flush(&mut chunk, binary.trim(), &mut found);
        } else {
            chunk.push_str(line);
            chunk.push('\n');
        }
    }
    flush(&mut chunk, "", &mut found);
    found
}

/// The length of the hash cargo appends to a test binary's name (`<name>-<16 hex digits>`).
const HASH_DIGITS: usize = 16; // fixed: cargo's metadata hash

/// The name of a built program without the hash cargo appends.
pub fn without_hash(stem: &str) -> &str {
    match stem.rsplit_once('-') {
        Some((name, hash))
            if hash.len() == HASH_DIGITS && hash.chars().all(|c| c.is_ascii_hexdigit()) =>
        {
            name
        }
        _ => stem,
    }
}

/// The workspace package of a test binary named `binary` (file stem, with or without cargo's
/// hash): `packages` are names and folders, `exists` tells whether a repository file exists. A
/// unit-test binary carries the crate name (`-` written `_`); an integration test binary is named
/// after its file in the package's `tests/` folder.
pub fn package_of_binary(
    binary: &str,
    packages: &[(String, String)],
    exists: &dyn Fn(&str) -> bool,
) -> Option<String> {
    let name = without_hash(binary);
    if name.is_empty() {
        return None;
    }
    let crate_name = |package: &str| package.replace('-', "_");
    packages
        .iter()
        .find(|(package, _)| crate_name(package) == name)
        .or_else(|| {
            packages.iter().find(|(_, dir)| {
                exists(&format!("{dir}/tests/{name}.rs"))
                    || exists(&format!("{dir}/tests/{name}/main.rs"))
            })
        })
        .map(|(package, _)| package.clone())
}

/// The failed tests of `stdout` as `<package>::<test>`, the package found among `packages` of
/// `repo` (the binary's name when no package matches, the test alone when the binary is unknown).
pub fn named_failures(
    stdout: &str,
    packages: &[crate::layers::Package],
    repo: &crate::repo::Repo,
) -> Vec<String> {
    let dirs: Vec<(String, String)> = packages
        .iter()
        .map(|p| {
            let dir = p.manifest.rsplit_once('/').map_or("", |(dir, _)| dir);
            (p.name.clone(), dir.to_string())
        })
        .collect();
    let exists = |path: &str| repo.root().join(path).is_file();
    failed_by_binary(stdout)
        .into_iter()
        .map(|(binary, test)| {
            match package_of_binary(&binary, &dirs, &exists)
                .or_else(|| (!binary.is_empty()).then(|| binary.clone()))
            {
                Some(owner) => format!("{owner}::{test}"),
                None => test,
            }
        })
        .collect()
}

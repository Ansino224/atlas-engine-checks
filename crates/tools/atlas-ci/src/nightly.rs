//! `atlas-ci nightly`: the slow checks that do not run on every commit (formerly
//! `scripts/nightly.ps1`): the benchmark regression gate, the build-time budget and the coverage
//! floor. Run it on the reference machine with nothing else running (a benchmark and a build at
//! the same time skew each other). Mutation testing (`atlas-ci mutants`, hours) runs on its own.
//!
//! Every leg runs even when an earlier one failed; the last line says which failed.

use std::io::Write;

use crate::commands::COMMANDS;
use crate::console::{print_report, say};
use crate::repo::Repo;
use crate::report::Report;

/// How a leg runs.
#[derive(Debug, Clone, Copy)]
pub enum Leg {
    /// A command of this crate with its arguments, run in the process.
    Command(&'static str, &'static [&'static str]),
}

/// A named leg: the heading, the name in the failure line, and what to run.
#[derive(Debug, Clone, Copy)]
pub struct Entry {
    /// The heading printed as `== <heading> ==`.
    pub heading: &'static str,
    /// The name in `nightly FAILED: ...`.
    pub name: &'static str,
    /// What runs.
    pub leg: Leg,
}

/// The legs, in order.
pub const LEGS: &[Entry] = &[
    Entry {
        heading: "benchmarks",
        name: "bench",
        leg: Leg::Command("bench", &[]),
    },
    Entry {
        heading: "build time",
        name: "build-time",
        leg: Leg::Command("build-time", &[]),
    },
    Entry {
        heading: "coverage",
        name: "coverage",
        leg: Leg::Command("coverage", &["--floor", "85"]),
    },
];

/// Runs every leg with `exec` (true = passed) and prints the verdict. Between two legs
/// `between` runs (it yields the build lock to a waiting run); when it returns false the lock is
/// lost, the remaining legs do not run and the verdict names `lock`.
pub fn run_legs(
    legs: &[Entry],
    exec: &mut dyn FnMut(&Entry, &mut dyn Write) -> bool,
    between: &mut dyn FnMut(&mut dyn Write) -> bool,
    out: &mut dyn Write,
) -> Report {
    let mut failed = Vec::new();
    for (index, entry) in legs.iter().enumerate() {
        say(out, &format!("== {} ==", entry.heading));
        if !exec(entry, out) {
            failed.push(entry.name);
        }
        if index + 1 < legs.len() && !between(out) {
            failed.push("lock");
            break;
        }
    }
    let mut report = Report::new();
    if failed.is_empty() {
        say(out, "nightly passed");
    } else {
        say(out, &format!("nightly FAILED: {}", failed.join(", ")));
        report.fail();
    }
    report
}

fn execute(repo: &Repo, entry: &Entry, out: &mut dyn Write) -> bool {
    match entry.leg {
        Leg::Command(name, args) => {
            let Some(command) = COMMANDS.iter().find(|c| c.name == name) else {
                say(out, &format!("unknown command '{name}'"));
                return false;
            };
            let args: Vec<String> = args.iter().map(|a| (*a).to_string()).collect();
            match (command.run)(repo, &args) {
                Ok(report) => {
                    print_report(out, &report);
                    !report.failed()
                }
                Err(message) => {
                    say(out, &format!("atlas-ci {name}: {message}"));
                    false
                }
            }
        }
    }
}

/// The `nightly` command.
///
/// # Errors
/// Never; a leg that cannot run counts as failed.
pub fn run(repo: &Repo, _rest: &[String]) -> Result<Report, String> {
    let token = std::env::var("ATLAS_LOCK_TOKEN")
        .ok()
        .and_then(|t| t.parse::<u128>().ok());
    let config = crate::lock::Config::from_process_env();
    Ok(run_legs(
        LEGS,
        &mut |entry, out| execute(repo, entry, out),
        &mut |out| yield_between(token, &config, out),
        &mut std::io::stdout(),
    ))
}

/// Gives the lock of `token` (handed down by `atlas-ci locked`) to a waiting run and takes it
/// back; without a token the nightly holds no lock of its own and has nothing to yield.
fn yield_between(
    token: Option<u128>,
    config: &Result<crate::lock::Config, String>,
    out: &mut dyn Write,
) -> bool {
    let (Some(token), Ok(config)) = (token, config) else {
        return true;
    };
    match crate::lock_queue::yield_turn(
        config,
        &crate::lock::process_alive,
        token,
        std::process::id(),
        "atlas-ci nightly",
        &mut std::io::stderr(),
    ) {
        Ok(yielded) => {
            if yielded {
                say(out, "took the build lock back; the nightly continues");
            }
            true
        }
        Err(message) => {
            say(out, &format!("atlas-ci nightly: {message}"));
            false
        }
    }
}

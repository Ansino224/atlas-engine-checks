//! `atlas test --determinism`: runs the determinism harness of `atlas-determinism` over the
//! scenarios it is given and prints one line per scenario. A scenario is a function that runs
//! [`atlas_determinism::check`] for the thread counts it receives; the command only selects,
//! orders, prints and sets the exit code, so it does not depend on where the scenarios live.

use atlas_core::Result;
use atlas_determinism::{Perturbation, Report, RunId};

use crate::errors::USAGE;
use crate::Outcome;

/// The determinism scenarios this build of the command runs: the arena of `atlas-scenarios`.
pub const DECLARED_SCENARIOS: &[Scenario] = &[Scenario {
    name: "arena",
    check: atlas_scenarios::arena::check,
}];

/// A scenario the determinism command can run.
#[derive(Clone, Copy)]
pub struct Scenario {
    /// The name shown in the output and matched by `--filter`.
    pub name: &'static str,
    /// Runs the harness for the given thread counts (the first one is the reference).
    pub check: fn(&[usize]) -> Result<Report>,
}

/// The options of `atlas test --determinism`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// Run only the scenarios whose name contains this text.
    pub filter: Option<String>,
    /// Thread counts to compare; the first is the reference. `None` is [`default_threads`].
    pub threads: Option<Vec<usize>>,
}

/// Parses a comma-separated list of thread counts such as `1,2,4`.
///
/// # Errors
/// `ATL-CLI-0001` for an empty list, an empty item, anything that is not a whole number, or 0.
pub fn parse_threads(text: &str) -> Result<Vec<usize>> {
    let refused = || {
        atlas_core::err!(
            USAGE,
            reason = format!("`--threads {text}` needs thread counts like 1,2,4 (each at least 1)")
        )
    };
    text.split(',')
        .map(|part| {
            part.parse::<usize>()
                .ok()
                .filter(|&n| n > 0)
                .ok_or_else(refused)
        })
        .collect()
}

/// One thread, and the machine's parallelism when it is more than one.
#[must_use]
pub fn default_threads() -> Vec<usize> {
    let parallel = std::thread::available_parallelism().map_or(1, usize::from);
    if parallel > 1 {
        vec![1, parallel]
    } else {
        vec![1]
    }
}

fn describe(run: RunId) -> String {
    let perturbation = match run.perturbation {
        Perturbation::None => String::new(),
        other => format!(" ({other:?})"),
    };
    format!("threads {}{perturbation}", run.threads)
}

/// The one line of a scenario: `ok` with the thread counts, or `FAIL` naming the first problem.
fn line(name: &str, report: &Report, threads: &[usize]) -> (String, bool) {
    if report.passed() {
        let list = threads
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(",");
        return (
            format!(
                "ok   {name}: {} runs, threads {list}, match the reference",
                report.runs.len()
            ),
            true,
        );
    }
    let reference = describe(report.reference);
    let text = if let Some(mismatch) = &report.schedule_mismatch {
        format!(
            "FAIL {name}: {} runs a different schedule from {reference}",
            describe(mismatch.run)
        )
    } else if let Some(d) = &report.divergence {
        let place = d.system.map_or_else(
            || "where the runs ran different systems".to_owned(),
            |system| format!("system {system}"),
        );
        format!(
            "FAIL {name}: {} diverges from {reference} at tick {}, {place}",
            describe(d.run),
            d.tick
        )
    } else {
        format!("FAIL {name}: the runs do not match")
    };
    (text, false)
}

/// Runs the selected scenarios and reports them: one line each, sorted by name. Exit code 0 when
/// all pass, 1 when one fails, 2 when nothing could run (no scenario declared, a filter that
/// matches none, a scenario that could not be built).
#[must_use]
pub fn run(scenarios: &[Scenario], options: &Options) -> Outcome {
    let usage = |reason: String| Outcome {
        code: 2,
        stdout: Vec::new(),
        stderr: vec![format!(
            "error: {}",
            atlas_core::err!(USAGE, reason = reason)
        )],
    };
    if scenarios.is_empty() {
        return usage("no determinism scenario is declared".to_owned());
    }
    let mut selected: Vec<Scenario> = scenarios
        .iter()
        .copied()
        .filter(|s| options.filter.as_deref().is_none_or(|f| s.name.contains(f)))
        .collect();
    if selected.is_empty() {
        let filter = options.filter.clone().unwrap_or_default();
        return usage(format!("no scenario name contains `{filter}`"));
    }
    selected.sort_by_key(|s| s.name);
    let threads = options.threads.clone().unwrap_or_else(default_threads);
    let mut outcome = Outcome {
        code: 0,
        stdout: Vec::new(),
        stderr: Vec::new(),
    };
    for scenario in selected {
        match (scenario.check)(&threads) {
            Ok(report) => {
                let (text, passed) = line(scenario.name, &report, &threads);
                outcome.stdout.push(text);
                if !passed && outcome.code == 0 {
                    outcome.code = 1;
                }
            }
            Err(error) => {
                outcome
                    .stderr
                    .push(format!("error: {}: {error}", scenario.name));
                outcome.code = 2;
            }
        }
    }
    outcome
}

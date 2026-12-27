//! The loop of `atlas-ci run` over its steps: the `== <step>` heading, the clock of each step, the
//! record it leaves, the timing table and the verdict. By default the first failure stops the run
//! (a red T1 is quick); `--keep-going` runs every remaining step and lists each failure at the end,
//! for a caller that wants every problem in one round trip. Either way one failure fails the run.

use std::io::Write;
use std::time::Instant;

use crate::console::say;
use crate::plan::Step;
use crate::retry::{class_word, Retried};
use crate::run_report::{Status, StepRecord, Units};

/// How long one step took.
#[derive(Debug, Clone, PartialEq)]
pub struct Timing {
    /// The step name.
    pub name: String,
    /// Seconds, as measured.
    pub seconds: f64,
}

/// The timing table: a heading, one line per step (slowest first, equal times keep their order),
/// and the total.
pub fn summary(timings: &[Timing]) -> Vec<String> {
    let mut sorted: Vec<&Timing> = timings.iter().collect();
    sorted.sort_by(|a, b| b.seconds.total_cmp(&a.seconds));
    let mut lines = vec!["== time per step (seconds)".to_string()];
    for timing in sorted {
        lines.push(format!("{:>8.1}  {}", timing.seconds, timing.name));
    }
    let total: f64 = timings.iter().map(|t| t.seconds).sum();
    lines.push(format!("{total:>8.1}  total"));
    lines
}

/// What running one step produced.
#[derive(Debug, Clone, PartialEq)]
pub struct StepOutcome {
    /// What cargo compiled during it.
    pub units: Units,
    /// How it ended.
    pub result: Result<(), String>,
    /// The failed tests it reran and how each rerun ended ([`crate::retry`]).
    pub retried: Vec<Retried>,
    /// Every test its first run named as failed, `<package>::<test>`.
    pub failed_tests: Vec<String>,
}

impl StepOutcome {
    /// An outcome without reruns.
    pub fn new(units: Units, result: Result<(), String>) -> Self {
        Self {
            units,
            result,
            retried: Vec::new(),
            failed_tests: Vec::new(),
        }
    }
}

/// What a run of steps produced.
#[derive(Debug, Clone, PartialEq)]
pub struct RunResult {
    /// One record per step that ran (without `--keep-going` a run stops at the first failure).
    pub records: Vec<StepRecord>,
    /// True when every step passed.
    pub passed: bool,
}

/// Runs the steps in order with `exec`; the first failure stops the run unless `keep_going`.
/// `prepare` runs before the clock of each step starts (it takes the machine lock when the step
/// needs it, so waiting is not counted as work). Prints the step headings, the reruns, the timing
/// table and the verdict.
pub fn run_steps(
    steps: &[&Step],
    keep_going: bool,
    prepare: &mut dyn FnMut(&Step) -> Result<(), String>,
    exec: &mut dyn FnMut(&Step, &mut dyn Write) -> StepOutcome,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> RunResult {
    let mut timings = Vec::new();
    let mut records = Vec::new();
    let mut failures = Vec::new();
    for step in steps {
        say(out, &format!("== {}", step.name));
        let (seconds, outcome) = if let Err(message) = prepare(step) {
            (0.0, StepOutcome::new(Units::default(), Err(message)))
        } else {
            let clock = Instant::now();
            let outcome = exec(step, out);
            (clock.elapsed().as_secs_f64(), outcome)
        };
        for retried in &outcome.retried {
            say(
                out,
                &format!("retried: {} {}", retried.test, class_word(retried.class)),
            );
        }
        timings.push(Timing {
            name: step.name.to_string(),
            seconds,
        });
        records.push(StepRecord {
            name: step.name.to_string(),
            status: if outcome.result.is_ok() {
                Status::Passed
            } else {
                Status::Failed
            },
            seconds,
            units: outcome.units,
            note: outcome.result.clone().err().unwrap_or_default(),
            load: None,
            retried: outcome.retried,
            failed_tests: outcome.failed_tests,
        });
        if let Err(message) = outcome.result {
            failures.push((step.name, message));
            if !keep_going {
                break;
            }
        }
    }
    for line in summary(&timings) {
        say(out, &line);
    }
    for (name, message) in &failures {
        say(
            err,
            &format!("atlas-ci run: step '{name}' failed: {message}"),
        );
    }
    if failures.len() > 1 {
        say(
            err,
            &format!("atlas-ci run: {} steps failed", failures.len()),
        );
    }
    for record in &records {
        for test in &record.failed_tests {
            let class = record
                .retried
                .iter()
                .find(|r| *test == r.test || test.ends_with(&format!("::{}", r.test)))
                .map(|r| format!(" ({})", class_word(r.class)))
                .unwrap_or_default();
            say(err, &format!("failed test: {test}{class}"));
        }
    }
    let passed = failures.is_empty();
    if passed {
        say(out, "CI passed");
    }
    RunResult { records, passed }
}

//! The golden step of a scenario: run ticks and compare the world with a golden replay at every
//! checkpoint, stopping at the first one that differs; with `--bless`, record the golden instead.
//! The trace of a scenario does the same with the fields it names while the steps run.

use std::path::Path;

use atlas_core::err;
use atlas_runtime::project::ProjectRun;

use crate::check::shown;
use crate::errors::{GOLDEN_MISSING, GOLDEN_STALE, QUERY_FAILED, REPLAY_DIVERGED, TEST_IO};
use crate::golden::{first_difference, GoldenCheckpoint, GoldenReplay, Row};
use crate::harness::{advance, describe, Options, Stop};
use crate::report::Case;
use crate::scenario::{Target, Trace};
use crate::state::{hash, rows, traced, Readable};

/// What a golden step, or the trace, names.
pub(crate) struct GoldenStep<'a> {
    /// The project folder.
    pub(crate) dir: &'a Path,
    /// The golden file, relative to the project folder.
    pub(crate) file: &'a str,
    /// Ticks to run.
    pub(crate) ticks: u64,
    /// Ticks between checkpoints.
    pub(crate) every: u64,
    /// The scenario's name.
    pub(crate) scenario: &'a str,
}

/// The checkpoints a step takes: every `every` ticks and after the last tick.
fn checkpoint_count(ticks: u64, every: u64) -> u64 {
    ticks / every + u64::from(!ticks.is_multiple_of(every))
}

fn io(action: &str, path: &Path, e: &std::io::Error) -> Stop {
    Stop::Error(err!(
        TEST_IO,
        action = action,
        path = path.display(),
        reason = e
    ))
}

/// The golden the step compares with, or `None` when it records one.
fn expected(step: &GoldenStep<'_>, options: &Options) -> Result<Option<GoldenReplay>, Stop> {
    if options.bless {
        return Ok(None);
    }
    let path = step.dir.join(step.file);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(Stop::Failed(err!(GOLDEN_MISSING, file = step.file)));
        }
        Err(e) => return Err(io("read", &path, &e)),
    };
    let golden = GoldenReplay::from_atl(step.file, &text).map_err(Stop::Error)?;
    let count = checkpoint_count(step.ticks, step.every);
    if golden.every != step.every || golden.checkpoints.len() as u64 != count {
        return Err(Stop::Failed(err!(
            GOLDEN_STALE,
            file = step.file,
            recorded = format!(
                "{} checkpoints every {} ticks",
                golden.checkpoints.len(),
                golden.every
            ),
            asked = format!("{count} checkpoints every {} ticks", step.every)
        )));
    }
    Ok(Some(golden))
}

/// Compares one checkpoint with the golden's.
fn compare(file: &str, golden: &GoldenCheckpoint, now: &GoldenCheckpoint) -> Result<(), Stop> {
    if golden.tick != now.tick {
        return Err(Stop::Failed(err!(
            GOLDEN_STALE,
            file = file,
            recorded = format!("a checkpoint at tick {}", golden.tick),
            asked = format!("one at tick {}", now.tick)
        )));
    }
    if golden.hash == now.hash {
        return Ok(());
    }
    let show = |v: Option<atlas_reflect::Value>| v.map_or("absent".to_owned(), |v| shown(&v));
    let (entity, field, expected, actual) = first_difference(&golden.state, &now.state)
        .unwrap_or_else(|| ("(world)".to_owned(), "hash".to_owned(), None, None));
    Err(Stop::Failed(err!(
        REPLAY_DIVERGED,
        file = file,
        tick = now.tick,
        field = field,
        entity = entity,
        actual = show(actual),
        expected = show(expected)
    )))
}

/// A golden replay being compared with, or being recorded when there is none to compare with.
struct Recorder<'a> {
    step: GoldenStep<'a>,
    golden: Option<GoldenReplay>,
    taken: Vec<GoldenCheckpoint>,
}

impl<'a> Recorder<'a> {
    fn open(step: GoldenStep<'a>, options: &Options) -> Result<Self, Stop> {
        Ok(Self {
            golden: expected(&step, options)?,
            step,
            taken: Vec::new(),
        })
    }

    /// Takes the next checkpoint and compares it with the golden's.
    fn take(&mut self, tick: u64, state: Vec<Row>) -> Result<(), Stop> {
        let now = GoldenCheckpoint {
            tick,
            hash: hash(&state),
            state,
        };
        let golden = self.golden.as_ref();
        if let Some(recorded) = golden.and_then(|g| g.checkpoints.get(self.taken.len())) {
            compare(self.step.file, recorded, &now)?;
        }
        self.taken.push(now);
        Ok(())
    }

    /// Writes the golden when it was recorded.
    fn finish(self, options: &Options, case: &mut Case) -> Result<(), Stop> {
        if self.golden.is_some() {
            return Ok(());
        }
        let step = self.step;
        let recorded = GoldenReplay {
            scenario: step.scenario.to_owned(),
            engine: env!("CARGO_PKG_VERSION").to_owned(),
            reason: options.reason.clone(),
            every: step.every,
            checkpoints: self.taken,
        };
        let text = recorded.to_atl().map_err(Stop::Error)?;
        let path = step.dir.join(step.file);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| io("write", parent, &e))?;
        }
        std::fs::write(&path, text).map_err(|e| io("write", &path, &e))?;
        case.log
            .push(format!("recorded the golden replay {}", step.file));
        Ok(())
    }
}

/// The trace of a run: the fields it names, every `every` ticks and after the last one.
pub(crate) struct Tracer<'a> {
    recorder: Recorder<'a>,
    fields: &'a [Target],
    readable: &'a Readable<'a>,
}

impl<'a> Tracer<'a> {
    /// The trace `trace` of a run of `ticks` ticks of the scenario `scenario`.
    pub(crate) fn open(
        dir: &'a Path,
        trace: &'a Trace,
        scenario: &'a str,
        ticks: u64,
        readable: &'a Readable<'a>,
        options: &Options,
    ) -> Result<Self, Stop> {
        let step = GoldenStep {
            dir,
            file: &trace.file,
            ticks,
            every: trace.every,
            scenario,
        };
        Ok(Self {
            recorder: Recorder::open(step, options)?,
            fields: &trace.fields,
            readable,
        })
    }

    /// Takes a checkpoint when `tick`, just run, has one.
    pub(crate) fn tick(&mut self, run: &mut ProjectRun, tick: u64) -> Result<(), Stop> {
        let step = &self.recorder.step;
        if !tick.is_multiple_of(step.every) && tick != step.ticks {
            return Ok(());
        }
        let rows = traced(run, self.readable, self.fields).map_err(|(target, reason)| {
            Stop::Failed(err!(
                QUERY_FAILED,
                step = "trace",
                tick = tick,
                what = describe(&target.field, &target.entity),
                reason = reason
            ))
        })?;
        self.recorder.take(tick, rows)
    }

    /// Writes the golden when it was recorded.
    pub(crate) fn finish(self, options: &Options, case: &mut Case) -> Result<(), Stop> {
        self.recorder.finish(options, case)
    }
}

/// Runs the golden step.
pub(crate) fn golden_step(
    run: &mut ProjectRun,
    readable: &Readable<'_>,
    step: GoldenStep<'_>,
    options: &Options,
    case: &mut Case,
    trace: &mut Option<Tracer<'_>>,
) -> Result<(), Stop> {
    let (ticks, every) = (step.ticks, step.every);
    let mut recorder = Recorder::open(step, options)?;
    let mut done = 0;
    while done < ticks {
        let chunk = every.min(ticks - done);
        advance(run, chunk, case, trace)?;
        done += chunk;
        let state = rows(run, readable).map_err(Stop::Failed)?;
        recorder.take(case.ticks, state)?;
    }
    recorder.finish(options, case)
}

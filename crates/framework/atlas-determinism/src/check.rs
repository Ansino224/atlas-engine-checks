//! Comparison of several runs and localisation of the first divergence.

use atlas_core::{AtlasError, Result};
use atlas_jobs::Perturbation;
use atlas_reflect::TypeRegistry;
use atlas_sim::Simulation;

use crate::trace::{trace, Granularity, TracePoint};

/// What to compare: thread counts, repetitions of each, perturbed schedules and how many ticks.
#[derive(Clone, Copy, Debug)]
pub struct Plan<'a> {
    /// Thread counts to run; the first is the reference.
    pub threads: &'a [usize],
    /// Runs per thread count (at least 1); more than one catches hidden state such as clocks
    /// or global counters.
    pub repeats: usize,
    /// Ticks to simulate.
    pub ticks: u64,
    /// Perturbed schedules to add: for each one, every thread count runs once more with the pool
    /// made awkward (see [`Perturbation`]), and must still match the reference run.
    pub perturbations: &'a [Perturbation],
}

impl<'a> Plan<'a> {
    /// Creates a plan.
    #[must_use]
    pub fn new(threads: &'a [usize], repeats: usize, ticks: u64) -> Self {
        Self {
            threads,
            repeats,
            ticks,
            perturbations: &[],
        }
    }

    /// Adds perturbed runs to the plan: latent dependence on the order work happens to run in
    /// shows up as a divergence of the perturbed run.
    #[must_use]
    pub fn perturbed(mut self, perturbations: &'a [Perturbation]) -> Self {
        self.perturbations = perturbations;
        self
    }
}

/// Identifies one run of the plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RunId {
    /// Worker threads of the run.
    pub threads: usize,
    /// Repetition number, from 0.
    pub repeat: usize,
    /// How the pool of the run was perturbed (`None` for the ordinary runs).
    pub perturbation: Perturbation,
}

/// The first point where a run stopped matching the reference run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Divergence {
    /// The run that differs.
    pub run: RunId,
    /// Tick of the first difference.
    pub tick: u64,
    /// System after which the difference first shows; `None` if the runs ran different systems
    /// or a different number of them, so no single system can be named.
    pub system: Option<&'static str>,
    /// Hash in the reference run (`None` if it has no point there).
    pub expected: Option<u64>,
    /// Hash in the diverging run (`None` if it has no point there).
    pub actual: Option<u64>,
}

/// A run whose systems are ordered differently from the reference run's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScheduleMismatch {
    /// The run that differs.
    pub run: RunId,
    /// Schedule hash of the reference run.
    pub expected: u64,
    /// Schedule hash of the diverging run.
    pub actual: u64,
}

/// Result of comparing the runs of a plan.
#[derive(Clone, Debug)]
pub struct Report {
    /// The run every other run is compared with.
    pub reference: RunId,
    /// Runs compared, reference included, in the order they ran.
    pub runs: Vec<RunId>,
    /// Hash at the last tick of the reference run (0 if it ran no ticks).
    pub final_hash: u64,
    /// First divergence of the state, if any; the check stops at the first diverging run.
    pub divergence: Option<Divergence>,
    /// The first run whose schedule differs from the reference run's. When this is set the
    /// states were not compared: different schedules are expected to give different states.
    pub schedule_mismatch: Option<ScheduleMismatch>,
}

impl Report {
    /// Returns whether every run had the reference schedule and matched its state at every
    /// tick.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.divergence.is_none() && self.schedule_mismatch.is_none()
    }
}

/// Index of the first point where the traces differ (different tick, system or hash, or one
/// ends before the other).
fn first_difference(a: &[TracePoint], b: &[TracePoint]) -> Option<usize> {
    let shared = a.len().min(b.len());
    (0..shared)
        .find(|&i| a[i] != b[i])
        .or((a.len() != b.len()).then_some(shared))
}

/// Builds the divergence found at index `at` of two traces.
fn describe(run: RunId, reference: &[TracePoint], other: &[TracePoint], at: usize) -> Divergence {
    let (r, o) = (reference.get(at), other.get(at));
    let tick = r.or(o).map_or(0, |p| p.tick);
    let system = match (r, o) {
        (Some(r), Some(o)) if r.system == o.system && r.tick == o.tick => Some(r.system),
        _ => None,
    };
    Divergence {
        run,
        tick,
        system,
        expected: r.map(|p| p.hash),
        actual: o.map(|p| p.hash),
    }
}

/// Runs the plan and compares every run with the first one: hashing once per tick, then, for the
/// first run that differs, again after every system up to the tick that differed, to name the
/// system.
///
/// `build(threads)` must create a fresh, identically configured simulation each call and
/// `script(tick, sim)` (inputs) must depend only on the tick.
///
/// # Errors
/// `InvalidArgument` if the plan has no thread counts, a zero thread count or zero repeats; any
/// error of the simulation itself.
pub fn check(
    build: &dyn Fn(usize) -> Result<Simulation>,
    registry: &TypeRegistry,
    plan: &Plan<'_>,
    script: &dyn Fn(u64, &mut Simulation) -> Result<()>,
) -> Result<Report> {
    if plan.threads.is_empty() || plan.threads.contains(&0) || plan.repeats == 0 {
        return Err(AtlasError::InvalidArgument(
            "a plan needs at least one non-zero thread count and one repeat".into(),
        ));
    }
    let mut runs: Vec<RunId> = plan
        .threads
        .iter()
        .flat_map(|&threads| {
            (0..plan.repeats).map(move |repeat| RunId {
                threads,
                repeat,
                perturbation: Perturbation::None,
            })
        })
        .collect();
    for &perturbation in plan.perturbations {
        runs.extend(plan.threads.iter().map(|&threads| RunId {
            threads,
            repeat: 0,
            perturbation,
        }));
    }
    let reference_id = runs[0];
    let schedule_hash = |threads: usize| -> Result<u64> {
        let mut sim = build(threads)?;
        Ok(sim.schedule()?.hash())
    };
    let expected_schedule = schedule_hash(reference_id.threads)?;
    for &id in &runs[1..] {
        let actual = schedule_hash(id.threads)?;
        if actual != expected_schedule {
            return Ok(Report {
                reference: reference_id,
                runs,
                final_hash: 0,
                divergence: None,
                schedule_mismatch: Some(ScheduleMismatch {
                    run: id,
                    expected: expected_schedule,
                    actual,
                }),
            });
        }
    }
    let run = |id: RunId, ticks, granularity| {
        trace(
            build,
            registry,
            id.threads,
            id.perturbation,
            ticks,
            script,
            granularity,
        )
    };
    let reference = run(reference_id, plan.ticks, Granularity::Tick)?;
    let final_hash = reference.last().map_or(0, |p| p.hash);
    for &id in &runs[1..] {
        let other = run(id, plan.ticks, Granularity::Tick)?;
        let Some(at) = first_difference(&reference, &other) else {
            continue;
        };
        let tick_level = describe(id, &reference, &other, at);
        // Run both again, hashing after every system, up to and including the tick that differed.
        let upto = tick_level.tick + 1;
        let fine_ref = run(reference_id, upto, Granularity::System)?;
        let fine_other = run(id, upto, Granularity::System)?;
        let divergence = first_difference(&fine_ref, &fine_other)
            .map_or(tick_level, |i| describe(id, &fine_ref, &fine_other, i));
        return Ok(Report {
            reference: reference_id,
            runs,
            final_hash,
            divergence: Some(divergence),
            schedule_mismatch: None,
        });
    }
    Ok(Report {
        reference: reference_id,
        runs,
        final_hash,
        divergence: None,
        schedule_mismatch: None,
    })
}

#[cfg(test)]
#[path = "check_tests.rs"]
mod tests;

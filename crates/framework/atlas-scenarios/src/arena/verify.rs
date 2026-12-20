//! Record once, replay on several thread counts, and compare every checkpoint.

use std::time::{Duration, Instant};

use atlas_core::Result;
use atlas_math::Seed;
use atlas_replay::{hash_world_on, hash_world_versioned, Divergence, Recorder, Recording, Replayer};

use super::world::{apply_input, build, registry, scripted_input, ArenaParams, RATE_HZ};

/// What to run: the arena, how long, and how often to record inputs and checkpoints.
#[derive(Clone, Copy, Debug)]
pub struct Scenario {
    /// Arena parameters.
    pub params: ArenaParams,
    /// Simulation seed.
    pub seed: u64,
    /// Ticks to simulate.
    pub ticks: u64,
    /// A state hash is recorded every this many ticks (and at the last tick).
    pub checkpoint_every: u64,
    /// A scripted input is injected every this many ticks.
    pub input_every: u64,
}

impl Scenario {
    fn is_checkpoint(&self, tick_after: u64) -> bool {
        tick_after.is_multiple_of(self.checkpoint_every.max(1)) || tick_after == self.ticks
    }
}

/// Runs the scenario with `threads` workers, injecting scripted inputs, and records it.
///
/// # Errors
/// If the simulation fails or the recording rejects an event.
pub fn record(scenario: &Scenario, threads: usize) -> Result<Recording> {
    let registry = registry()?;
    let mut sim = build(&scenario.params, scenario.seed, threads)?;
    let schedule_hash = sim.schedule()?.hash();
    let mut recorder = Recorder::new(scenario.seed, RATE_HZ)
        .with_header(
            hash_world_on(sim.jobs(), &sim.world, &registry),
            schedule_hash,
        );
    let mut script = Seed::new(scenario.seed).derive(2).rng();
    for tick in 0..scenario.ticks {
        if tick % scenario.input_every.max(1) == 0 {
            let input = scripted_input(&mut script, &scenario.params);
            apply_input(&mut sim.world, &input);
            recorder.input(tick, input)?;
        }
        sim.step()?;
        if scenario.is_checkpoint(sim.tick()) {
            let hash = hash_world_on(sim.jobs(), &sim.world, &registry);
            recorder.checkpoint(sim.tick(), hash)?;
        }
    }
    Ok(recorder.finish())
}

/// Checks the header of `recording` (the order of the systems and the world before the first
/// tick) against the simulation this scenario builds with `threads` workers, before any tick
/// runs.
///
/// # Errors
/// `ATL-REPLAY-0006` if the schedules differ, `ATL-REPLAY-0007` if the initial worlds
/// differ; any error of building the simulation.
pub fn check_header(scenario: &Scenario, recording: &Recording, threads: usize) -> Result<()> {
    let registry = registry()?;
    let replayer = Replayer::new(recording.clone());
    let mut sim = build(&scenario.params, replayer.seed(), threads)?;
    let schedule_hash = sim.schedule()?.hash();
    let world_hash = hash_world_versioned(&sim.world, &registry, replayer.hash_version())?;
    replayer.check_header(world_hash, schedule_hash)
}

/// Replays `recording` with `threads` workers and returns `(tick, hash)` at every checkpoint
/// tick of the scenario.
///
/// # Errors
/// If the simulation fails.
pub fn replay(
    scenario: &Scenario,
    recording: &Recording,
    threads: usize,
) -> Result<Vec<(u64, u64)>> {
    replay_timed(scenario, recording, threads).map(|(hashes, _)| hashes)
}

/// Like [`replay`], and also returns how long the ticks took (without creating the simulation,
/// so the figure is what stepping costs).
///
/// # Errors
/// If the simulation fails.
pub fn replay_timed(
    scenario: &Scenario,
    recording: &Recording,
    threads: usize,
) -> Result<(Vec<(u64, u64)>, Duration)> {
    let registry = registry()?;
    let replayer = Replayer::new(recording.clone());
    let mut sim = build(&scenario.params, replayer.seed(), threads)?;
    let mut hashes = Vec::new();
    let started = Instant::now();
    for tick in 0..scenario.ticks {
        for event in replayer.inputs_at(tick) {
            apply_input(&mut sim.world, &event.value);
        }
        sim.step()?;
        if scenario.is_checkpoint(sim.tick()) {
            let hash = hash_world_versioned(&sim.world, &registry, replayer.hash_version())?;
            hashes.push((sim.tick(), hash));
        }
    }
    Ok((hashes, started.elapsed()))
}

/// Result of replaying on one thread count.
#[derive(Clone, Debug)]
pub struct ThreadRun {
    /// Worker threads used.
    pub threads: usize,
    /// Hash at the last tick.
    pub final_hash: u64,
    /// First checkpoint that differed from the recording, if any.
    pub divergence: Option<Divergence>,
    /// Wall time of the ticks of the replay (the simulation is created before the clock starts).
    pub elapsed: Duration,
}

/// Result of recording once and replaying on several thread counts.
#[derive(Clone, Debug)]
pub struct Report {
    /// Threads used to record.
    pub recorded_with: usize,
    /// Hash at the last tick of the recording.
    pub recorded_hash: u64,
    /// One entry per replayed thread count.
    pub runs: Vec<ThreadRun>,
}

impl Report {
    /// Returns whether every replay matched the recording at every checkpoint and ended in the
    /// recorded state.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.runs
            .iter()
            .all(|run| run.divergence.is_none() && run.final_hash == self.recorded_hash)
    }
}

/// Records with the first thread count of `threads` and replays on all of them.
///
/// # Errors
/// If a simulation fails or `threads` is empty.
pub fn verify(scenario: &Scenario, threads: &[usize]) -> Result<Report> {
    let Some(&first) = threads.first() else {
        return Err(atlas_core::AtlasError::InvalidArgument(
            "at least one thread count is required".into(),
        ));
    };
    let recording = record(scenario, first)?;
    let recorded_hash = recording.checkpoints.last().map_or(0, |c| c.hash);
    let replayer = Replayer::new(recording.clone());
    let mut runs = Vec::with_capacity(threads.len());
    for &count in threads {
        check_header(scenario, &recording, count)?;
        let (hashes, elapsed) = replay_timed(scenario, &recording, count)?;
        runs.push(ThreadRun {
            threads: count,
            final_hash: hashes.last().map_or(0, |&(_, h)| h),
            divergence: replayer.first_divergence(&hashes),
            elapsed,
        });
    }
    Ok(Report {
        recorded_with: first,
        recorded_hash,
        runs,
    })
}

#[cfg(test)]
mod tests {
    use super::{record, replay, verify, Scenario};
    use crate::arena::world::ArenaParams;

    fn scenario() -> Scenario {
        Scenario {
            params: ArenaParams {
                agents: 600,
                ..ArenaParams::default()
            },
            seed: 2026,
            ticks: 130,
            checkpoint_every: 20,
            input_every: 7,
        }
    }

    #[test]
    fn replays_match_on_one_two_four_and_eight_threads() {
        let report = verify(&scenario(), &[1, 2, 4, 8]).unwrap();
        assert!(report.passed(), "{report:?}");
        assert_eq!(report.runs.len(), 4);
        assert_ne!(report.recorded_hash, 0);
    }

    #[test]
    fn the_last_tick_is_always_a_checkpoint() {
        let recording = record(&scenario(), 1).unwrap();
        let last = recording.checkpoints.last().unwrap();
        assert_eq!(last.tick, 130);
        assert_eq!(recording.checkpoints.len(), 7); // 20, 40, ..., 120 and 130
    }

    #[test]
    fn a_different_seed_gives_a_different_state() {
        let mut other = scenario();
        other.seed += 1;
        let (a, b) = (
            verify(&scenario(), &[1]).unwrap(),
            verify(&other, &[1]).unwrap(),
        );
        assert_ne!(a.recorded_hash, b.recorded_hash);
    }

    #[test]
    fn a_changed_rule_is_reported_as_a_divergence() {
        let base = scenario();
        let recording = record(&base, 2).unwrap();
        let mut changed = base;
        changed.params.speed += 0.5;
        let hashes = replay(&changed, &recording, 2).unwrap();
        let divergence = atlas_replay::Replayer::new(recording)
            .first_divergence(&hashes)
            .unwrap();
        assert_eq!(divergence.tick, 20, "the first checkpoint already differs");
    }

    #[test]
    fn a_recording_saved_as_text_replays_to_the_same_state() {
        let base = scenario();
        let recording = record(&base, 1).unwrap();
        let text = recording.to_atl().unwrap();
        let loaded = atlas_replay::Recording::from_atl(&text).unwrap();
        assert_eq!(loaded, recording);
        let hashes = replay(&base, &loaded, 4).unwrap();
        assert!(atlas_replay::Replayer::new(loaded)
            .first_divergence(&hashes)
            .is_none());
    }

    #[test]
    fn the_arena_passes_the_determinism_harness_with_scripted_inputs() {
        use atlas_determinism::{check, Plan};

        use crate::arena::world::{apply_input, build, registry, scripted_input};

        let scenario = scenario();
        let reg = registry().unwrap();
        let build_for = |threads| build(&scenario.params, scenario.seed, threads);
        // Inputs depend only on the tick, as the harness requires.
        let script = |tick: u64, sim: &mut atlas_sim::Simulation| {
            if tick.is_multiple_of(7) {
                let mut rng = atlas_math::Seed::new(scenario.seed).derive(tick).rng();
                apply_input(&mut sim.world, &scripted_input(&mut rng, &scenario.params));
            }
            Ok(())
        };
        let plan = Plan::new(&[1, 2, 4, 8], 2, scenario.ticks);
        let report = check(&build_for, &reg, &plan, &script).unwrap();
        assert!(report.passed(), "{report:?}");
        assert_eq!(report.runs.len(), 8);
    }

    #[test]
    fn a_recording_carries_a_header_that_every_thread_count_accepts() {
        use super::check_header;

        let recording = record(&scenario(), 2).unwrap();
        assert_ne!(recording.world_hash0, 0);
        assert_ne!(recording.schedule_hash, 0);
        for threads in [1, 2, 8] {
            check_header(&scenario(), &recording, threads).unwrap();
        }
    }

    #[test]
    fn another_initial_world_or_another_schedule_is_refused_before_any_tick() {
        use super::check_header;

        let recording = record(&scenario(), 1).unwrap();
        let mut other_world = scenario();
        other_world.params.agents += 1;
        let error = check_header(&other_world, &recording, 1)
            .unwrap_err()
            .to_string();
        assert!(error.contains("REPLAY-0007"), "{error}");
        let mut tampered = recording.clone();
        tampered.schedule_hash ^= 1;
        let error = check_header(&scenario(), &tampered, 1)
            .unwrap_err()
            .to_string();
        assert!(error.contains("REPLAY-0006"), "{error}");
    }

    #[test]
    fn an_empty_thread_list_is_rejected() {
        assert!(verify(&scenario(), &[]).is_err());
    }
}

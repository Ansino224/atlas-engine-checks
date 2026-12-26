//! The golden recording of the arena: the recording made today must be the file, byte for byte.

use atlas_scenarios::arena::reference_scenario;
use atlas_scenarios::arena::verify::{check_header, record, replay, Scenario};
use atlas_scenarios::arena::world::ArenaParams;

const GOLDEN: &[u8] = include_bytes!("../golden/arena.recording.atl");

fn golden_scenario() -> Scenario {
    Scenario {
        params: ArenaParams {
            agents: 2000,
            ..ArenaParams::default()
        },
        seed: 2026,
        ticks: 300,
        checkpoint_every: 50,
        input_every: 7,
    }
}

#[test]
fn headless_sim_golden_is_unchanged_after_the_move() {
    let recording = record(&golden_scenario(), 1).unwrap();
    assert_eq!(recording.to_atl().unwrap().as_bytes(), GOLDEN);
}

/// The golden recording of format version 4 (world hash version 4), kept to prove that old
/// recordings still load and verify: the replay computes the hash version the file declares.
const GOLDEN_V4: &str = include_str!("../golden/arena.recording.v4.atl");

#[test]
fn the_golden_recording_still_replays_to_the_same_states_on_every_thread_count() {
    let recording =
        atlas_replay::Recording::from_atl(std::str::from_utf8(GOLDEN).unwrap()).unwrap();
    assert_eq!(recording.checkpoints.len(), 6, "ticks 50, 100, ..., 300");
    for threads in [1, 2, 4, 8] {
        check_header(&golden_scenario(), &recording, threads).unwrap();
        let hashes = replay(&golden_scenario(), &recording, threads).unwrap();
        assert_eq!(hashes.len(), recording.checkpoints.len());
        assert_eq!(
            atlas_replay::Replayer::new(recording.clone()).first_divergence(&hashes),
            None,
            "{threads} threads: the simulation no longer matches the golden recording"
        );
    }
}

#[test]
fn the_version_4_golden_recording_still_verifies_with_world_hash_version_4() {
    let recording = atlas_replay::Recording::from_atl(GOLDEN_V4).unwrap();
    assert_eq!((recording.version, recording.hash_version), (4, 4));
    for threads in [1, 4] {
        check_header(&golden_scenario(), &recording, threads).unwrap();
        let hashes = replay(&golden_scenario(), &recording, threads).unwrap();
        assert_eq!(
            atlas_replay::Replayer::new(recording.clone()).first_divergence(&hashes),
            None,
            "{threads} threads"
        );
    }
    // And the current golden is not that file: it declares world hash version 6.
    let current = atlas_replay::Recording::from_atl(std::str::from_utf8(GOLDEN).unwrap()).unwrap();
    assert_eq!((current.version, current.hash_version), (5, 6));
    assert_ne!(current.world_hash0, recording.world_hash0);
}

#[test]
fn the_reference_scenario_is_the_golden_scenario() {
    // The declared check runs `reference_scenario`; the golden file pins the literal scenario
    // above. A changed seed or size in either one must be a decision made in both.
    let (shared, golden) = (reference_scenario(), golden_scenario());
    assert_eq!(shared.params, golden.params);
    assert_eq!(
        (
            shared.seed,
            shared.ticks,
            shared.checkpoint_every,
            shared.input_every
        ),
        (
            golden.seed,
            golden.ticks,
            golden.checkpoint_every,
            golden.input_every
        )
    );
}

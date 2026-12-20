//! Old files keep loading (docs/design/foundations/format-upgrades.md): every fixture of the
//! format under `tests/fixtures/formats/<format>/v<N>/` is read and a few values are checked.

#![allow(
    clippy::unwrap_used,
    reason = "a test unwraps what its own fixtures must give"
)]

use atlas_replay::{Recording, Replayer};
use atlas_scenarios::arena::reference_scenario;
use atlas_scenarios::arena::verify::{check_header, replay};

fn fixture(format: &str, version: u32, file: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/formats")
        .join(format)
        .join(format!("v{version}"))
        .join(file);
    std::fs::read_to_string(&path).unwrap()
}

#[test]
fn old_recording_fixtures_load() {
    let v4 = Recording::from_atl(&fixture("recording", 4, "arena.atl")).unwrap();
    assert_eq!((v4.version, v4.hash_version, v4.seed), (4, 4, 2026));
    let v5 = Recording::from_atl(&fixture("recording", 5, "arena.atl")).unwrap();
    assert_eq!((v5.version, v5.hash_version, v5.rate_hz), (5, 5, 64));
    assert!(!v5.inputs.is_empty() && !v5.checkpoints.is_empty());
}

/// The fixtures are recordings of the arena: the simulation run today gives the hash of every
/// checkpoint, in the version of the world hash each file declares.
#[test]
fn golden_recordings_still_verify() {
    for version in [4, 5] {
        let recording = Recording::from_atl(&fixture("recording", version, "arena.atl")).unwrap();
        assert_eq!(recording.checkpoints.len(), 6, "version {version}");
        for threads in [1, 4] {
            check_header(&reference_scenario(), &recording, threads).unwrap();
            let hashes = replay(&reference_scenario(), &recording, threads).unwrap();
            assert_eq!(hashes.len(), 6);
            assert_eq!(
                Replayer::new(recording.clone()).first_divergence(&hashes),
                None,
                "version {version}, {threads} threads"
            );
        }
    }
}

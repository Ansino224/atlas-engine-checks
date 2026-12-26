//! Tests of `replayer`.

use atlas_reflect::Value;

use super::{Replayer, Verification};
use crate::{Recorder, Recording};

fn recording() -> Recording {
    let mut r = Recorder::new(7, 64);
    r.input(0, Value::UInt(1)).unwrap();
    r.input(0, Value::UInt(2)).unwrap();
    r.input(3, Value::UInt(3)).unwrap();
    r.input(10, Value::UInt(4)).unwrap();
    r.checkpoint(0, 100).unwrap();
    r.checkpoint(5, 500).unwrap();
    r.finish()
}

#[test]
fn inputs_are_served_by_tick_in_recorded_order() {
    let replayer = Replayer::new(recording());
    let at = |t| {
        replayer
            .inputs_at(t)
            .iter()
            .map(|e| e.value.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(at(0), [Value::UInt(1), Value::UInt(2)]);
    assert!(at(1).is_empty());
    assert_eq!(at(3), [Value::UInt(3)]);
    assert_eq!(at(10), [Value::UInt(4)]);
    assert!(at(11).is_empty());
}

#[test]
fn verify_reports_match_absence_and_divergence() {
    let replayer = Replayer::new(recording());
    assert_eq!(replayer.verify(0, 100).unwrap(), Verification::Matched);
    assert_eq!(
        replayer.verify(2, 12345).unwrap(),
        Verification::NoCheckpoint
    );
    let error = replayer.verify(5, 501).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-REPLAY-0001");
    let text = error.to_string();
    assert!(text.contains("tick 5"), "{text}");
}

#[test]
fn the_first_divergence_is_found_in_a_list_of_hashes() {
    let replayer = Replayer::new(recording());
    assert_eq!(replayer.first_divergence(&[(0, 100), (5, 500)]), None);
    let d = replayer.first_divergence(&[(0, 100), (5, 9)]).unwrap();
    assert_eq!((d.tick, d.expected, d.actual), (5, 500, 9));
    assert_eq!(
        replayer.first_divergence(&[(0, 1), (5, 9)]).unwrap().tick,
        0
    );
    assert_eq!(
        replayer.first_divergence(&[(3, 7)]),
        None,
        "ticks without a checkpoint are ignored"
    );
}

fn with_header(world: u64, schedule: u64) -> Replayer {
    Replayer::new(Recorder::new(1, 64).with_header(world, schedule).finish())
}

#[test]
fn the_header_must_match_when_it_was_recorded_and_unrecorded_parts_are_skipped() {
    let replayer = with_header(0x11, 0x22);
    assert!(replayer.check_header(0x11, 0x22).is_ok());
    let schedule = replayer.check_header(0x11, 0x23).unwrap_err().to_string();
    assert!(schedule.contains("ATL-REPLAY-0006"), "{schedule}");
    let world = replayer.check_header(0x12, 0x22).unwrap_err().to_string();
    assert!(world.contains("ATL-REPLAY-0007"), "{world}");
    assert!(
        with_header(0, 0).check_header(5, 6).is_ok(),
        "nothing recorded, nothing to compare"
    );
    assert!(
        with_header(0x11, 0).check_header(0x11, 99).is_ok(),
        "only the recorded half is checked"
    );
}

#[test]
fn the_schedule_is_reported_before_the_initial_world() {
    let error = with_header(1, 2).check_header(3, 4).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-REPLAY-0006");
}

#[test]
fn a_divergence_says_which_checkpoint_last_matched() {
    let mut r = Recorder::new(1, 64);
    for (tick, hash) in [(10, 1), (20, 2), (30, 3)] {
        r.checkpoint(tick, hash).unwrap();
    }
    let replayer = Replayer::new(r.finish());
    let late = replayer
        .first_divergence(&[(10, 1), (20, 2), (30, 99)])
        .unwrap();
    assert_eq!((late.tick, late.since), (30, 20), "it began after tick 20");
    let early = replayer.first_divergence(&[(10, 99), (20, 2)]).unwrap();
    assert_eq!(
        (early.tick, early.since),
        (10, 0),
        "nothing matched before it"
    );
    let text = replayer.verify(30, 99).unwrap_err().to_string();
    assert!(
        text.contains("tick 30") && text.contains("tick 20"),
        "{text}"
    );
    let first = replayer.verify(10, 99).unwrap_err().to_string();
    assert!(
        first.contains("tick 10") && first.contains("tick 0"),
        "{first}"
    );
}

#[test]
fn the_replayer_exposes_the_recording_settings() {
    let replayer = Replayer::new(recording());
    assert_eq!(replayer.seed(), 7);
    assert_eq!(replayer.rate_hz(), 64);
    assert_eq!(replayer.last_tick(), 10);
}

#[test]
fn the_configuration_must_match_when_the_recording_has_a_hash() {
    let with_hash = Replayer::new(Recorder::new(1, 64).with_config_hash(42).finish());
    assert!(with_hash.check_config(42).is_ok());
    let err = with_hash.check_config(43).unwrap_err().to_string();
    assert!(err.contains("ATL-REPLAY-0005"), "{err}");
    let without = Replayer::new(Recorder::new(1, 64).finish());
    assert!(
        without.check_config(12345).is_ok(),
        "nothing was recorded, nothing to compare"
    );
}

#[test]
fn a_replay_computing_another_world_hash_version_is_refused_with_a_code() {
    let rec = Recorder::new(1, 64).finish();
    let replayer = Replayer::new(rec);
    assert_eq!(replayer.hash_version(), 6);
    replayer.check_hash_version(6).unwrap();
    let error = replayer.check_hash_version(4).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-REPLAY-0008");
}

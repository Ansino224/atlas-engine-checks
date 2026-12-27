//! Tests of `recording`.

use atlas_input::{ActionSample, TickInput};
use atlas_reflect::Value;

use super::{Recorder, Recording, MAX_RECORDING_BYTES};

fn input(n: u64) -> Value {
    Value::Struct(vec![
        ("jump".into(), Value::Bool(n.is_multiple_of(2))),
        ("axis".into(), Value::Float(0.5)),
    ])
}

fn sample() -> Recording {
    let mut r = Recorder::new(42, 64);
    r.input(0, input(0)).unwrap();
    r.input(0, input(1)).unwrap();
    r.input(5, input(2)).unwrap();
    r.checkpoint(0, 0xdead_beef).unwrap();
    r.checkpoint(60, u64::MAX).unwrap();
    r.finish()
}

#[test]
fn the_header_is_kept_and_survives_both_text_forms() {
    let rec = {
        let mut r = Recorder::new(7, 64)
            .with_config_hash(11)
            .with_header(0xAAAA, 0xBBBB);
        r.checkpoint(10, 5).unwrap();
        r.finish()
    };
    assert_eq!((rec.world_hash0, rec.schedule_hash), (0xAAAA, 0xBBBB));
    assert_eq!(Recording::from_value(&rec.to_value()).unwrap(), rec);
    assert_eq!(Recording::from_atl(&rec.to_atl().unwrap()).unwrap(), rec);
}

#[test]
fn a_current_version_recording_must_carry_the_header_fields() {
    for missing in ["world_hash0", "schedule_hash"] {
        let mut value = sample().to_value();
        if let Value::Struct(fields) = &mut value {
            fields.retain(|(name, _)| name != missing);
        }
        let error = Recording::from_value(&value).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-REPLAY-0004", "{missing}");
    }
}

#[test]
fn version_two_recordings_are_rejected_up_front() {
    let mut value = sample().to_value();
    if let Value::Struct(fields) = &mut value {
        for (name, field) in fields.iter_mut() {
            if name == "version" {
                *field = Value::UInt(2);
            }
        }
    }
    let error = Recording::from_value(&value).unwrap_err().to_string();
    assert!(error.contains("unsupported version 2"), "{error}");
}

#[test]
fn the_recorder_keeps_everything_in_order() {
    let rec = sample();
    assert_eq!(
        (rec.seed, rec.rate_hz, rec.version),
        (42, 64, Recording::VERSION)
    );
    assert_eq!(rec.inputs.len(), 3);
    assert_eq!(rec.inputs[2].tick, 5);
    assert_eq!(rec.checkpoints.len(), 2);
}

#[test]
fn inputs_must_not_go_back_in_time() {
    let mut r = Recorder::new(1, 64);
    r.input(10, Value::Null).unwrap();
    r.input(10, Value::Null).unwrap();
    let error = r.input(9, Value::Null).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-REPLAY-0002");
}

#[test]
fn checkpoints_must_strictly_increase() {
    let mut r = Recorder::new(1, 64);
    r.checkpoint(10, 1).unwrap();
    assert_eq!(
        r.checkpoint(10, 2).unwrap_err().code().to_string(),
        "ATL-REPLAY-0003"
    );
    assert_eq!(
        r.checkpoint(3, 2).unwrap_err().code().to_string(),
        "ATL-REPLAY-0003"
    );
    r.checkpoint(11, 3).unwrap();
}

#[test]
fn text_round_trip_preserves_the_recording() {
    let rec = sample();
    let text = rec.to_atl().unwrap();
    let back = Recording::from_atl(&text).unwrap();
    assert_eq!(back.seed, rec.seed);
    assert_eq!(back.rate_hz, rec.rate_hz);
    assert_eq!(back.checkpoints, rec.checkpoints);
    assert_eq!(back.inputs.len(), rec.inputs.len());
    assert_eq!(back.inputs[2].tick, 5);
    assert_eq!(back.inputs[0].value.field("axis"), Some(&Value::Float(0.5)));
}

#[test]
fn damaged_or_future_recordings_are_rejected_with_a_code() {
    for bad in [
        "",
        "{",
        "//! atlas recording 1\n[1, 2]\n",
        "//! atlas recording 1\n{ version: 1 }\n",
        "//! atlas scene 1\n{}\n",
    ] {
        let error = Recording::from_atl(bad).unwrap_err();
        assert!(
            ["ATL-FORMAT-0003", "ATL-REPLAY-0004"].contains(&error.code().to_string().as_str()),
            "`{bad}` gave {}",
            error.code()
        );
    }
    let future = Recording {
        version: Recording::VERSION + 1,
        ..sample()
    };
    assert!(Recording::from_atl(&future.to_atl().unwrap()).is_err());
}

#[test]
fn recordings_with_the_old_byte_wise_state_hashes_are_rejected() {
    // Version 1 stored state hashes made with FNV-1a; version 2 uses StateHasher v2, so a
    // version 1 file could never verify and must say so up front.
    let old = Recording {
        version: 1,
        ..sample()
    };
    let error = Recording::from_atl(&old.to_atl().unwrap())
        .unwrap_err()
        .to_string();
    assert!(error.contains("unsupported version 1"), "{error}");
}

#[test]
fn unordered_files_are_rejected_on_load() {
    let mut rec = sample();
    rec.inputs.swap(0, 2);
    let text = rec.to_atl().unwrap();
    assert_eq!(
        Recording::from_atl(&text).unwrap_err().code().to_string(),
        "ATL-REPLAY-0004"
    );
}

#[test]
fn the_config_hash_is_recorded_and_survives_the_text_round_trip() {
    let mut recorder = Recorder::new(7, 60).with_config_hash(0xABCD_EF01_2345_6789);
    recorder.checkpoint(1, 5).unwrap();
    let recording = recorder.finish();
    assert_eq!(recording.config_hash, 0xABCD_EF01_2345_6789);
    let again = Recording::from_atl(&recording.to_atl().unwrap()).unwrap();
    assert_eq!(again, recording);
}

#[test]
fn a_zero_header_means_not_recorded_and_still_loads() {
    let recording = Recorder::new(1, 60).finish();
    assert_eq!(
        (
            recording.config_hash,
            recording.world_hash0,
            recording.schedule_hash
        ),
        (0, 0, 0)
    );
    let loaded = Recording::from_value(&recording.to_value()).unwrap();
    assert_eq!(loaded, recording);
}

#[test]
fn the_config_hash_is_required_like_the_rest_of_the_header() {
    let Value::Struct(mut fields) = Recorder::new(1, 60).finish().to_value() else {
        panic!("a recording is a struct");
    };
    fields.retain(|(name, _)| name != "config_hash");
    let error = Recording::from_value(&Value::Struct(fields)).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-REPLAY-0004");
}

#[test]
fn a_version_5_recording_declares_its_world_hash_version_and_round_trips_it() {
    let rec = sample();
    assert_eq!((rec.version, rec.hash_version), (5, 6));
    let text = rec.to_atl().unwrap();
    assert!(text.contains("hash_version: 6"), "{text}");
    assert_eq!(Recording::from_atl(&text).unwrap(), rec);
    let mut value = rec.to_value();
    if let Value::Struct(fields) = &mut value {
        fields.retain(|(name, _)| name != "hash_version");
    }
    let error = Recording::from_value(&value).unwrap_err().to_string();
    assert!(error.contains("hash_version"), "{error}");
    for bad in [3_u64, 7] {
        let mut value = rec.to_value();
        if let Value::Struct(fields) = &mut value {
            for (name, field) in fields.iter_mut() {
                if name == "hash_version" {
                    *field = Value::UInt(bad);
                }
            }
        }
        let error = Recording::from_value(&value).unwrap_err().to_string();
        assert!(error.contains("REPLAY-0008"), "{bad}: {error}");
    }
}

#[test]
fn a_version_4_recording_still_loads_and_means_world_hash_version_4() {
    let mut value = sample().to_value();
    if let Value::Struct(fields) = &mut value {
        fields.retain(|(name, _)| name != "hash_version");
        for (name, field) in fields.iter_mut() {
            if name == "version" {
                *field = Value::UInt(4);
            }
        }
    }
    let old = Recording::from_value(&value).unwrap();
    assert_eq!((old.version, old.hash_version), (4, 4));
    // It writes back as it came: no `hash_version` field in a version 4 file.
    assert_eq!(old.to_value(), value);
}

/// The world hash of version 5 left out the levels and their periods (EO-2): a recording made with
/// it cannot be verified, and says so by the number instead of diverging.
#[test]
fn a_version_5_recording_is_refused_by_version() {
    let old = sample().to_atl().unwrap();
    let old = old.replace("hash_version: 6", "hash_version: 5");
    assert!(old.contains("hash_version: 5"), "{old}");
    let error = Recording::from_atl(&old).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-REPLAY-0008");
    let text = error.to_string();
    assert!(
        text.contains("uses 5") && text.contains("computes 6"),
        "{text}"
    );
}

/// The input of `tick` with three actions held.
fn held(tick: u64) -> TickInput {
    let mut input = TickInput::new(tick);
    for name in ["jump", "run", "use"] {
        let sample = ActionSample {
            value: 1.0,
            down: true,
            pressed: tick == 0,
            released: false,
        };
        input.actions.insert(name.to_owned(), sample);
    }
    input
}

#[test]
fn a_recording_of_an_hour_replays() {
    const HOUR: u64 = 60 * 60 * 60;
    let mut r = Recorder::new(1, 60);
    for tick in 0..HOUR {
        r.tick_input(&held(tick)).unwrap();
    }
    let recording = r.finish();
    let text = recording.to_atl().unwrap();
    let read = Recording::from_atl(&text).unwrap();
    // Without the text of an hour in a failure.
    let same = read == recording;
    assert!(same);
    let inputs = read.tick_inputs().unwrap();
    assert_eq!(inputs.len() as u64, HOUR);
    assert_eq!(inputs[&(HOUR - 1)], held(HOUR - 1));
}

#[test]
fn an_input_with_a_long_text_replays() {
    let long = "a".repeat((1 << 20) + 1);
    let mut r = Recorder::new(1, 64);
    r.input(0, Value::Str(long)).unwrap();
    let recording = r.finish();
    let read = Recording::from_atl(&recording.to_atl().unwrap()).unwrap();
    let same = read == recording;
    assert!(same);
}

#[test]
fn an_input_too_deep_to_read_back_is_refused_at_the_write() {
    // The recording, its list and the event are three levels of the 64.
    let deep = |depth: usize| {
        let value = (0..depth).fold(Value::Null, |inner, _| Value::List(vec![inner]));
        let mut r = Recorder::new(1, 64);
        r.input(0, value).unwrap();
        r.finish()
    };
    let text = deep(61).to_atl().unwrap();
    assert_eq!(Recording::from_atl(&text).unwrap(), deep(61));
    let error = deep(62).to_atl().unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-FORMAT-0008", "{error}");
}

#[test]
fn a_recording_above_the_ceiling_is_refused_by_its_size() {
    Recording::check_size(MAX_RECORDING_BYTES).unwrap();
    let error = Recording::check_size(MAX_RECORDING_BYTES + 1).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-REPLAY-0004");
    assert!(error.to_string().contains("1073741825 bytes"), "{error}");
}

#[test]
fn a_tick_input_that_does_not_read_back_is_refused_by_the_recorder() {
    let mut input = held(3);
    input.vectors.insert("move".to_owned(), [f64::NAN, 0.0]);
    let mut r = Recorder::new(1, 64);
    let error = r.tick_input(&input).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-REPLAY-0004", "{error}");
    assert!(r.finish().inputs.is_empty());
}

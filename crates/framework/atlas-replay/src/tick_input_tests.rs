//! Tests of `tick_input`: the per-tick action input of `atlas-input` in a recording.

#![expect(
    clippy::float_cmp,
    reason = "recorded values must read back bit for bit"
)]

use atlas_input::{ActionSample, TickInput};
use atlas_reflect::Value;
use proptest::prelude::*;

use super::{tick_input_from_value, tick_input_value};
use crate::{Recorder, Recording};

fn sample(tick: u64) -> TickInput {
    let mut input = TickInput::new(tick);
    input.actions.insert(
        "jump".into(),
        ActionSample {
            value: 1.0,
            down: true,
            pressed: true,
            released: false,
        },
    );
    input.actions.insert(
        "move_x".into(),
        ActionSample {
            value: -0.25,
            down: false,
            pressed: false,
            released: true,
        },
    );
    input.vectors.insert("move".into(), [-0.25, 0.1]);
    input
}

fn code(error: &atlas_core::AtlasError) -> String {
    error.code().to_string()
}

#[test]
fn a_tick_input_reads_back_from_its_value() {
    let input = sample(9);
    let value = tick_input_value(&input);
    assert_eq!(tick_input_from_value(9, &value).unwrap(), input);
    let empty = TickInput::new(4);
    assert_eq!(
        tick_input_from_value(4, &tick_input_value(&empty)).unwrap(),
        empty
    );
    // The tick comes from the recording entry, not from the value.
    assert_eq!(tick_input_from_value(3, &value).unwrap().tick, 3);
}

#[test]
fn recorded_tick_inputs_survive_the_text_and_skip_empty_ticks() {
    let mut recorder = Recorder::new(1, 60);
    recorder.tick_input(&sample(0)).unwrap();
    recorder.tick_input(&TickInput::new(1)).unwrap();
    recorder.tick_input(&sample(2)).unwrap();
    let recording = recorder.finish();
    assert_eq!(
        recording.inputs.iter().map(|e| e.tick).collect::<Vec<_>>(),
        [0, 2],
        "a tick with every action at rest is not stored"
    );
    let read = Recording::from_atl(&recording.to_atl().unwrap()).unwrap();
    let ticks = read.tick_inputs().unwrap();
    assert_eq!(ticks.len(), 2);
    assert_eq!(ticks.get(&0), Some(&sample(0)));
    assert_eq!(ticks.get(&2), Some(&sample(2)));
    assert_eq!(ticks.get(&1), None);
}

#[test]
fn an_older_tick_input_is_refused_by_the_recorder() {
    let mut recorder = Recorder::new(1, 60);
    recorder.tick_input(&sample(5)).unwrap();
    let error = recorder.tick_input(&sample(4)).unwrap_err();
    assert_eq!(code(&error), "ATL-REPLAY-0002");
}

#[test]
fn two_inputs_at_one_tick_are_not_a_tick_input_recording() {
    let mut recorder = Recorder::new(1, 60);
    recorder.tick_input(&sample(5)).unwrap();
    recorder.tick_input(&sample(5)).unwrap();
    let error = recorder.finish().tick_inputs().unwrap_err();
    assert_eq!(code(&error), "ATL-REPLAY-0004");
    assert!(error.to_string().contains("tick 5"), "{error}");
}

fn action(fields: &[(&str, Value)]) -> Value {
    let mut all = vec![
        ("name".to_owned(), Value::Str("jump".into())),
        ("value".to_owned(), Value::Float(1.0)),
        ("down".to_owned(), Value::Bool(true)),
        ("pressed".to_owned(), Value::Bool(false)),
        ("released".to_owned(), Value::Bool(false)),
    ];
    for (name, value) in fields {
        let slot = all.iter_mut().find(|(n, _)| n == name).unwrap();
        slot.1 = value.clone();
    }
    Value::Struct(all)
}

fn vector(fields: &[(&str, Value)]) -> Value {
    let mut all = vec![
        ("name".to_owned(), Value::Str("move".into())),
        ("x".to_owned(), Value::Float(0.0)),
        ("y".to_owned(), Value::Float(1.0)),
    ];
    for (name, value) in fields {
        let slot = all.iter_mut().find(|(n, _)| n == name).unwrap();
        slot.1 = value.clone();
    }
    Value::Struct(all)
}

fn input_of(actions: Vec<Value>, vectors: Vec<Value>) -> Value {
    Value::Struct(vec![
        ("actions".into(), Value::List(actions)),
        ("vectors".into(), Value::List(vectors)),
    ])
}

#[test]
fn a_good_value_of_each_part_is_read() {
    let input = tick_input_from_value(0, &input_of(vec![action(&[])], vec![vector(&[])])).unwrap();
    assert_eq!(
        input.action("jump"),
        ActionSample {
            value: 1.0,
            down: true,
            pressed: false,
            released: false
        }
    );
    assert_eq!(input.vector("move"), [0.0, 1.0]);
}

#[test]
fn a_damaged_tick_input_is_an_invalid_recording() {
    let not_float = Value::Str("1".into());
    let bad = [
        Value::Null,
        Value::Struct(vec![("vectors".into(), Value::List(Vec::new()))]),
        Value::Struct(vec![("actions".into(), Value::List(Vec::new()))]),
        Value::Struct(vec![
            ("actions".into(), Value::Bool(true)),
            ("vectors".into(), Value::List(Vec::new())),
        ]),
        input_of(vec![Value::Null], Vec::new()),
        input_of(vec![action(&[("name", Value::UInt(1))])], Vec::new()),
        input_of(vec![action(&[("value", not_float.clone())])], Vec::new()),
        input_of(
            vec![action(&[("value", Value::Float(f64::NAN))])],
            Vec::new(),
        ),
        input_of(
            vec![action(&[("value", Value::Float(f64::INFINITY))])],
            Vec::new(),
        ),
        input_of(vec![action(&[("down", Value::UInt(1))])], Vec::new()),
        input_of(vec![action(&[("pressed", Value::Null)])], Vec::new()),
        input_of(vec![action(&[("released", Value::Float(0.0))])], Vec::new()),
        input_of(vec![action(&[]), action(&[])], Vec::new()),
        input_of(Vec::new(), vec![Value::Null]),
        input_of(Vec::new(), vec![vector(&[("name", Value::Bool(false))])]),
        input_of(Vec::new(), vec![vector(&[("x", not_float.clone())])]),
        input_of(Vec::new(), vec![vector(&[("y", not_float)])]),
        input_of(Vec::new(), vec![vector(&[("y", Value::Float(f64::NAN))])]),
        input_of(Vec::new(), vec![vector(&[]), vector(&[])]),
    ];
    for value in bad {
        let error = tick_input_from_value(0, &value).unwrap_err();
        assert_eq!(code(&error), "ATL-REPLAY-0004", "{value:?}: {error}");
    }
}

fn any_sample() -> impl Strategy<Value = ActionSample> {
    (-2.0..2.0_f64, any::<bool>(), any::<bool>(), any::<bool>()).prop_map(
        |(value, down, pressed, released)| ActionSample {
            value,
            down,
            pressed,
            released,
        },
    )
}

proptest! {
    #[test]
    fn any_tick_input_survives_the_recording_text(
        tick in 0_u64..1_000_000,
        actions in proptest::collection::btree_map("[a-z_]{1,8}", any_sample(), 0..5),
        vectors in proptest::collection::btree_map("[a-z_]{1,8}", (-1.0..1.0_f64, -1.0..1.0_f64), 0..3),
    ) {
        let input = TickInput {
            tick,
            actions,
            vectors: vectors.into_iter().map(|(k, (x, y))| (k, [x, y])).collect(),
        };
        let mut recorder = Recorder::new(1, 60);
        recorder.tick_input(&input).unwrap();
        let text = recorder.finish().to_atl().unwrap();
        let read = Recording::from_atl(&text).unwrap().tick_inputs().unwrap();
        if input.is_empty() {
            prop_assert!(read.is_empty());
        } else {
            prop_assert_eq!(read.get(&tick), Some(&input));
        }
    }
}

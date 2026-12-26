//! Scripted input as a recording, the fixed clock and the first difference of two states.

use atlas_reflect::Value;

use crate::golden::{first_difference, Row};
use crate::input::{FixedClock, InputScript};
use crate::scenario::InputValue;

#[test]
fn a_button_has_its_edges_on_the_ticks_it_changes() {
    let mut script = InputScript::new();
    script
        .set(2, "jump", InputValue::Button(0.0))
        .set(0, "move", InputValue::Vector([0.5, -1.0]))
        .set(1, "jump", InputValue::Button(1.0))
        .set(3, "move", InputValue::Vector([0.0, 0.0]));
    let ticks = script.recording(5).unwrap().tick_inputs().unwrap();
    let jump = |tick: u64| ticks.get(&tick).map(|input| input.action("jump"));
    let moved = |tick: u64| ticks.get(&tick).map(|input| input.vector("move"));
    assert_eq!(moved(0), Some([0.5, -1.0]));
    assert!(jump(0).is_some_and(|a| a.is_rest()));
    let pressed = jump(1).unwrap();
    assert!(pressed.down && pressed.pressed && !pressed.released);
    assert!((pressed.value - 1.0).abs() < 1e-12);
    let released = jump(2).unwrap();
    assert!(!released.down && !released.pressed && released.released);
    assert_eq!(moved(2), Some([0.5, -1.0]), "held until it changes");
    assert_eq!(ticks.get(&3), None, "a tick at rest is not recorded");
    assert_eq!(ticks.get(&4), None);
}

#[test]
fn a_held_button_is_pressed_once() {
    let mut script = InputScript::new();
    script.set(0, "select", InputValue::Button(1.0));
    let ticks = script.recording(3).unwrap().tick_inputs().unwrap();
    assert!(ticks[&0].action("select").pressed);
    assert!(ticks[&1].action("select").down && !ticks[&1].action("select").pressed);
    assert_eq!(script.recording(0).unwrap().inputs.len(), 0);
}

#[test]
fn the_fixed_clock_counts_ticks() {
    let clock = FixedClock::run();
    assert_eq!(clock.rate_hz, 60);
    assert!((clock.dt() - 1.0 / 60.0).abs() < 1e-15);
    assert!((clock.seconds(90) - 1.5).abs() < 1e-12);
    assert!(
        (FixedClock { rate_hz: 0 }.dt() - 1.0).abs() < 1e-15,
        "a zero rate is one tick a second"
    );
}

fn row(entity: &str, field: &str, value: f64) -> Row {
    Row {
        entity: entity.to_owned(),
        field: field.to_owned(),
        value: Value::Float(value),
    }
}

#[test]
fn the_first_difference_names_entity_and_field() {
    let golden = [
        row("ent_a", "position.x", 1.0),
        row("ent_b", "position.x", 2.0),
    ];
    assert_eq!(first_difference(&golden, &golden), None);
    let moved = [
        row("ent_a", "position.x", 1.0),
        row("ent_b", "position.x", 2.5),
    ];
    assert_eq!(
        first_difference(&golden, &moved),
        Some((
            "ent_b".to_owned(),
            "position.x".to_owned(),
            Some(Value::Float(2.0)),
            Some(Value::Float(2.5))
        ))
    );
    // An entity only the run has, sorted before the golden's next one.
    let added = [
        row("ent_a", "position.x", 1.0),
        row("ent_aa", "position.x", 0.0),
        row("ent_b", "position.x", 2.0),
    ];
    let (entity, _, expected, actual) = first_difference(&golden, &added).unwrap();
    assert_eq!(
        (entity.as_str(), expected, actual),
        ("ent_aa", None, Some(Value::Float(0.0)))
    );
    // An entity the run lost.
    let lost = [row("ent_a", "position.x", 1.0)];
    let (entity, _, expected, actual) = first_difference(&golden, &lost).unwrap();
    assert_eq!(
        (entity.as_str(), expected, actual),
        ("ent_b", Some(Value::Float(2.0)), None)
    );
    let (entity, _, expected, _) = first_difference(&lost, &golden).unwrap();
    assert_eq!((entity.as_str(), expected), ("ent_b", None));
    // A NaN equals itself bit for bit; -0.0 is not 0.0.
    let nan = [row("ent_a", "position.x", f64::NAN)];
    assert_eq!(first_difference(&nan, &nan), None);
    assert!(first_difference(&[row("ent_a", "f", 0.0)], &[row("ent_a", "f", -0.0)]).is_some());
}

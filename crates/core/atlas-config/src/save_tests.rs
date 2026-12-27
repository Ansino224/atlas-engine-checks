//! Tests of what a layer holds for saving, and of the save debounce.

use std::time::Duration;

use crate::{Config, Layer, SaveDebounce, Spec, Value};

fn config() -> Config {
    Config::new(vec![
        Spec::new("gfx.shadows", 2_i64),
        Spec::new("gfx.bloom", false),
        Spec::new("audio.volume", 0.8_f64),
    ])
    .unwrap()
}

#[test]
fn a_layer_reports_every_value_it_holds() {
    let mut c = config();
    c.set(Layer::User, "gfx.shadows", Value::from(2_i64))
        .unwrap(); // the default, set on purpose
    c.set(Layer::User, "gfx.bloom", Value::from(true)).unwrap();
    c.set(Layer::Project, "audio.volume", Value::from(0.5))
        .unwrap();
    let held: Vec<_> = c.layer_values(Layer::User).into_iter().collect();
    assert_eq!(
        held,
        [
            ("gfx.bloom".to_owned(), Value::from(true)),
            ("gfx.shadows".to_owned(), Value::from(2_i64)),
        ]
    );
    assert!(c.layer_values(Layer::Command).is_empty());
}

#[test]
fn the_changes_of_a_layer_leave_out_what_equals_the_default() {
    let mut c = config();
    c.set(Layer::User, "gfx.shadows", Value::from(2_i64))
        .unwrap();
    c.set(Layer::User, "gfx.bloom", Value::from(true)).unwrap();
    let changes = c.layer_changes(Layer::User);
    assert_eq!(changes.len(), 1);
    assert_eq!(changes.get("gfx.bloom"), Some(&Value::from(true)));
}

#[test]
fn a_change_that_differs_from_the_default_but_equals_a_lower_layer_is_still_saved() {
    // The file is the user's own statement; what the project says may change later.
    let mut c = config();
    c.set(Layer::Project, "gfx.shadows", Value::from(4_i64))
        .unwrap();
    c.set(Layer::User, "gfx.shadows", Value::from(4_i64))
        .unwrap();
    assert_eq!(c.layer_changes(Layer::User).len(), 1);
}

#[test]
fn tagged_entries_are_not_part_of_the_plain_values() {
    let mut c = config();
    c.set_tagged(Layer::User, &["mobile"], "gfx.shadows", Value::from(0_i64))
        .unwrap();
    assert!(c.layer_values(Layer::User).is_empty());
}

const QUIET: Duration = Duration::from_secs(2);
const MAX: Duration = Duration::from_secs(10);

fn at(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}

#[test]
fn nothing_is_due_until_something_changed() {
    let d = SaveDebounce::new(QUIET, MAX);
    assert!(!d.due(at(100)));
}

#[test]
fn a_change_becomes_due_after_the_quiet_time() {
    let mut d = SaveDebounce::new(QUIET, MAX);
    d.mark(at(5));
    assert!(!d.due(at(5)));
    assert!(!d.due(at(6)));
    assert!(d.due(at(7)), "two quiet seconds have passed");
}

#[test]
fn new_changes_push_the_save_back() {
    let mut d = SaveDebounce::new(QUIET, MAX);
    d.mark(at(5));
    d.mark(at(6));
    d.mark(at(7));
    assert!(!d.due(at(8)));
    assert!(d.due(at(9)));
}

#[test]
fn a_steady_stream_of_changes_still_saves_after_the_longest_wait() {
    let mut d = SaveDebounce::new(QUIET, MAX);
    d.mark(at(0));
    for second in 1..10 {
        d.mark(at(second));
        assert!(!d.due(at(second)), "second {second}");
    }
    d.mark(at(10));
    assert!(d.due(at(10)), "ten seconds after the first change");
}

#[test]
fn saving_clears_the_wish_to_save() {
    let mut d = SaveDebounce::new(QUIET, MAX);
    d.mark(at(0));
    assert!(d.due(at(3)));
    d.saved();
    assert!(!d.due(at(100)));
    d.mark(at(200));
    assert!(!d.due(at(200)));
    assert!(d.due(at(202)));
}

#[test]
fn a_clock_that_goes_back_does_not_panic_or_save_early() {
    let mut d = SaveDebounce::new(QUIET, MAX);
    d.mark(at(50));
    assert!(!d.due(at(10)));
}

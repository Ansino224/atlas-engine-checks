//! Tests of specialisation tags (`set_tagged`, `set_active_tags`) and of per-key watchers.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use crate::config::{Boundary, Config, Layer};
use crate::spec::{Apply, Scope, Spec};
use crate::value::Value;

fn config() -> Config {
    Config::new(vec![
        Spec::new("gfx.shadows", 4_i64)
            .range(0.0, 8.0)
            .scope(Scope::Presentation),
        Spec::new("gfx.quality", "high").choices(&["low", "medium", "high"]),
        Spec::new("sim.gravity", 9.8)
            .scope(Scope::Simulation)
            .apply(Apply::NextTick),
        Spec::new("net.max_packet", 1400_i64)
            .range(64.0, 65_535.0)
            .scope(Scope::Security),
    ])
    .unwrap()
}

fn int(config: &Config, key: &str) -> i64 {
    config.get_int(key).unwrap()
}

fn text(message: atlas_core::Result<()>) -> String {
    message.unwrap_err().to_string()
}

#[test]
fn a_tagged_value_applies_only_while_all_its_tags_are_active() {
    let mut c = config();
    c.set_tagged(Layer::Project, &["mobile"], "gfx.shadows", 1_i64.into())
        .unwrap();
    assert_eq!(int(&c, "gfx.shadows"), 4, "no tag is active");
    c.set_active_tags(&["mobile"]).unwrap();
    assert_eq!(int(&c, "gfx.shadows"), 1);
    c.set_active_tags(&["desktop"]).unwrap();
    assert_eq!(int(&c, "gfx.shadows"), 4, "another platform");
    c.set_tagged(
        Layer::Project,
        &["mobile", "low_end"],
        "gfx.shadows",
        0_i64.into(),
    )
    .unwrap();
    c.set_active_tags(&["mobile"]).unwrap();
    assert_eq!(int(&c, "gfx.shadows"), 1, "one of the two tags is missing");
}

#[test]
fn the_more_specific_entry_of_a_layer_wins() {
    let mut c = config();
    c.set(Layer::Project, "gfx.shadows", 6_i64.into()).unwrap();
    c.set_tagged(Layer::Project, &["mobile"], "gfx.shadows", 2_i64.into())
        .unwrap();
    c.set_tagged(
        Layer::Project,
        &["mobile", "low_end"],
        "gfx.shadows",
        0_i64.into(),
    )
    .unwrap();
    c.set_active_tags(&["low_end", "mobile"]).unwrap();
    assert_eq!(int(&c, "gfx.shadows"), 0, "two tags beat one");
    c.set_active_tags(&["mobile"]).unwrap();
    assert_eq!(int(&c, "gfx.shadows"), 2, "one tag beats none");
    c.set_active_tags(&[]).unwrap();
    assert_eq!(int(&c, "gfx.shadows"), 6, "the plain value of the layer");
}

#[test]
fn a_higher_layer_beats_specificity_in_a_lower_one() {
    let mut c = config();
    c.set_tagged(
        Layer::Project,
        &["mobile", "low_end"],
        "gfx.shadows",
        0_i64.into(),
    )
    .unwrap();
    c.set(Layer::User, "gfx.shadows", 7_i64.into()).unwrap();
    c.set_active_tags(&["mobile", "low_end"]).unwrap();
    assert_eq!(int(&c, "gfx.shadows"), 7);
    assert_eq!(c.provenance("gfx.shadows"), Some(Some(Layer::User)));
}

#[test]
fn equally_specific_entries_are_ordered_by_the_priority_of_the_active_tags() {
    let mut c = config();
    c.set_tagged(Layer::Project, &["a"], "gfx.shadows", 1_i64.into())
        .unwrap();
    c.set_tagged(Layer::Project, &["b"], "gfx.shadows", 2_i64.into())
        .unwrap();
    c.set_active_tags(&["a", "b"]).unwrap();
    assert_eq!(int(&c, "gfx.shadows"), 1, "`a` was listed first");
    c.set_active_tags(&["b", "a"]).unwrap();
    assert_eq!(int(&c, "gfx.shadows"), 2, "`b` was listed first");
    // The order the entries were written in does not matter.
    let mut other = config();
    other
        .set_tagged(Layer::Project, &["b"], "gfx.shadows", 2_i64.into())
        .unwrap();
    other
        .set_tagged(Layer::Project, &["a"], "gfx.shadows", 1_i64.into())
        .unwrap();
    other.set_active_tags(&["a", "b"]).unwrap();
    assert_eq!(int(&other, "gfx.shadows"), 1);
}

#[test]
fn a_tie_is_decided_by_the_best_tag_not_by_the_order_the_tags_were_written_in() {
    let mut c = config();
    c.set_tagged(Layer::Project, &["a", "d"], "gfx.shadows", 1_i64.into())
        .unwrap();
    c.set_tagged(Layer::Project, &["b", "c"], "gfx.shadows", 2_i64.into())
        .unwrap();
    c.set_active_tags(&["c", "a", "x", "y", "b", "d"]).unwrap();
    assert_eq!(
        int(&c, "gfx.shadows"),
        2,
        "`c` is the most important tag of all, and `b`+`c` has it"
    );
}

#[test]
fn setting_with_no_tags_replaces_the_plain_value_of_the_layer() {
    let mut c = config();
    c.set(Layer::Project, "gfx.shadows", 1_i64.into()).unwrap();
    c.set_tagged(Layer::Project, &[], "gfx.shadows", 5_i64.into())
        .unwrap();
    assert_eq!(int(&c, "gfx.shadows"), 5);
}

#[test]
fn the_order_of_the_tags_of_an_entry_does_not_matter_and_an_empty_list_is_a_plain_set() {
    let mut c = config();
    c.set_tagged(Layer::Project, &["b", "a"], "gfx.shadows", 1_i64.into())
        .unwrap();
    c.set_tagged(Layer::Project, &["a", "b"], "gfx.shadows", 3_i64.into())
        .unwrap();
    c.set_active_tags(&["a", "b"]).unwrap();
    assert_eq!(int(&c, "gfx.shadows"), 3, "the same entry, replaced");
    c.set_tagged(Layer::Project, &[], "gfx.shadows", 5_i64.into())
        .unwrap();
    c.set_active_tags(&[]).unwrap();
    assert_eq!(int(&c, "gfx.shadows"), 5);
    c.unset_tagged(Layer::Project, &["b", "a"], "gfx.shadows");
    c.set_active_tags(&["a", "b"]).unwrap();
    assert_eq!(
        int(&c, "gfx.shadows"),
        5,
        "the tagged entry is gone, the plain one stays"
    );
}

#[test]
fn unsetting_a_layer_removes_its_plain_and_tagged_entries_together() {
    let mut c = config();
    c.set(Layer::Project, "gfx.shadows", 6_i64.into()).unwrap();
    c.set_tagged(Layer::Project, &["mobile"], "gfx.shadows", 2_i64.into())
        .unwrap();
    c.set_active_tags(&["mobile"]).unwrap();
    c.unset(Layer::Project, "gfx.shadows");
    assert_eq!(int(&c, "gfx.shadows"), 4);
    c.set_active_tags(&[]).unwrap();
    assert_eq!(int(&c, "gfx.shadows"), 4);
    assert_eq!(c.provenance("gfx.shadows"), Some(None));
}

#[test]
fn changing_the_active_tags_reports_exactly_the_keys_whose_value_changed() {
    let mut c = config();
    c.set_tagged(Layer::Project, &["mobile"], "gfx.shadows", 1_i64.into())
        .unwrap();
    c.set_tagged(Layer::Project, &["mobile"], "gfx.quality", "high".into())
        .unwrap();
    c.set_tagged(Layer::Project, &["desktop"], "sim.gravity", 9.0.into())
        .unwrap();
    c.take_changed();
    c.set_active_tags(&["mobile"]).unwrap();
    assert_eq!(
        c.take_changed(),
        ["gfx.shadows"],
        "quality is 'high' either way"
    );
    c.set_active_tags(&["mobile"]).unwrap();
    assert!(c.take_changed().is_empty(), "nothing changed");
    c.set_active_tags(&["desktop"]).unwrap();
    let mut changed = c.take_changed();
    changed.sort();
    assert_eq!(changed, ["gfx.shadows", "sim.gravity"]);
    assert_eq!(c.active_tags(), ["desktop"]);
}

#[test]
fn tagged_values_are_validated_like_any_other() {
    let mut c = config();
    assert!(
        text(c.set_tagged(Layer::Project, &["x"], "gfx.shadows", 99_i64.into()))
            .contains("CFG-0003")
    );
    assert!(
        text(c.set_tagged(Layer::Project, &["x"], "gfx.shadows", "no".into())).contains("CFG-0002")
    );
    assert!(text(c.set_tagged(Layer::Project, &["x"], "nope", 1_i64.into())).contains("CFG-0001"));
    assert!(
        text(c.set_tagged(Layer::Package, &["x"], "net.max_packet", 100_i64.into()))
            .contains("CFG-0007")
    );
    for bad in ["", "Mobile", "a b", "a.b"] {
        let message = text(c.set_tagged(Layer::Project, &[bad], "gfx.shadows", 1_i64.into()));
        assert!(message.contains("CFG-0010"), "{bad:?}: {message}");
        assert!(c.set_active_tags(&[bad]).is_err(), "{bad:?}");
    }
    c.set_active_tags(&["ok-1", "ok_2"]).unwrap();
}

#[test]
fn the_explanation_shows_the_entry_that_matches_in_each_layer() {
    let mut c = config();
    c.set_tagged(Layer::Project, &["mobile"], "gfx.shadows", 2_i64.into())
        .unwrap();
    c.set_tagged(Layer::User, &["desktop"], "gfx.shadows", 8_i64.into())
        .unwrap();
    c.set_active_tags(&["mobile"]).unwrap();
    let chain = c.explain("gfx.shadows").unwrap();
    assert_eq!(
        chain,
        vec![(Some(Layer::Project), Value::Int(2)), (None, Value::Int(4))],
        "the desktop entry of the user layer does not match"
    );
}

#[test]
fn the_simulation_hash_follows_the_tags() {
    let mut c = config();
    c.set_tagged(Layer::Project, &["fast"], "sim.gravity", 20.0.into())
        .unwrap();
    let before = c.config_hash();
    c.set_active_tags(&["fast"]).unwrap();
    assert_ne!(c.config_hash(), before);
    c.set_active_tags(&[]).unwrap();
    assert_eq!(c.config_hash(), before);
}

type Seen = Arc<Mutex<Vec<(String, Value, Value)>>>;

fn watcher(seen: &Seen, label: &str) -> impl FnMut(&Value, &Value) + Send + 'static {
    let (seen, label) = (Arc::clone(seen), label.to_owned());
    move |old, new| {
        seen.lock()
            .unwrap()
            .push((label.clone(), old.clone(), new.clone()));
    }
}

fn seen() -> Seen {
    Arc::new(Mutex::new(Vec::new()))
}

#[test]
fn a_watcher_hears_the_old_and_the_new_value_when_the_effective_value_changes() {
    let mut c = config();
    let log = seen();
    c.watch("gfx.shadows", watcher(&log, "w")).unwrap();
    c.set(Layer::Project, "gfx.shadows", 6_i64.into()).unwrap();
    c.set(Layer::Project, "gfx.shadows", 6_i64.into()).unwrap();
    c.set(Layer::Project, "gfx.quality", "low".into()).unwrap();
    assert_eq!(
        *log.lock().unwrap(),
        [("w".to_owned(), Value::Int(4), Value::Int(6))]
    );
}

#[test]
fn a_change_hidden_by_a_higher_layer_is_not_heard() {
    let mut c = config();
    c.set(Layer::User, "gfx.shadows", 7_i64.into()).unwrap();
    let log = seen();
    c.watch("gfx.shadows", watcher(&log, "w")).unwrap();
    c.set(Layer::Project, "gfx.shadows", 2_i64.into()).unwrap();
    assert!(log.lock().unwrap().is_empty());
    c.unset(Layer::User, "gfx.shadows");
    assert_eq!(
        *log.lock().unwrap(),
        [("w".to_owned(), Value::Int(7), Value::Int(2))]
    );
}

#[test]
fn watchers_of_a_key_run_in_the_order_they_were_added_and_unwatch_stops_one() {
    let mut c = config();
    let log = seen();
    let first = c.watch("gfx.shadows", watcher(&log, "first")).unwrap();
    c.watch("gfx.shadows", watcher(&log, "second")).unwrap();
    c.watch("gfx.quality", watcher(&log, "quality")).unwrap();
    c.set(Layer::Project, "gfx.shadows", 1_i64.into()).unwrap();
    let labels: Vec<String> = log.lock().unwrap().iter().map(|e| e.0.clone()).collect();
    assert_eq!(labels, ["first", "second"]);
    assert!(c.unwatch(first));
    assert!(!c.unwatch(first), "already gone");
    c.set(Layer::Project, "gfx.shadows", 2_i64.into()).unwrap();
    let labels: Vec<String> = log.lock().unwrap().iter().map(|e| e.0.clone()).collect();
    assert_eq!(labels, ["first", "second", "second"]);
}

#[test]
fn watching_an_unknown_key_is_an_error() {
    let mut c = config();
    let message = c.watch("nope", |_, _| {}).unwrap_err().to_string();
    assert!(message.contains("CFG-0001"), "{message}");
}

#[test]
fn watchers_hear_tag_changes_commits_and_batches_but_not_rejected_batches() {
    let mut c = config();
    let log = seen();
    c.watch("gfx.shadows", watcher(&log, "shadows")).unwrap();
    c.watch("sim.gravity", watcher(&log, "gravity")).unwrap();
    c.set_tagged(Layer::Project, &["mobile"], "gfx.shadows", 1_i64.into())
        .unwrap();
    c.set_active_tags(&["mobile"]).unwrap();
    assert_eq!(log.lock().unwrap().len(), 1, "a tag change");
    c.request(Layer::Override, "sim.gravity", 1.6.into())
        .unwrap();
    assert_eq!(log.lock().unwrap().len(), 1, "requested, not applied yet");
    c.commit(Boundary::Tick);
    assert_eq!(log.lock().unwrap().len(), 2, "applied at the boundary");
    let mut good = BTreeMap::new();
    good.insert("gfx.shadows".to_owned(), Value::Int(3));
    good.insert("sim.gravity".to_owned(), Value::Float(2.0));
    c.load_entries(Layer::Override, good).unwrap();
    assert_eq!(log.lock().unwrap().len(), 4, "once per key of the batch");
    let mut bad = BTreeMap::new();
    bad.insert("gfx.shadows".to_owned(), Value::Int(5));
    bad.insert("gfx.quality".to_owned(), Value::Int(1));
    assert!(c.load_entries(Layer::Override, bad).is_err());
    assert_eq!(
        log.lock().unwrap().len(),
        4,
        "a rejected batch changes nothing and tells nobody"
    );
}

#[test]
fn a_config_with_watchers_can_still_move_between_threads() {
    fn needs_send<T: Send>(_: &T) {}
    let mut c = config();
    c.watch("gfx.shadows", |_, _| {}).unwrap();
    needs_send(&c);
    assert!(format!("{c:?}").contains("watchers"));
}

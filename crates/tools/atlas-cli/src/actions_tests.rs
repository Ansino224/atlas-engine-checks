//! Tests of the action cache: keys, records, validation and persistence.

use std::collections::BTreeMap;
use std::fs;

use atlas_history::Hash;
use proptest::prelude::*;

use crate::testutil::Scratch;
use crate::{decode_table, encode_table, ActionCache, Record};

fn inputs(items: &[(&str, &str)]) -> BTreeMap<String, Hash> {
    items
        .iter()
        .map(|(name, text)| ((*name).to_owned(), Hash::of(text.as_bytes())))
        .collect()
}

/// A view of the "current" files for lookups.
fn current<'a>(items: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<Hash> + 'a {
    move |name| {
        items
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, text)| Hash::of(text.as_bytes()))
    }
}

#[test]
fn a_key_depends_on_the_task_the_version_and_the_subject() {
    let base = ActionCache::key("atlas.check", 1, "a.atl");
    assert_eq!(base, ActionCache::key("atlas.check", 1, "a.atl"));
    assert_ne!(base, ActionCache::key("atlas.build", 1, "a.atl"));
    assert_ne!(base, ActionCache::key("atlas.check", 2, "a.atl"));
    assert_ne!(base, ActionCache::key("atlas.check", 1, "b.atl"));
    // Framing: moving a character between the task and the subject changes the key.
    assert_ne!(
        ActionCache::key("ab", 1, "c"),
        ActionCache::key("a", 1, "bc")
    );
}

#[test]
fn a_key_is_the_same_on_every_machine() {
    // Computed outside Rust: SHA-256 over the tag, the framed task, the version as 4 little-endian
    // bytes and the framed subject.
    assert_eq!(
        ActionCache::key("atlas.check", 1, "a.atl").to_string(),
        "2c26d7b59a4d0ef6079dd18171d281b3adda34c3600e25c70d41b38e2bbaca17"
    );
}

#[test]
fn a_recorded_output_comes_back_while_the_inputs_are_the_same() {
    let dir = Scratch::new();
    let mut cache = ActionCache::open(dir.path()).unwrap();
    let key = ActionCache::key("t", 1, "main.atl");
    let files = [("main.atl", "one"), ("base.atl", "two")];
    assert_eq!(cache.lookup(&key, &current(&files)), None);
    cache.record(key, &inputs(&files), b"the output").unwrap();
    assert_eq!(
        cache.lookup(&key, &current(&files)),
        Some(b"the output".to_vec())
    );
    assert_eq!(cache.len(), 1);
}

#[test]
fn a_changed_or_missing_input_is_a_miss() {
    let dir = Scratch::new();
    let mut cache = ActionCache::open(dir.path()).unwrap();
    let key = ActionCache::key("t", 1, "main.atl");
    cache
        .record(
            key,
            &inputs(&[("main.atl", "one"), ("base.atl", "two")]),
            b"out",
        )
        .unwrap();
    let changed = [("main.atl", "one"), ("base.atl", "TWO")];
    assert_eq!(cache.lookup(&key, &current(&changed)), None);
    let missing = [("main.atl", "one")];
    assert_eq!(cache.lookup(&key, &current(&missing)), None);
    let same = [("main.atl", "one"), ("base.atl", "two"), ("extra.atl", "x")];
    assert!(
        cache.lookup(&key, &current(&same)).is_some(),
        "other files do not matter"
    );
}

#[test]
fn recording_again_replaces_the_record() {
    let dir = Scratch::new();
    let mut cache = ActionCache::open(dir.path()).unwrap();
    let key = ActionCache::key("t", 1, "main.atl");
    cache
        .record(key, &inputs(&[("main.atl", "one")]), b"first")
        .unwrap();
    cache
        .record(key, &inputs(&[("main.atl", "two")]), b"second")
        .unwrap();
    assert_eq!(cache.len(), 1);
    assert_eq!(cache.lookup(&key, &current(&[("main.atl", "one")])), None);
    assert_eq!(
        cache.lookup(&key, &current(&[("main.atl", "two")])),
        Some(b"second".to_vec())
    );
}

#[test]
fn the_cache_survives_a_restart() {
    let dir = Scratch::new();
    let key = ActionCache::key("t", 1, "main.atl");
    let files = [("main.atl", "one")];
    {
        let mut cache = ActionCache::open(dir.path()).unwrap();
        cache.record(key, &inputs(&files), b"kept").unwrap();
        cache.save().unwrap();
    }
    let cache = ActionCache::open(dir.path()).unwrap();
    assert_eq!(cache.len(), 1);
    assert_eq!(cache.lookup(&key, &current(&files)), Some(b"kept".to_vec()));
    assert!(cache.damage().is_none());
}

#[test]
fn an_unsaved_record_is_lost_and_nothing_else_is() {
    let dir = Scratch::new();
    let key = ActionCache::key("t", 1, "main.atl");
    {
        let mut cache = ActionCache::open(dir.path()).unwrap();
        cache
            .record(key, &inputs(&[("main.atl", "one")]), b"x")
            .unwrap();
    }
    assert_eq!(ActionCache::open(dir.path()).unwrap().len(), 0);
}

#[test]
fn a_tampered_object_is_a_miss_not_a_wrong_answer() {
    let dir = Scratch::new();
    let mut cache = ActionCache::open(dir.path()).unwrap();
    let key = ActionCache::key("t", 1, "main.atl");
    let files = [("main.atl", "one")];
    let output = cache.record(key, &inputs(&files), b"genuine").unwrap();
    let hex = output.to_string();
    let object = dir.path().join("objects").join(&hex[..2]).join(&hex[2..]);
    fs::write(&object, b"forged!").unwrap();
    assert_eq!(cache.lookup(&key, &current(&files)), None);
    fs::remove_file(&object).unwrap();
    assert_eq!(
        cache.lookup(&key, &current(&files)),
        None,
        "a missing object is a miss too"
    );
}

#[test]
fn recording_a_damaged_output_again_repairs_it() {
    let dir = Scratch::new();
    let key = ActionCache::key("t", 1, "main.atl");
    let files = [("main.atl", "one")];
    let mut cache = ActionCache::open(dir.path()).unwrap();
    let output = cache.record(key, &inputs(&files), b"genuine").unwrap();
    let hex = output.to_string();
    let object = dir.path().join("objects").join(&hex[..2]).join(&hex[2..]);
    fs::write(&object, b"forged!").unwrap();
    cache.record(key, &inputs(&files), b"genuine").unwrap();
    assert_eq!(
        cache.lookup(&key, &current(&files)).as_deref(),
        Some(&b"genuine"[..])
    );
}

#[test]
fn a_damaged_table_is_ignored_and_reported() {
    let dir = Scratch::new();
    dir.write("actions.txt", "this is not a table\n");
    let cache = ActionCache::open(dir.path()).unwrap();
    assert_eq!(cache.len(), 0);
    let note = cache.damage().unwrap();
    assert!(note.contains("ATL-CLI-0003"), "{note}");
}

#[test]
fn a_table_with_one_bad_line_is_dropped_whole() {
    let key = ActionCache::key("t", 1, "a");
    let mut records = BTreeMap::new();
    records.insert(
        key,
        Record {
            inputs: inputs(&[("a.atl", "x")]),
            output: Hash::of(b"o"),
        },
    );
    let mut text = encode_table(&records);
    text.push_str("garbage line\n");
    assert_eq!(
        decode_table(&text).unwrap_err().code().to_string(),
        "ATL-CLI-0003"
    );
}

fn record_strategy() -> impl Strategy<Value = BTreeMap<Hash, Record>> {
    prop::collection::btree_map(
        any::<[u8; 32]>().prop_map(Hash::from_bytes),
        (
            prop::collection::btree_map(
                "[a-z][a-z0-9 /._-]{0,12}",
                any::<[u8; 32]>().prop_map(Hash::from_bytes),
                0..4,
            ),
            any::<[u8; 32]>().prop_map(Hash::from_bytes),
        )
            .prop_map(|(inputs, output)| Record { inputs, output }),
        0..6,
    )
}

proptest! {
    /// The table text reads back as the same records, and writing is canonical.
    #[test]
    fn the_table_round_trips(records in record_strategy()) {
        let text = encode_table(&records);
        let again = decode_table(&text).unwrap();
        prop_assert_eq!(&again, &records);
        prop_assert_eq!(encode_table(&again), text);
    }
}

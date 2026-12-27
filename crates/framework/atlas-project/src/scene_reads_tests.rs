//! The read commands at their edges (`since`, `limit`, children) and the bookkeeping of what
//! changed and what was removed in each revision.

use atlas_reflect::Value;

use crate::scene::trim_removed;
use crate::scene_rig::{code, text, Rig};

fn ids_of(value: &Value, list: &str) -> Vec<String> {
    match value.field(list) {
        Some(Value::List(items)) => items
            .iter()
            .map(|item| match item {
                Value::Str(id) => id.clone(),
                other => match other.field("id") {
                    Some(Value::Str(id)) => id.clone(),
                    _ => panic!("no id in {other:?}"),
                },
            })
            .collect(),
        other => panic!("no {list}: {other:?}"),
    }
}

fn since(n: i64) -> (&'static str, Value) {
    ("since", Value::Int(n))
}

#[test]
fn get_returns_the_fields_without_id_and_name_and_the_children() {
    let mut rig = Rig::new();
    let got = rig.run("scene.get", &[("id", text("ent_floor1"))]).unwrap();
    assert_eq!(
        got.value.field("fields"),
        Some(&Value::Struct(vec![("hp".into(), Value::UInt(10))]))
    );
    assert_eq!(ids_of(&got.value, "children"), ["ent_light"]);
    let leaf = rig.run("scene.get", &[("id", text("ent_light"))]).unwrap();
    assert!(
        ids_of(&leaf.value, "children").is_empty(),
        "the child has no children"
    );
    assert_eq!(leaf.value.field("fields"), Some(&Value::Struct(vec![])));
}

#[test]
fn get_since_is_exclusive_of_the_revision_of_the_change() {
    let mut rig = Rig::new();
    rig.run(
        "scene.entity.rename",
        &[("id", text("ent_floor1")), ("name", text("Ground"))],
    )
    .unwrap();
    let revision = i64::try_from(rig.revision()).unwrap();
    let changed = |rig: &mut Rig, s: i64| {
        let (k, v) = since(s);
        let got = rig
            .run("scene.get", &[("id", text("ent_floor1")), (k, v)])
            .unwrap();
        got.value.field("changed").cloned()
    };
    assert_eq!(changed(&mut rig, revision - 1), Some(Value::Bool(true)));
    assert_eq!(changed(&mut rig, revision), Some(Value::Bool(false)));
    assert_eq!(changed(&mut rig, revision + 1), Some(Value::Bool(false)));
    let untouched = rig
        .run("scene.get", &[("id", text("ent_light")), since(0)])
        .unwrap();
    assert_eq!(untouched.value.field("changed"), Some(&Value::Bool(false)));
    assert_eq!(
        untouched.value.field("entity_revision"),
        Some(&Value::Int(0))
    );
}

#[test]
fn find_limits_pages_and_since() {
    let mut rig = Rig::new();
    let page = rig.run("scene.find", &[("limit", Value::Int(1))]).unwrap();
    assert_eq!(page.value.field("count"), Some(&Value::Int(2)));
    assert_eq!(page.value.field("truncated"), Some(&Value::Bool(true)));
    assert_eq!(ids_of(&page.value, "entities"), ["ent_floor1"]);
    let whole = rig.run("scene.find", &[("limit", Value::Int(2))]).unwrap();
    assert_eq!(whole.value.field("truncated"), Some(&Value::Bool(false)));
    assert_eq!(ids_of(&whole.value, "entities").len(), 2);
    assert_eq!(
        code(&rig.run("scene.find", &[("limit", Value::Int(1000))])),
        "ok"
    );
    assert_eq!(
        code(&rig.run("scene.find", &[("limit", Value::Int(1001))])),
        "ATL-PROJECT-0014"
    );
    assert_eq!(
        code(&rig.run("scene.find", &[("limit", Value::Int(0))])),
        "ATL-PROJECT-0014"
    );
    assert_eq!(
        code(&rig.run("scene.find", &[("limit", Value::Int(-1))])),
        "ATL-PROJECT-0014"
    );
    assert_eq!(
        code(&rig.run("scene.find", &[since(-1)])),
        "ATL-PROJECT-0014"
    );
    // `since` also comes as an unsigned number.
    let found = rig.run("scene.find", &[("since", Value::UInt(0))]).unwrap();
    assert!(ids_of(&found.value, "entities").is_empty());
    rig.run(
        "scene.entity.rename",
        &[("id", text("ent_floor1")), ("name", text("Ground"))],
    )
    .unwrap();
    let found = rig.run("scene.find", &[("since", Value::UInt(0))]).unwrap();
    assert_eq!(ids_of(&found.value, "entities"), ["ent_floor1"]);
}

#[test]
fn removed_entities_are_listed_until_they_come_back() {
    let mut rig = Rig::new();
    let done = rig
        .run("scene.entity.delete", &[("id", text("ent_light"))])
        .unwrap();
    let revision = i64::try_from(rig.revision()).unwrap();
    let removed = |rig: &mut Rig, s: i64| {
        let (k, v) = since(s);
        ids_of(&rig.run("scene.find", &[(k, v)]).unwrap().value, "removed")
    };
    assert_eq!(removed(&mut rig, revision - 1), ["ent_light"]);
    assert!(
        removed(&mut rig, revision).is_empty(),
        "removed in this revision, not after it"
    );
    // Undoing the delete brings it back: no longer removed, and it counts as changed.
    rig.undo(&rig.ana.clone(), done.undo.as_deref().unwrap())
        .unwrap();
    assert!(removed(&mut rig, 0).is_empty());
    let (k, v) = since(revision);
    let found = rig.run("scene.find", &[(k, v)]).unwrap();
    assert_eq!(ids_of(&found.value, "entities"), ["ent_light"]);
}

#[test]
fn the_memory_of_removed_entities_keeps_the_newest() {
    let entry = |n: u64| (format!("ent_{n:05}"), n);
    let mut removed: Vec<(String, u64)> = (1..=5).map(entry).collect();
    trim_removed(&mut removed, 3);
    assert_eq!(removed, vec![entry(3), entry(4), entry(5)]);
    trim_removed(&mut removed, 3);
    assert_eq!(removed.len(), 3, "at the limit nothing is dropped");
    trim_removed(&mut removed, 10);
    assert_eq!(removed.len(), 3);
}

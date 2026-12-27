//! Tests of the `locked` and `open` marks and of sealed prefabs.

use atlas_format::{parse, Limits};
use atlas_reflect::Value;
use proptest::prelude::*;

use crate::flatten_tests::{error, field, id, nested, over, read, run, scene_with, DOOR};
use crate::{
    flatten, Flat, FlattenLimits, Instance, MarkKind, Override, OverrideOp, PathMark, Prefab,
    PrefabLibrary,
};

/// A door whose `hp` is locked.
const GUARDED: &str = r#"{
  entities: [
    { id: "ent_frame", hp: 10, name: "frame", stats: { armor: 1, weight: 5 } },
    { id: "ent_leaf1", hp: 4 },
  ],
  marks: [ { entity: "ent_frame", path: "hp", mark: "locked" } ],
}"#;

fn mark_door(sealed: bool, marks: &str) -> String {
    format!(
        r#"{{
  sealed: {sealed},
  entities: [
    {{ id: "ent_frame", hp: 10, name: "frame", stats: {{ armor: 1, weight: 5 }} }},
    {{ id: "ent_leaf1", hp: 4 }},
  ],
  marks: [ {marks} ],
}}"#
    )
}

fn mark(entity: &str, path: &str, kind: &str) -> String {
    if path.is_empty() {
        format!("{{ entity: \"{entity}\", mark: \"{kind}\" }}")
    } else {
        format!("{{ entity: \"{entity}\", path: \"{path}\", mark: \"{kind}\" }}")
    }
}

fn with_override(door: &str, overrides: &[String]) -> Result<Flat, String> {
    run(&scene_with(overrides), &[("door", door)]).map_err(|e| e.to_string())
}

fn refused(door: &str, overrides: &[String]) -> String {
    let message = with_override(door, overrides).unwrap_err();
    assert!(message.contains("ATL-SCENE-0007"), "{message}");
    message
}

#[test]
fn marks_and_sealed_are_read() {
    let prefab = read(&mark_door(
        true,
        &format!(
            "{}, {}, {}",
            mark("ent_frame", "stats.armor", "locked"),
            mark("ent_leaf1", "", "open"),
            mark("ins_door9/ent_frame", "parts[p1]", "open"),
        ),
    ));
    assert!(prefab.sealed);
    assert_eq!(
        prefab.marks[0],
        PathMark {
            entity: vec![id("ent_frame")],
            path: vec!["stats".to_owned(), "armor".to_owned()],
            kind: MarkKind::Locked,
        }
    );
    assert_eq!(prefab.marks[1].path, Vec::<String>::new());
    assert_eq!(prefab.marks[1].kind, MarkKind::Open);
    assert_eq!(
        prefab.marks[2].entity,
        vec![id("ins_door9"), id("ent_frame")]
    );
    assert!(!read(DOOR).sealed);
}

#[test]
fn bad_marks_are_refused_where_they_are_written() {
    let cases = [
        (
            r#"{ marks: [ { entity: "ent_frame", mark: "frozen" } ] }"#,
            "frozen",
        ),
        (r#"{ marks: [ { mark: "locked" } ] }"#, "entity"),
        (r#"{ marks: [ { entity: "ent_frame" } ] }"#, "mark"),
        (
            r#"{ marks: [ { entity: "ent_frame", mark: "locked", extra: 1 } ] }"#,
            "extra",
        ),
        (
            r#"{ marks: [ { entity: "ent_frame", path: "a..b", mark: "locked" } ] }"#,
            "path",
        ),
        (
            r#"{ marks: [ { entity: "ent_frame", path: "hp", mark: "locked" }, { entity: "ent_frame", path: "hp", mark: "open" } ] }"#,
            "marks[1]",
        ),
        (r"{ sealed: 1 }", "sealed"),
        (r"{ marks: 1 }", "marks"),
    ];
    for (body, expected) in cases {
        let text = format!("//! atlas prefab 1\n{body}\n");
        let document = parse("p.atl", &text, &Limits::default()).unwrap();
        let message = Prefab::from_value("p.atl", &document.value)
            .unwrap_err()
            .to_string();
        assert!(message.contains("ATL-SCENE-0002"), "{body}: {message}");
        assert!(message.contains(expected), "{body}: {message}");
    }
}

#[test]
fn a_prefab_with_no_marks_is_open() {
    assert!(with_override(DOOR, &[over("ent_frame", "set", "hp", "3")]).is_ok());
}

#[test]
fn an_override_of_a_locked_path_is_refused_and_says_who_and_why() {
    let message = refused(GUARDED, &[over("ent_frame", "set", "hp", "3")]);
    assert!(message.contains("ins_door1"), "{message}");
    assert!(message.contains("ent_frame"), "{message}");
    assert!(message.contains("hp"), "{message}");
    assert!(message.contains("door"), "{message}");
    assert!(message.contains("locked"), "{message}");
}

#[test]
fn a_lock_stops_set_replace_and_unset() {
    for op in ["set", "replace"] {
        refused(GUARDED, &[over("ent_frame", op, "hp", "3")]);
    }
    refused(GUARDED, &[over("ent_frame", "unset", "hp", "")]);
}

#[test]
fn an_override_that_a_later_unset_would_cancel_is_still_refused() {
    refused(
        GUARDED,
        &[
            over("ent_frame", "set", "hp", "3"),
            over("ent_frame", "unset", "hp", ""),
        ],
    );
}

#[test]
fn a_lock_covers_what_is_below_the_path() {
    let door = mark_door(false, &mark("ent_frame", "stats", "locked"));
    refused(&door, &[over("ent_frame", "set", "stats.armor", "9")]);
    refused(&door, &[over("ent_frame", "set", "stats", "{ armor: 9 }")]);
    // Another field and another entity are free.
    assert!(with_override(&door, &[over("ent_frame", "set", "hp", "3")]).is_ok());
    assert!(with_override(&door, &[over("ent_leaf1", "set", "hp", "3")]).is_ok());
}

#[test]
fn a_lock_on_one_path_leaves_its_siblings_open() {
    let door = mark_door(false, &mark("ent_frame", "stats.armor", "locked"));
    refused(&door, &[over("ent_frame", "set", "stats.armor", "9")]);
    let flat = with_override(&door, &[over("ent_frame", "set", "stats.weight", "9")]).unwrap();
    let stats = field(&flat, &nested(&["ins_door1"], "ent_frame"), "stats").unwrap();
    assert_eq!(stats.field("weight"), Some(&Value::UInt(9)));
}

#[test]
fn an_override_that_covers_a_locked_path_is_refused() {
    let door = mark_door(false, &mark("ent_frame", "stats.armor", "locked"));
    for op in ["set", "replace"] {
        refused(&door, &[over("ent_frame", op, "stats", "{ weight: 1 }")]);
    }
    let whole = mark_door(false, &mark("ent_frame", "hp", "locked"));
    // The entity itself cannot be removed while something in it is locked.
    refused(&whole, &[over("ent_frame", "remove", "", "")]);
}

#[test]
fn an_open_mark_inside_a_locked_path_is_a_hole() {
    let door = mark_door(
        false,
        &format!(
            "{}, {}",
            mark("ent_frame", "stats", "locked"),
            mark("ent_frame", "stats.armor", "open")
        ),
    );
    assert!(with_override(&door, &[over("ent_frame", "set", "stats.armor", "9")]).is_ok());
    refused(&door, &[over("ent_frame", "set", "stats.weight", "9")]);
    refused(&door, &[over("ent_frame", "set", "stats", "{ armor: 9 }")]);
}

#[test]
fn the_most_specific_mark_wins_whatever_the_file_order() {
    let a = mark("ent_frame", "stats", "locked");
    let b = mark("ent_frame", "stats.armor", "open");
    for marks in [format!("{a}, {b}"), format!("{b}, {a}")] {
        let door = mark_door(false, &marks);
        assert!(with_override(&door, &[over("ent_frame", "set", "stats.armor", "9")]).is_ok());
        refused(&door, &[over("ent_frame", "set", "stats.weight", "9")]);
    }
}

#[test]
fn a_sealed_prefab_locks_everything_that_is_not_opened() {
    let door = mark_door(
        true,
        &format!(
            "{}, {}",
            mark("ent_leaf1", "", "open"),
            mark("ent_frame", "name", "open")
        ),
    );
    refused(&door, &[over("ent_frame", "set", "hp", "3")]);
    refused(&door, &[over("ent_frame", "remove", "", "")]);
    assert!(with_override(&door, &[over("ent_frame", "set", "name", "\"gate\"")]).is_ok());
    assert!(with_override(&door, &[over("ent_leaf1", "set", "hp", "3")]).is_ok());
    assert!(with_override(&door, &[over("ent_leaf1", "remove", "", "")]).is_ok());
    let message = refused(&door, &[over("ent_frame", "set", "hp", "3")]);
    assert!(message.contains("sealed"), "{message}");
}

#[test]
fn a_sealed_prefab_still_flattens_without_overrides() {
    let door = mark_door(true, "");
    assert_eq!(with_override(&door, &[]).unwrap().entities.len(), 2);
}

#[test]
fn removing_an_entity_needs_it_to_be_open_and_free_of_locks() {
    let open_entity = mark_door(
        true,
        &format!(
            "{}, {}",
            mark("ent_frame", "", "open"),
            mark("ent_frame", "hp", "locked")
        ),
    );
    refused(&open_entity, &[over("ent_frame", "remove", "", "")]);
    let plain = mark_door(false, &mark("ent_leaf1", "hp", "locked"));
    assert!(with_override(&plain, &[over("ent_frame", "remove", "", "")]).is_ok());
    refused(&plain, &[over("ent_leaf1", "remove", "", "")]);
}

#[test]
fn a_lock_of_an_inner_prefab_holds_for_every_instancing_level() {
    let gate = r#"{ instances: [ { id: "ins_door9", prefab: "door" } ] }"#;
    // From the prefab that instances the door.
    let inner = r#"{ instances: [ { id: "ins_door9", prefab: "door", overrides: [
      { target: "ent_frame", op: "set", path: "hp", value: 1 } ] } ] }"#;
    let message = error(inner, &[("door", GUARDED)]);
    assert!(message.contains("ATL-SCENE-0007"), "{message}");
    // From the scene, through two levels.
    let scene = r#"{ instances: [ { id: "ins_gate1", prefab: "gate", overrides: [
      { target: "ins_door9/ent_frame", op: "set", path: "hp", value: 1 } ] } ] }"#;
    let message = error(scene, &[("door", GUARDED), ("gate", gate)]);
    assert!(message.contains("ATL-SCENE-0007"), "{message}");
    assert!(message.contains("ins_gate1"), "{message}");
    assert!(message.contains("ins_door9/ent_frame"), "{message}");
}

#[test]
fn an_outer_prefab_cannot_open_what_an_inner_one_locked() {
    let gate = r#"{
      instances: [ { id: "ins_door9", prefab: "door" } ],
      marks: [ { entity: "ins_door9/ent_frame", path: "hp", mark: "open" } ],
    }"#;
    let scene = r#"{ instances: [ { id: "ins_gate1", prefab: "gate", overrides: [
      { target: "ins_door9/ent_frame", op: "set", path: "hp", value: 1 } ] } ] }"#;
    let message = error(scene, &[("door", GUARDED), ("gate", gate)]);
    assert!(message.contains("ATL-SCENE-0007"), "{message}");
}

#[test]
fn an_outer_prefab_can_lock_what_an_inner_one_left_open() {
    let gate = r#"{
      instances: [ { id: "ins_door9", prefab: "door" } ],
      marks: [ { entity: "ins_door9/ent_frame", path: "name", mark: "locked" } ],
    }"#;
    let scene = |path: &str| {
        format!(
            r#"{{ instances: [ {{ id: "ins_gate1", prefab: "gate", overrides: [
      {{ target: "ins_door9/ent_frame", op: "set", path: "{path}", value: 1 }} ] }} ] }}"#
        )
    };
    let items = [("door", DOOR), ("gate", gate)];
    assert!(run(&scene("hp"), &items).is_ok());
    let message = error(&scene("name"), &items);
    assert!(message.contains("ATL-SCENE-0007"), "{message}");
    assert!(message.contains("gate"), "{message}");
}

#[test]
fn a_prefab_may_override_what_it_locks_for_others() {
    // Its own instances are written by its author; the marks guard its users.
    let gate = r#"{
      instances: [ { id: "ins_door9", prefab: "door", overrides: [
        { target: "ent_frame", op: "set", path: "name", value: "own" } ] } ],
      marks: [ { entity: "ins_door9/ent_frame", path: "name", mark: "locked" } ],
    }"#;
    let scene = r#"{ instances: [ { id: "ins_gate1", prefab: "gate" } ] }"#;
    let flat = run(scene, &[("door", DOOR), ("gate", gate)]).unwrap();
    let frame = nested(&["ins_gate1", "ins_door9"], "ent_frame");
    assert_eq!(
        field(&flat, &frame, "name"),
        Some(&Value::Str("own".to_owned()))
    );
}

#[test]
fn a_mark_that_names_nothing_is_refused_with_the_prefab() {
    for entity in [
        "ent_gone1",
        "ins_door9",
        "ins_door9/ent_gone1",
        "ins_none9/ent_frame",
    ] {
        let gate = format!(
            r#"{{
          instances: [ {{ id: "ins_door9", prefab: "door" }} ],
          marks: [ {{ entity: "{entity}", mark: "locked" }} ],
        }}"#
        );
        let scene = r#"{ instances: [ { id: "ins_gate1", prefab: "gate" } ] }"#;
        let message = error(scene, &[("door", DOOR), ("gate", &gate)]);
        assert!(message.contains("ATL-SCENE-0010"), "{entity}: {message}");
        assert!(message.contains(entity), "{entity}: {message}");
        assert!(message.contains("gate"), "{entity}: {message}");
    }
}

#[test]
fn a_mark_on_an_entity_an_inner_override_removed_is_refused() {
    let gate = r#"{
      instances: [ { id: "ins_door9", prefab: "door", overrides: [
        { target: "ent_leaf1", op: "remove" } ] } ],
      marks: [ { entity: "ins_door9/ent_leaf1", mark: "locked" } ],
    }"#;
    let scene = r#"{ instances: [ { id: "ins_gate1", prefab: "gate" } ] }"#;
    let message = error(scene, &[("door", DOOR), ("gate", gate)]);
    assert!(message.contains("ATL-SCENE-0010"), "{message}");
}

#[test]
fn the_documents_own_marks_are_checked_too() {
    let scene = r#"{ entities: [ { id: "ent_floor" } ], marks: [ { entity: "ent_wall1", mark: "locked" } ] }"#;
    let message = error(scene, &[]);
    assert!(message.contains("ATL-SCENE-0010"), "{message}");
    assert!(message.contains("(document)"), "{message}");
}

#[test]
fn the_error_of_a_lock_comes_before_changes_are_made() {
    // The second override is refused, so the first one must not have been applied anywhere:
    // flattening is all or nothing.
    let result = with_override(
        GUARDED,
        &[
            over("ent_leaf1", "set", "hp", "3"),
            over("ent_frame", "set", "hp", "3"),
        ],
    );
    assert!(result.is_err());
}

// ---- properties ----

const PATHS: [&str; 5] = ["hp", "name", "stats", "stats.armor", "stats.weight"];

/// The marks that can be put on the entity, each path once.
pub(crate) fn marks_strategy() -> impl Strategy<Value = Vec<Option<bool>>> {
    proptest::collection::vec(proptest::option::of(any::<bool>()), PATHS.len())
}

fn under(path: &str, prefix: &str) -> bool {
    path == prefix
        || path
            .strip_prefix(prefix)
            .is_some_and(|r| r.starts_with('.'))
}

/// The verdict by the rule written in the module document, from the path strings alone: the most
/// specific mark above the path decides (the default is open, or locked in a sealed prefab), and
/// an override is also refused when it covers a locked path.
fn oracle_locked(sealed: bool, marks: &[Option<bool>], path: &str) -> bool {
    let mut best: Option<(usize, bool)> = None;
    for (mark, mark_path) in marks.iter().zip(PATHS) {
        if let Some(locked) = mark {
            if under(path, mark_path) && best.is_none_or(|(len, _)| mark_path.len() > len) {
                best = Some((mark_path.len(), *locked));
            }
        }
    }
    let effective = best.map_or(sealed, |(_, locked)| locked);
    let covers_lock = marks.iter().zip(PATHS).any(|(mark, mark_path)| {
        *mark == Some(true) && under(mark_path, path) && mark_path != path
    });
    effective || covers_lock
}

pub(crate) fn marked_prefab(sealed: bool, marks: &[Option<bool>]) -> Prefab {
    let mut prefab = read(
        r#"{ entities: [ { id: "ent_frame", hp: 10, name: "frame", stats: { armor: 1, weight: 5 } } ] }"#,
    );
    prefab.sealed = sealed;
    for (mark, path) in marks.iter().zip(PATHS) {
        if let Some(locked) = mark {
            prefab.marks.push(PathMark {
                entity: vec![id("ent_frame")],
                path: path.split('.').map(str::to_owned).collect(),
                kind: if *locked {
                    MarkKind::Locked
                } else {
                    MarkKind::Open
                },
            });
        }
    }
    prefab
}

fn scene_overriding(instances: &[(&str, &str)]) -> Prefab {
    Prefab {
        instances: instances
            .iter()
            .map(|(name, path)| Instance {
                id: id(name),
                prefab: "door".to_owned(),
                overrides: vec![Override {
                    target: vec![id("ent_frame")],
                    path: path.split('.').map(str::to_owned).collect(),
                    op: OverrideOp::Set(Value::UInt(7)),
                }],
            })
            .collect(),
        ..Prefab::default()
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn a_locked_path_is_refused_and_an_open_path_wins(
        sealed in any::<bool>(),
        marks in marks_strategy(),
        which in 0..PATHS.len(),
    ) {
        let mut library = PrefabLibrary::new();
        library.insert("door", marked_prefab(sealed, &marks));
        let path = PATHS[which];
        let result = flatten(
            &scene_overriding(&[("ins_item0", path)]),
            &library,
            &FlattenLimits::default(),
        );
        if oracle_locked(sealed, &marks, path) {
            let message = result.unwrap_err().to_string();
            prop_assert!(message.contains("ATL-SCENE-0007"), "{}", message);
        } else {
            let flat = result.unwrap();
            let frame = nested(&["ins_item0"], "ent_frame");
            let mut value = field(&flat, &frame, path.split('.').next().unwrap()).unwrap();
            for segment in path.split('.').skip(1) {
                value = value.field(segment).unwrap();
            }
            prop_assert_eq!(value, &Value::UInt(7));
        }
    }

    #[test]
    fn the_order_of_instances_does_not_change_whether_a_lock_holds(
        sealed in any::<bool>(),
        marks in marks_strategy(),
        picks in proptest::collection::vec(0..PATHS.len(), 2..5),
        rotate in 0usize..5,
    ) {
        let mut library = PrefabLibrary::new();
        library.insert("door", marked_prefab(sealed, &marks));
        let names = ["ins_item0", "ins_item1", "ins_item2", "ins_item3", "ins_item4"];
        let items: Vec<(&str, &str)> = picks.iter().enumerate().map(|(i, p)| (names[i], PATHS[*p])).collect();
        let mut turned = items.clone();
        let by = rotate % turned.len();
        turned.rotate_left(by);
        let run = |list: &[(&str, &str)]| flatten(&scene_overriding(list), &library, &FlattenLimits::default());
        let (a, b) = (run(&items), run(&turned));
        let expected_refused = items.iter().any(|(_, p)| oracle_locked(sealed, &marks, p));
        prop_assert_eq!(a.is_err(), expected_refused);
        prop_assert_eq!(b.is_err(), expected_refused);
    }
}

#[test]
fn removing_an_instance_is_refused_when_any_entity_inside_it_is_locked() {
    // The first entity of the door is free, the second one is locked.
    let door = mark_door(false, &mark("ent_leaf1", "hp", "locked"));
    let gate = r#"{ instances: [ { id: "ins_door9", prefab: "door" } ] }"#;
    let scene = r#"{ instances: [ { id: "ins_gate1", prefab: "gate", overrides: [
      { target: "ins_door9", op: "remove" } ] } ] }"#;
    let message = error(scene, &[("door", &door), ("gate", gate)]);
    assert!(message.contains("ATL-SCENE-0007"), "{message}");
    // With nothing locked inside, the same removal is fine.
    assert!(run(scene, &[("door", DOOR), ("gate", gate)]).is_ok());
}

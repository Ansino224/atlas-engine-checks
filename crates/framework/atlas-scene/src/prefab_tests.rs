//! Tests of reading prefab documents.

use atlas_format::{parse, Limits, StableId};
use atlas_reflect::Value;

use crate::{Instance, Override, OverrideOp, Prefab};

fn read(body: &str) -> atlas_core::Result<Prefab> {
    let text = format!("//! atlas prefab 1\n{body}\n");
    let document = parse("door.prefab.atl", &text, &Limits::default())?;
    Prefab::from_value("door.prefab.atl", &document.value)
}

fn id(text: &str) -> StableId {
    StableId::parse(text).unwrap()
}

fn error(body: &str) -> String {
    read(body).unwrap_err().to_string()
}

#[test]
fn entities_and_instances_are_read_in_file_order() {
    let prefab = read(
        r#"{
  entities: [
    { id: "ent_frame", hp: 10, tags: ["a"] },
    { id: "ent_leaf1", name: "leaf" },
  ],
  instances: [
    { id: "ins_door1", prefab: "door" },
    { id: "ins_door2", prefab: "door", overrides: [] },
  ],
}"#,
    )
    .unwrap();
    assert_eq!(prefab.entities.len(), 2);
    assert_eq!(prefab.entities[0].id, id("ent_frame"));
    assert_eq!(
        prefab.entities[0].fields,
        vec![
            ("hp".to_owned(), Value::UInt(10)),
            (
                "tags".to_owned(),
                Value::List(vec![Value::Str("a".to_owned())])
            ),
        ]
    );
    assert_eq!(prefab.entities[1].id, id("ent_leaf1"));
    assert_eq!(prefab.instances[0].id, id("ins_door1"));
    assert_eq!(prefab.instances[1].prefab, "door");
}

#[test]
fn an_empty_document_is_an_empty_prefab() {
    assert_eq!(read("{}").unwrap(), Prefab::default());
}

#[test]
fn the_four_override_operations_are_read() {
    let prefab = read(
        r#"{
  instances: [
    { id: "ins_door1", prefab: "door", overrides: [
      { target: "ent_frame", op: "set", path: "stats.hp", value: 5 },
      { target: "ent_frame", op: "replace", path: "tags", value: ["b"] },
      { target: "ins_lamp1/ent_bulb1", op: "unset", path: "power" },
      { target: "ent_leaf1", op: "remove" },
    ] },
  ],
}"#,
    )
    .unwrap();
    let Instance { overrides, .. } = &prefab.instances[0];
    assert_eq!(
        overrides[0],
        Override {
            target: vec![id("ent_frame")],
            path: vec!["stats".to_owned(), "hp".to_owned()],
            op: OverrideOp::Set(Value::UInt(5)),
        }
    );
    assert_eq!(
        overrides[1].op,
        OverrideOp::Replace(Value::List(vec![Value::Str("b".to_owned())]))
    );
    assert_eq!(overrides[2].target, vec![id("ins_lamp1"), id("ent_bulb1")]);
    assert_eq!(overrides[2].op, OverrideOp::Unset);
    assert_eq!(overrides[3].op, OverrideOp::Remove);
    assert!(overrides[3].path.is_empty());
}

#[test]
fn a_keyed_segment_stays_in_the_path() {
    let prefab = read(
        r#"{ instances: [ { id: "ins_door1", prefab: "door", overrides: [
  { target: "ent_frame", op: "set", path: "parts[p1].power", value: 9 },
] } ] }"#,
    )
    .unwrap();
    assert_eq!(
        prefab.instances[0].overrides[0].path,
        vec!["parts[p1]".to_owned(), "power".to_owned()]
    );
}

#[test]
fn what_is_wrong_is_named_with_its_place() {
    let cases = [
        ("{ entitys: [] }", "entitys"),
        ("{ entities: 3 }", "entities"),
        ("{ entities: [ 3 ] }", "entities[0]"),
        (r"{ entities: [ { hp: 1 } ] }", "entities[0]"),
        (r#"{ entities: [ { id: "sun" } ] }"#, "sun"),
        (r"{ entities: [ { id: 7 } ] }", "entities[0]"),
        (r#"{ instances: [ { id: "ins_a0001" } ] }"#, "instances[0]"),
        (
            r#"{ instances: [ { id: "ins_a0001", prefab: "p", size: 1 } ] }"#,
            "size",
        ),
        (
            r#"{ instances: [ { id: "ins_a0001", prefab: "p", overrides: [ { op: "remove" } ] } ] }"#,
            "instances[0].overrides[0]",
        ),
        (
            r#"{ instances: [ { id: "ins_a0001", prefab: "p", overrides: [ { target: "ent_aaaaa", op: "nudge" } ] } ] }"#,
            "nudge",
        ),
        (
            r#"{ instances: [ { id: "ins_a0001", prefab: "p", overrides: [ { target: "ent_aaaaa", op: "set", path: "x" } ] } ] }"#,
            "value",
        ),
        (
            r#"{ instances: [ { id: "ins_a0001", prefab: "p", overrides: [ { target: "ent_aaaaa", op: "unset", path: "x", value: 1 } ] } ] }"#,
            "value",
        ),
        (
            r#"{ instances: [ { id: "ins_a0001", prefab: "p", overrides: [ { target: "ent_aaaaa", op: "set", value: 1 } ] } ] }"#,
            "path",
        ),
        (
            r#"{ instances: [ { id: "ins_a0001", prefab: "p", overrides: [ { target: "ent_aaaaa", op: "remove", path: "x" } ] } ] }"#,
            "path",
        ),
        (
            r#"{ instances: [ { id: "ins_a0001", prefab: "p", overrides: [ { target: "a//b", op: "remove" } ] } ] }"#,
            "target",
        ),
        (
            r#"{ instances: [ { id: "ins_a0001", prefab: "p", overrides: [ { target: "ent_aaaaa", op: "set", path: "a..b", value: 1 } ] } ] }"#,
            "path",
        ),
    ];
    for (body, expected) in cases {
        let message = error(body);
        assert!(message.contains("ATL-SCENE-0002"), "{body}: {message}");
        assert!(message.contains(expected), "{body}: {message}");
    }
}

#[test]
fn a_repeated_identifier_is_refused_by_the_format_check() {
    let message = error(
        r#"{ entities: [ { id: "ent_frame" } ], instances: [ { id: "ent_frame", prefab: "p" } ] }"#,
    );
    assert!(message.contains("ATL-FORMAT-0019"), "{message}");
}

#[test]
fn a_value_that_is_not_a_struct_is_refused() {
    let text = Value::List(vec![]);
    let message = Prefab::from_value("x.atl", &text).unwrap_err().to_string();
    assert!(message.contains("ATL-SCENE-0002"), "{message}");
}

// ---- writing ----

fn text_of_value(value: Value) -> String {
    atlas_format::to_text(&atlas_format::Document::new("prefab", 1, value)).unwrap()
}

/// A document in canonical field order with every kind of entry.
const FULL: &str = r#"{
  sealed: true,
  entities: [
    { id: "ent_frame", hp: 10, stats: { armor: 1 }, tags: ["wood"] },
    { id: "ent_leaf1", hp: 4 },
  ],
  instances: [
    { id: "ins_door1", prefab: "door", overrides: [
      { target: "ent_frame", op: "set", path: "stats.armor", value: 5 },
      { target: "ins_lamp1/ent_bulb1", op: "replace", path: "parts[p1]", value: { id: "p1", power: 3 } },
      { target: "ent_leaf1", op: "unset", path: "hp" },
      { target: "ent_leaf1", op: "remove" },
    ] },
    { id: "ins_door2", prefab: "door" },
  ],
  relations: [ { kind: "hinged_to", from: "ent_leaf1", to: "ent_frame" } ],
  marks: [
    { entity: "ent_frame", path: "hp", mark: "locked" },
    { entity: "ent_leaf1", mark: "open" },
  ],
}"#;

#[test]
fn a_prefab_written_back_reads_the_same_and_is_byte_identical_to_the_canonical_text() {
    let text = format!("//! atlas prefab 1\n{FULL}\n");
    let document = parse("full.prefab.atl", &text, &Limits::default()).unwrap();
    let prefab = Prefab::from_value("full.prefab.atl", &document.value).unwrap();
    let written = prefab.to_value();
    assert_eq!(Prefab::from_value("w.atl", &written).unwrap(), prefab);
    assert_eq!(text_of_value(written), text_of_value(document.value));
}

#[test]
fn defaults_are_left_out_when_writing() {
    assert_eq!(Prefab::default().to_value(), Value::Struct(Vec::new()));
    let prefab =
        parsed(r"{ sealed: false, entities: [], instances: [], relations: [], marks: [] }");
    assert_eq!(prefab.to_value(), Value::Struct(Vec::new()));
    let plain = parsed(r#"{ instances: [ { id: "ins_door1", prefab: "door", overrides: [] } ] }"#);
    let written = plain.to_value();
    let instance = &written.field("instances").unwrap();
    let Value::List(items) = instance else {
        panic!("{instance:?}")
    };
    assert!(items[0].field("overrides").is_none());
}

#[test]
fn an_entity_is_written_with_its_identifier_first() {
    let prefab = parsed(r#"{ entities: [ { id: "ent_frame", hp: 10 } ] }"#);
    let Some(Value::List(items)) = prefab.to_value().field("entities").cloned() else {
        panic!("no entities")
    };
    let Value::Struct(fields) = &items[0] else {
        panic!("{:?}", items[0])
    };
    assert_eq!(fields[0].0, "id");
    assert_eq!(fields[1].0, "hp");
}

fn parsed(body: &str) -> Prefab {
    crate::flatten_tests::read(body)
}

mod properties {
    use proptest::prelude::*;

    use crate::flatten_tests::{change, named, scene_of};
    use crate::lock_tests::{marked_prefab, marks_strategy};
    use crate::relation_tests::{edges, related_base};
    use crate::Prefab;

    fn round_trips(prefab: &Prefab) -> Result<(), TestCaseError> {
        let value = prefab.to_value();
        prop_assert_eq!(&Prefab::from_value("p.atl", &value).unwrap(), prefab);
        let text = super::text_of_value(value);
        let document =
            atlas_format::parse("p.atl", &text, &atlas_format::Limits::default()).unwrap();
        prop_assert_eq!(
            &Prefab::from_value("p.atl", &document.value).unwrap(),
            prefab
        );
        prop_assert_eq!(super::text_of_value(document.value), text);
        Ok(())
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(128))]

        #[test]
        fn overrides_round_trip_through_text(
            all in proptest::collection::vec(proptest::collection::vec(change(), 0..8), 1..5),
        ) {
            round_trips(&scene_of(&named(all)))?;
        }

        #[test]
        fn marks_round_trip_through_text(sealed in any::<bool>(), marks in marks_strategy()) {
            round_trips(&marked_prefab(sealed, &marks))?;
        }

        #[test]
        fn relations_round_trip_through_text(edges in edges()) {
            round_trips(&related_base(&edges))?;
        }
    }
}

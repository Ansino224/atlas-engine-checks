//! Tests of flattening prefabs with overrides.

use std::collections::BTreeMap;

use atlas_format::{parse, Limits, StableId};
use atlas_reflect::Value;
use proptest::prelude::*;

use crate::{flatten, Flat, FlattenLimits, Instance, Override, OverrideOp, Prefab, PrefabLibrary};

pub(crate) fn read(body: &str) -> Prefab {
    let text = format!("//! atlas prefab 1\n{body}\n");
    let document = parse("test.prefab.atl", &text, &Limits::default()).unwrap();
    Prefab::from_value("test.prefab.atl", &document.value).unwrap()
}

pub(crate) fn library(items: &[(&str, &str)]) -> PrefabLibrary {
    let mut library = PrefabLibrary::new();
    for (name, body) in items {
        library.insert(name, read(body));
    }
    library
}

pub(crate) fn run(root: &str, items: &[(&str, &str)]) -> atlas_core::Result<Flat> {
    flatten(&read(root), &library(items), &FlattenLimits::default())
}

pub(crate) fn error(root: &str, items: &[(&str, &str)]) -> String {
    run(root, items).unwrap_err().to_string()
}

pub(crate) fn id(text: &str) -> StableId {
    StableId::parse(text).unwrap()
}

/// The identifier the entity `entity` gets inside the chain of instances `chain`.
pub(crate) fn nested(chain: &[&str], entity: &str) -> StableId {
    let mut seed = chain.join("/");
    seed.push('/');
    seed.push_str(entity);
    StableId::derive("ent", seed.as_bytes()).unwrap()
}

fn table(flat: &Flat) -> BTreeMap<String, Vec<(String, Value)>> {
    flat.entities
        .iter()
        .map(|e| (e.id.as_str().to_owned(), e.fields.clone()))
        .collect()
}

pub(crate) fn field<'a>(flat: &'a Flat, entity: &StableId, name: &str) -> Option<&'a Value> {
    let found = flat.entities.iter().find(|e| &e.id == entity)?;
    found.fields.iter().find(|(n, _)| n == name).map(|(_, v)| v)
}

pub(crate) const DOOR: &str = r#"{
  entities: [
    { id: "ent_frame", hp: 10, name: "frame", stats: { armor: 1, weight: 5 }, tags: ["wood"] },
    { id: "ent_leaf1", hp: 4, name: "leaf" },
  ],
}"#;

pub(crate) fn over(target: &str, op: &str, path: &str, value: &str) -> String {
    let path = if path.is_empty() {
        String::new()
    } else {
        format!(", path: \"{path}\"")
    };
    let value = if value.is_empty() {
        String::new()
    } else {
        format!(", value: {value}")
    };
    format!("{{ target: \"{target}\", op: \"{op}\"{path}{value} }}")
}

pub(crate) fn scene_with(overrides: &[String]) -> String {
    format!(
        r#"{{ instances: [ {{ id: "ins_door1", prefab: "door", overrides: [ {} ] }} ] }}"#,
        overrides.join(", ")
    )
}

fn reference(to: &StableId) -> Value {
    Value::Struct(vec![("ref".to_owned(), Value::Str(to.as_str().to_owned()))])
}

#[test]
fn the_documents_own_entities_pass_through_unchanged_and_in_order() {
    let flat = run(DOOR, &[]).unwrap();
    let ids: Vec<&str> = flat.entities.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(ids, ["ent_frame", "ent_leaf1"]);
    assert!(flat.entities.iter().all(|e| e.origin.is_empty()));
    assert_eq!(field(&flat, &id("ent_frame"), "hp"), Some(&Value::UInt(10)));
}

#[test]
fn an_instance_brings_the_entities_of_its_prefab_with_derived_identifiers() {
    let flat = run(&scene_with(&[]), &[("door", DOOR)]).unwrap();
    let frame = nested(&["ins_door1"], "ent_frame");
    let leaf = nested(&["ins_door1"], "ent_leaf1");
    let ids: Vec<&StableId> = flat.entities.iter().map(|e| &e.id).collect();
    assert_eq!(ids, [&frame, &leaf]);
    assert_eq!(flat.entities[0].origin, vec![id("ins_door1")]);
    assert_eq!(field(&flat, &frame, "hp"), Some(&Value::UInt(10)));
    assert_ne!(frame, id("ent_frame"));
}

#[test]
fn two_instances_of_one_prefab_do_not_collide() {
    let scene = r#"{ instances: [
      { id: "ins_door1", prefab: "door" },
      { id: "ins_door2", prefab: "door" },
    ] }"#;
    let flat = run(scene, &[("door", DOOR)]).unwrap();
    assert_eq!(flat.entities.len(), 4);
    assert_ne!(
        nested(&["ins_door1"], "ent_frame"),
        nested(&["ins_door2"], "ent_frame")
    );
    assert_eq!(table(&flat).len(), 4);
}

#[test]
fn entities_of_the_document_come_before_those_of_its_instances() {
    let scene = r#"{ entities: [ { id: "ent_floor", hp: 1 } ], instances: [ { id: "ins_door1", prefab: "door" } ] }"#;
    let flat = run(scene, &[("door", DOOR)]).unwrap();
    assert_eq!(flat.entities[0].id, id("ent_floor"));
    assert_eq!(flat.entities.len(), 3);
}

#[test]
fn set_merges_structs_and_replaces_anything_else() {
    let scene = scene_with(&[
        over("ent_frame", "set", "hp", "3"),
        over("ent_frame", "set", "stats", "{ armor: 9 }"),
        over("ent_frame", "set", "name", "\"gate\""),
    ]);
    let flat = run(&scene, &[("door", DOOR)]).unwrap();
    let frame = nested(&["ins_door1"], "ent_frame");
    assert_eq!(field(&flat, &frame, "hp"), Some(&Value::UInt(3)));
    assert_eq!(
        field(&flat, &frame, "name"),
        Some(&Value::Str("gate".to_owned()))
    );
    assert_eq!(
        field(&flat, &frame, "stats"),
        Some(&Value::Struct(vec![
            ("armor".to_owned(), Value::UInt(9)),
            ("weight".to_owned(), Value::UInt(5)),
        ]))
    );
    // The other entity is untouched.
    let leaf = nested(&["ins_door1"], "ent_leaf1");
    assert_eq!(field(&flat, &leaf, "hp"), Some(&Value::UInt(4)));
}

#[test]
fn replace_drops_what_the_base_had() {
    let scene = scene_with(&[over("ent_frame", "replace", "stats", "{ armor: 9 }")]);
    let flat = run(&scene, &[("door", DOOR)]).unwrap();
    assert_eq!(
        field(&flat, &nested(&["ins_door1"], "ent_frame"), "stats"),
        Some(&Value::Struct(vec![("armor".to_owned(), Value::UInt(9))]))
    );
}

#[test]
fn a_path_that_does_not_exist_yet_is_created() {
    let scene = scene_with(&[over("ent_frame", "set", "stats.reach", "2")]);
    let flat = run(&scene, &[("door", DOOR)]).unwrap();
    let stats = field(&flat, &nested(&["ins_door1"], "ent_frame"), "stats").unwrap();
    assert_eq!(stats.field("reach"), Some(&Value::UInt(2)));
}

#[test]
fn unset_reverts_to_the_value_the_base_gives() {
    let scene = scene_with(&[
        over("ent_frame", "set", "hp", "3"),
        over("ent_frame", "set", "stats.armor", "9"),
        over("ent_frame", "unset", "hp", ""),
        over("ent_frame", "unset", "stats", ""),
    ]);
    let flat = run(&scene, &[("door", DOOR)]).unwrap();
    let base = run(&scene_with(&[]), &[("door", DOOR)]).unwrap();
    assert_eq!(flat, base);
}

/// The frame's `name`, three levels deep; each level writes its own overrides, weakest first.
fn frame_field(levels: [&str; 3], name: &str) -> Value {
    let holder = |at: usize, ins: &str, prefab: &str, target: &str| {
        let write = |op: &str| {
            let word: Vec<&str> = op.splitn(3, ' ').chain([""]).collect();
            over(target, word[0], word[1], word[2]) + ", "
        };
        let list: String = levels[at].split_terminator("; ").map(write).collect();
        format!(r#"{{ instances: [{{ id: "{ins}", prefab: "{prefab}", overrides: [{list}] }}] }}"#)
    };
    let gate = holder(0, "ins_door9", "door", "ent_frame");
    let yard = holder(1, "ins_gate9", "gate", "ins_door9/ent_frame");
    let scene = holder(2, "ins_yard9", "yard", "ins_gate9/ins_door9/ent_frame");
    let flat = run(&scene, &[("door", DOOR), ("gate", &gate), ("yard", &yard)]).unwrap();
    let frame = nested(&["ins_yard9", "ins_gate9", "ins_door9"], "ent_frame");
    field(&flat, &frame, name).unwrap().clone()
}

#[test]
fn base_shows_when_nothing_overrides() {
    assert_eq!(frame_field(["", "", ""], "hp"), Value::UInt(10));
}

#[test]
fn outer_instance_override_beats_inner() {
    let hp = |gate, yard, scene| frame_field([gate, yard, scene], "hp");
    assert_eq!(hp("set hp 20", "set hp 30", "set hp 40"), Value::UInt(40));
    // The level decides, not how narrow the path is.
    let stats = frame_field(["set stats.armor 5", "set stats { armor: 9 }", ""], "stats");
    assert_eq!(stats.field("armor"), Some(&Value::UInt(9)));
}

#[test]
fn unset_shows_the_next_weaker_level() {
    let hp = |gate, yard, scene| frame_field([gate, yard, scene], "hp");
    let reverted = "set hp 40; unset hp";
    assert_eq!(hp("set hp 20", "set hp 30", reverted), Value::UInt(30));
    assert_eq!(hp("set hp 20", "", reverted), Value::UInt(20));
    // It never reaches into a weaker level.
    assert_eq!(hp("set hp 20", "", "unset hp"), Value::UInt(20));
}

#[test]
fn unset_with_nothing_to_revert_changes_nothing() {
    let scene = scene_with(&[over("ent_frame", "unset", "hp", "")]);
    let flat = run(&scene, &[("door", DOOR)]).unwrap();
    assert_eq!(flat, run(&scene_with(&[]), &[("door", DOOR)]).unwrap());
}

#[test]
fn a_narrow_unset_does_not_carve_a_hole_in_a_broad_override() {
    let scene = scene_with(&[
        over("ent_frame", "set", "stats", "{ armor: 9 }"),
        over("ent_frame", "unset", "stats.armor", ""),
    ]);
    let flat = run(&scene, &[("door", DOOR)]).unwrap();
    let stats = field(&flat, &nested(&["ins_door1"], "ent_frame"), "stats").unwrap();
    assert_eq!(stats.field("armor"), Some(&Value::UInt(9)));
}

#[test]
fn an_unset_only_cancels_overrides_of_its_own_entity() {
    let scene = scene_with(&[
        over("ent_leaf1", "set", "hp", "3"),
        over("ent_frame", "unset", "hp", ""),
    ]);
    let flat = run(&scene, &[("door", DOOR)]).unwrap();
    assert_eq!(
        field(&flat, &nested(&["ins_door1"], "ent_leaf1"), "hp"),
        Some(&Value::UInt(3))
    );
}

#[test]
fn an_explicit_default_is_recorded_but_flattens_like_no_override() {
    let with = scene_with(&[over("ent_frame", "set", "hp", "10")]);
    let without = scene_with(&[]);
    assert_ne!(read(&with), read(&without));
    assert_eq!(
        run(&with, &[("door", DOOR)]).unwrap(),
        run(&without, &[("door", DOOR)]).unwrap()
    );
}

#[test]
fn remove_deletes_the_entity() {
    let scene = scene_with(&[over("ent_leaf1", "remove", "", "")]);
    let flat = run(&scene, &[("door", DOOR)]).unwrap();
    assert_eq!(flat.entities.len(), 1);
    assert_eq!(flat.entities[0].id, nested(&["ins_door1"], "ent_frame"));
}

#[test]
fn removing_an_instance_removes_everything_it_brought() {
    let gate = r#"{ entities: [ { id: "ent_post1", hp: 1 } ], instances: [ { id: "ins_door9", prefab: "door" } ] }"#;
    let scene = r#"{ instances: [ { id: "ins_gate1", prefab: "gate", overrides: [
      { target: "ins_door9", op: "remove" } ] } ] }"#;
    let flat = run(scene, &[("door", DOOR), ("gate", gate)]).unwrap();
    assert_eq!(flat.entities.len(), 1);
    assert_eq!(flat.entities[0].id, nested(&["ins_gate1"], "ent_post1"));
}

#[test]
fn a_set_after_a_remove_of_the_same_entity_is_a_missing_target() {
    let scene = scene_with(&[
        over("ent_leaf1", "remove", "", ""),
        over("ent_leaf1", "set", "hp", "1"),
    ]);
    let message = error(&scene, &[("door", DOOR)]);
    assert!(message.contains("ATL-SCENE-0006"), "{message}");
}

#[test]
fn a_rename_in_the_base_keeps_overrides_valid() {
    let renamed = DOOR.replace("name: \"frame\"", "name: \"jamb\"");
    let scene = scene_with(&[over("ent_frame", "set", "hp", "3")]);
    let flat = run(&scene, &[("door", &renamed)]).unwrap();
    let frame = nested(&["ins_door1"], "ent_frame");
    assert_eq!(field(&flat, &frame, "hp"), Some(&Value::UInt(3)));
    assert_eq!(
        field(&flat, &frame, "name"),
        Some(&Value::Str("jamb".to_owned()))
    );
}

#[test]
fn an_override_of_an_entity_the_base_lost_names_both_identifiers() {
    let base = r#"{ entities: [ { id: "ent_frame", hp: 10 } ] }"#;
    let scene = scene_with(&[over("ent_leaf1", "set", "hp", "3")]);
    let message = error(&scene, &[("door", base)]);
    assert!(message.contains("ATL-SCENE-0006"), "{message}");
    assert!(message.contains("ins_door1"), "{message}");
    assert!(message.contains("ent_leaf1"), "{message}");
}

#[test]
fn an_override_that_names_an_instance_instead_of_an_entity_is_a_missing_target() {
    let gate = r#"{ instances: [ { id: "ins_door9", prefab: "door" } ] }"#;
    let scene = r#"{ instances: [ { id: "ins_gate1", prefab: "gate", overrides: [
      { target: "ins_door9", op: "set", path: "hp", value: 1 } ] } ] }"#;
    let message = error(scene, &[("door", DOOR), ("gate", gate)]);
    assert!(message.contains("ATL-SCENE-0006"), "{message}");
}

#[test]
fn nested_instances_are_overridden_by_a_chain_and_know_their_origin() {
    let gate = r#"{ entities: [ { id: "ent_post1", hp: 1 } ], instances: [ { id: "ins_door9", prefab: "door" } ] }"#;
    let scene = r#"{ instances: [ { id: "ins_gate1", prefab: "gate", overrides: [
      { target: "ins_door9/ent_leaf1", op: "set", path: "hp", value: 7 } ] } ] }"#;
    let flat = run(scene, &[("door", DOOR), ("gate", gate)]).unwrap();
    let leaf = nested(&["ins_gate1", "ins_door9"], "ent_leaf1");
    assert_eq!(field(&flat, &leaf, "hp"), Some(&Value::UInt(7)));
    let entity = flat.entities.iter().find(|e| e.id == leaf).unwrap();
    assert_eq!(entity.origin, vec![id("ins_gate1"), id("ins_door9")]);
    let post = flat
        .entities
        .iter()
        .find(|e| e.id == nested(&["ins_gate1"], "ent_post1"))
        .unwrap();
    assert_eq!(post.origin, vec![id("ins_gate1")]);
}

#[test]
fn the_same_prefab_may_appear_twice_in_one_tree_without_being_a_cycle() {
    let gate = r#"{ instances: [ { id: "ins_door8", prefab: "door" }, { id: "ins_door9", prefab: "door" } ] }"#;
    let scene = r#"{ instances: [ { id: "ins_gate1", prefab: "gate" }, { id: "ins_door1", prefab: "door" } ] }"#;
    let flat = run(scene, &[("door", DOOR), ("gate", gate)]).unwrap();
    assert_eq!(flat.entities.len(), 6);
}

#[test]
fn keyed_list_elements_can_be_overridden_by_identity() {
    let base = r#"{ entities: [ { id: "ent_frame", parts: [ { id: "p1", power: 1 }, { id: "p2", power: 2 } ] } ] }"#;
    let scene = r#"{ instances: [ { id: "ins_door1", prefab: "door", overrides: [
      { target: "ent_frame", op: "set", path: "parts[p2].power", value: 9 } ] } ] }"#;
    let flat = run(scene, &[("door", base)]).unwrap();
    let parts = field(&flat, &nested(&["ins_door1"], "ent_frame"), "parts").unwrap();
    let Value::List(items) = parts else {
        panic!("{parts:?}")
    };
    assert_eq!(items[0].field("power"), Some(&Value::UInt(1)));
    assert_eq!(items[1].field("power"), Some(&Value::UInt(9)));
}

#[test]
fn a_path_through_a_scalar_is_the_format_error() {
    let scene = scene_with(&[over("ent_frame", "set", "hp.extra", "1")]);
    let message = error(&scene, &[("door", DOOR)]);
    assert!(message.contains("ATL-FORMAT-0012"), "{message}");
}

#[test]
fn the_identity_of_an_entity_cannot_be_overridden() {
    for path in ["id", "id.x"] {
        let scene = scene_with(&[over("ent_frame", "set", path, "\"ent_other\"")]);
        let message = error(&scene, &[("door", DOOR)]);
        assert!(message.contains("ATL-SCENE-0011"), "{path}: {message}");
    }
}

#[test]
fn references_to_entities_of_the_same_prefab_follow_the_derived_identifiers() {
    let base = r#"{ entities: [
      { id: "ent_frame", hp: 1 },
      { id: "ent_leaf1", hinge: { ref: "ent_frame" }, picture: { ref: "assets/a.png" } },
    ] }"#;
    let scene = r#"{ instances: [ { id: "ins_door1", prefab: "door", overrides: [
      { target: "ent_frame", op: "set", path: "twin", value: { ref: "ent_leaf1" } } ] } ] }"#;
    let flat = run(scene, &[("door", base)]).unwrap();
    let frame = nested(&["ins_door1"], "ent_frame");
    let leaf = nested(&["ins_door1"], "ent_leaf1");
    assert_eq!(field(&flat, &leaf, "hinge"), Some(&reference(&frame)));
    // The override was written in the scope of the document that holds the instance, where
    // `ent_leaf1` is not an entity: it is left as written.
    assert_eq!(
        field(&flat, &frame, "twin"),
        Some(&reference(&id("ent_leaf1")))
    );
    // A file reference is not an identifier and stays as written.
    assert_eq!(
        field(&flat, &leaf, "picture"),
        Some(&Value::Struct(vec![(
            "ref".to_owned(),
            Value::Str("assets/a.png".to_owned())
        )]))
    );
}

#[test]
fn an_override_value_that_refers_to_an_entity_of_the_instancing_document_follows_it() {
    let gate = r#"{
      entities: [ { id: "ent_post1", hp: 1 } ],
      instances: [ { id: "ins_door9", prefab: "door", overrides: [
        { target: "ent_leaf1", op: "set", path: "hinge", value: { ref: "ent_post1" } } ] } ],
    }"#;
    let scene = r#"{ instances: [ { id: "ins_gate1", prefab: "gate" } ] }"#;
    let flat = run(scene, &[("door", DOOR), ("gate", gate)]).unwrap();
    let leaf = nested(&["ins_gate1", "ins_door9"], "ent_leaf1");
    assert_eq!(
        field(&flat, &leaf, "hinge"),
        Some(&reference(&nested(&["ins_gate1"], "ent_post1")))
    );
}

#[test]
fn references_in_the_documents_own_entities_are_left_alone() {
    let base = r#"{ entities: [ { id: "ent_frame" }, { id: "ent_leaf1", hinge: { ref: "ent_frame" } } ] }"#;
    let flat = run(base, &[]).unwrap();
    assert_eq!(
        field(&flat, &id("ent_leaf1"), "hinge"),
        Some(&reference(&id("ent_frame")))
    );
}

#[test]
fn an_unknown_prefab_is_named() {
    let message = error(&scene_with(&[]), &[]);
    assert!(message.contains("ATL-SCENE-0003"), "{message}");
    assert!(message.contains("door"), "{message}");
    assert!(message.contains("ins_door1"), "{message}");
}

#[test]
fn prefabs_that_contain_themselves_are_a_cycle() {
    let a = r#"{ instances: [ { id: "ins_b0001", prefab: "b" } ] }"#;
    let b = r#"{ instances: [ { id: "ins_a0001", prefab: "a" } ] }"#;
    let scene = r#"{ instances: [ { id: "ins_a0000", prefab: "a" } ] }"#;
    let message = error(scene, &[("a", a), ("b", b)]);
    assert!(message.contains("ATL-SCENE-0004"), "{message}");
    assert!(message.contains("a -> b -> a"), "{message}");
    let own = r#"{ instances: [ { id: "ins_a0001", prefab: "a" } ] }"#;
    let message = error(scene, &[("a", own)]);
    assert!(message.contains("a -> a"), "{message}");
}

fn doubling_library(levels: usize) -> PrefabLibrary {
    let mut lib = PrefabLibrary::new();
    lib.insert(
        "p0",
        read(r#"{ entities: [ { id: "ent_leaf1", hp: 1 } ] }"#),
    );
    for level in 1..=levels {
        lib.insert(
            &format!("p{level}"),
            read(&format!(
                r#"{{ instances: [ {{ id: "ins_aaaaa", prefab: "p{p}" }}, {{ id: "ins_bbbbb", prefab: "p{p}" }} ] }}"#,
                p = level - 1
            )),
        );
    }
    lib
}

#[test]
fn the_number_of_entities_is_limited_before_the_memory_is() {
    // Each level doubles: 2^12 leaves from a library of 13 small prefabs.
    let lib = doubling_library(12);
    let root = read(r#"{ instances: [ { id: "ins_root1", prefab: "p12" } ] }"#);
    let tight = FlattenLimits {
        max_entities: 1000,
        max_depth: 32,
    };
    let message = flatten(&root, &lib, &tight).unwrap_err().to_string();
    assert!(message.contains("ATL-SCENE-0005"), "{message}");
    let exact = FlattenLimits {
        max_entities: 4096,
        max_depth: 32,
    };
    assert_eq!(flatten(&root, &lib, &exact).unwrap().entities.len(), 4096);
    let one_less = FlattenLimits {
        max_entities: 4095,
        max_depth: 32,
    };
    assert!(flatten(&root, &lib, &one_less).is_err());
}

#[test]
fn the_nesting_of_instances_is_limited() {
    let mut lib = PrefabLibrary::new();
    lib.insert("p0", read(r#"{ entities: [ { id: "ent_leaf1" } ] }"#));
    for level in 1..=5 {
        lib.insert(
            &format!("p{level}"),
            read(&format!(
                r#"{{ instances: [ {{ id: "ins_aaaaa", prefab: "p{}" }} ] }}"#,
                level - 1
            )),
        );
    }
    let root = read(r#"{ instances: [ { id: "ins_root1", prefab: "p5" } ] }"#);
    let at_limit = FlattenLimits {
        max_entities: 100,
        max_depth: 6,
    };
    assert_eq!(flatten(&root, &lib, &at_limit).unwrap().entities.len(), 1);
    let under = FlattenLimits {
        max_entities: 100,
        max_depth: 5,
    };
    let message = flatten(&root, &lib, &under).unwrap_err().to_string();
    assert!(message.contains("ATL-SCENE-0005"), "{message}");
}

#[test]
fn a_derived_identifier_that_meets_an_authored_one_is_refused() {
    let taken = nested(&["ins_door1"], "ent_frame");
    let scene = format!(
        r#"{{ entities: [ {{ id: "{taken}" }} ], instances: [ {{ id: "ins_door1", prefab: "door" }} ] }}"#,
        taken = taken.as_str()
    );
    let message = error(&scene, &[("door", DOOR)]);
    assert!(message.contains("ATL-SCENE-0009"), "{message}");
    assert!(message.contains(taken.as_str()), "{message}");
}

#[test]
fn the_flattened_table_is_a_prefab_with_no_instances() {
    let scene = scene_with(&[over("ent_frame", "set", "hp", "3")]);
    let flat = run(&scene, &[("door", DOOR)]).unwrap();
    let again = flatten(
        &flat.to_prefab(),
        &PrefabLibrary::new(),
        &FlattenLimits::default(),
    )
    .unwrap();
    assert_eq!(table(&again), table(&flat));
    assert!(again.entities.iter().all(|e| e.origin.is_empty()));
}

// ---- properties ----

fn base_prefab() -> Prefab {
    read(
        r#"{ entities: [
          { id: "ent_aaaaa", hp: 10, stats: { armor: 1 } },
          { id: "ent_bbbbb", hp: 20, stats: { armor: 2 } },
          { id: "ent_ccccc", hp: 30 },
        ] }"#,
    )
}

#[derive(Clone, Debug)]
pub(crate) enum Change {
    Hp(usize, u64),
    Armor(usize, u64),
    Drop(usize),
}

pub(crate) fn change() -> impl Strategy<Value = Change> {
    prop_oneof![
        (0..3usize, 0..1000u64).prop_map(|(e, v)| Change::Hp(e, v)),
        (0..2usize, 0..1000u64).prop_map(|(e, v)| Change::Armor(e, v)),
        (0..3usize).prop_map(Change::Drop),
    ]
}

const BASE_IDS: [&str; 3] = ["ent_aaaaa", "ent_bbbbb", "ent_ccccc"];

/// The overrides of a list of changes; a change to an entity already dropped is skipped.
fn overrides_of(changes: &[Change]) -> Vec<Override> {
    let mut dropped = [false; 3];
    let mut out = Vec::new();
    for change in changes {
        match change {
            Change::Hp(e, v) if !dropped[*e] => out.push(Override {
                target: vec![id(BASE_IDS[*e])],
                path: vec!["hp".to_owned()],
                op: OverrideOp::Set(Value::UInt(*v)),
            }),
            Change::Armor(e, v) if !dropped[*e] => out.push(Override {
                target: vec![id(BASE_IDS[*e])],
                path: vec!["stats".to_owned(), "armor".to_owned()],
                op: OverrideOp::Set(Value::UInt(*v)),
            }),
            Change::Drop(e) if !dropped[*e] => {
                dropped[*e] = true;
                out.push(Override {
                    target: vec![id(BASE_IDS[*e])],
                    path: Vec::new(),
                    op: OverrideOp::Remove,
                });
            }
            _ => {}
        }
    }
    out
}

/// The expected fields of every entity of one instance, computed without the flattener.
fn expected(instance: &str, changes: &[Change]) -> BTreeMap<String, Vec<(String, Value)>> {
    let mut hp = [10u64, 20, 30];
    let mut armor = [Some(1u64), Some(2), None];
    let mut gone = [false; 3];
    for change in changes {
        match change {
            Change::Hp(e, v) if !gone[*e] => hp[*e] = *v,
            Change::Armor(e, v) if !gone[*e] => armor[*e] = Some(*v),
            Change::Drop(e) => gone[*e] = true,
            _ => {}
        }
    }
    let mut out = BTreeMap::new();
    for e in 0..3 {
        if gone[e] {
            continue;
        }
        let mut fields = vec![("hp".to_owned(), Value::UInt(hp[e]))];
        if let Some(a) = armor[e] {
            fields.push((
                "stats".to_owned(),
                Value::Struct(vec![("armor".to_owned(), Value::UInt(a))]),
            ));
        }
        out.insert(nested(&[instance], BASE_IDS[e]).as_str().to_owned(), fields);
    }
    out
}

pub(crate) fn scene_of(instances: &[(String, Vec<Change>)]) -> Prefab {
    Prefab {
        entities: Vec::new(),
        instances: instances
            .iter()
            .map(|(name, changes)| Instance {
                id: id(name),
                prefab: "base".to_owned(),
                overrides: overrides_of(changes),
            })
            .collect(),
        ..Prefab::default()
    }
}

fn base_library() -> PrefabLibrary {
    let mut lib = PrefabLibrary::new();
    lib.insert("base", base_prefab());
    lib
}

pub(crate) fn named(all: Vec<Vec<Change>>) -> Vec<(String, Vec<Change>)> {
    all.into_iter()
        .enumerate()
        .map(|(i, c)| (format!("ins_item{i}"), c))
        .collect()
}

fn flat_of(instances: &[(String, Vec<Change>)]) -> Flat {
    flatten(
        &scene_of(instances),
        &base_library(),
        &FlattenLimits::default(),
    )
    .unwrap()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn n_instances_equal_n_manual_builds(
        all in proptest::collection::vec(proptest::collection::vec(change(), 0..8), 1..6),
    ) {
        let instances = named(all);
        let flat = flat_of(&instances);
        let mut want = BTreeMap::new();
        for (name, changes) in &instances {
            want.extend(expected(name, changes));
        }
        prop_assert_eq!(table(&flat), want);
    }

    #[test]
    fn the_order_of_instances_does_not_change_the_result(
        all in proptest::collection::vec(proptest::collection::vec(change(), 0..8), 2..6),
        seed in 0u64..1000,
    ) {
        let instances = named(all);
        let mut shuffled = instances.clone();
        // A deterministic shuffle from the seed.
        let mut state = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        for at in (1..shuffled.len()).rev() {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let other = usize::try_from(state >> 33).unwrap() % (at + 1);
            shuffled.swap(at, other);
        }
        prop_assert_eq!(table(&flat_of(&instances)), table(&flat_of(&shuffled)));
    }

    #[test]
    fn flattening_the_flat_table_changes_nothing(
        all in proptest::collection::vec(proptest::collection::vec(change(), 0..8), 1..5),
    ) {
        let once = flat_of(&named(all));
        let again = |flat: &Flat| {
            flatten(&flat.to_prefab(), &PrefabLibrary::new(), &FlattenLimits::default()).unwrap()
        };
        let twice = again(&once);
        let ids = |f: &Flat| f.entities.iter().map(|e| e.id.clone()).collect::<Vec<_>>();
        prop_assert_eq!(table(&twice), table(&once));
        prop_assert_eq!(ids(&twice), ids(&once));
        prop_assert_eq!(again(&twice), twice);
    }

    #[test]
    fn unset_after_set_is_the_same_as_no_override(e in 0..3usize, v in 0..1000u64) {
        let target = vec![id(BASE_IDS[e])];
        let path = vec!["hp".to_owned()];
        let set = Override { target: target.clone(), path: path.clone(), op: OverrideOp::Set(Value::UInt(v)) };
        let unset = Override { target, path, op: OverrideOp::Unset };
        let with = |overrides: Vec<Override>| {
            let scene = Prefab {
                entities: Vec::new(),
                instances: vec![Instance { id: id("ins_item0"), prefab: "base".to_owned(), overrides }],
                ..Prefab::default()
            };
            flatten(&scene, &base_library(), &FlattenLimits::default()).unwrap()
        };
        prop_assert_eq!(with(vec![set, unset]), with(Vec::new()));
    }
}

/// Reproduce with `cargo test -p atlas-scene --release flatten_throughput -- --ignored --nocapture`.
#[test]
#[ignore = "a timing, run it by hand in release mode"]
fn flatten_throughput() {
    use std::fmt::Write as _;
    use std::time::Instant;

    let mut base = String::from("{ entities: [");
    for at in 0..100 {
        let _ = write!(
            base,
            " {{ id: \"ent_p{at:04}\", hp: {at}, name: \"part\", stats: {{ armor: 1, weight: 5 }} }},"
        );
    }
    base.push_str(" ] }");
    let mut lib = PrefabLibrary::new();
    lib.insert("base", read(&base));
    for overrides in [0usize, 2] {
        let instances: Vec<Instance> = (0..1000)
            .map(|at| Instance {
                id: id(&format!("ins_i{at:05}")),
                prefab: "base".to_owned(),
                overrides: (0..overrides)
                    .map(|o| Override {
                        target: vec![id(&format!("ent_p{o:04}"))],
                        path: vec!["hp".to_owned()],
                        op: OverrideOp::Set(Value::UInt(7)),
                    })
                    .collect(),
            })
            .collect();
        let scene = Prefab {
            instances,
            ..Prefab::default()
        };
        let mut best = std::time::Duration::MAX;
        for _ in 0..5 {
            let start = Instant::now();
            let flat = flatten(&scene, &lib, &FlattenLimits::default()).unwrap();
            best = best.min(start.elapsed());
            assert_eq!(flat.entities.len(), 100_000);
        }
        println!(
            "flatten 1000 instances of 100 entities, {overrides} overrides each: {best:?} for 100000 entities ({:?} per entity)",
            best / 100_000
        );
    }
}

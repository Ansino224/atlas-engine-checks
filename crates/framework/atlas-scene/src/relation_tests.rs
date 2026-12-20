//! Tests of relations between entities and of the origin of an entity.

use std::collections::BTreeSet;

use atlas_format::{parse, Limits, StableId};
use proptest::prelude::*;

use crate::flatten_tests::{error, id, nested, read, run, DOOR};
use crate::{
    flatten, FlatRelation, FlattenLimits, Instance, Override, OverrideOp, Prefab, PrefabLibrary,
    Relation,
};

fn edge(from: &StableId, kind: &str, to: &StableId) -> FlatRelation {
    FlatRelation {
        from: from.clone(),
        kind: kind.to_owned(),
        to: to.clone(),
    }
}

/// A door with a hinge relation between its two parts.
const HINGED: &str = r#"{
  entities: [ { id: "ent_frame", hp: 10 }, { id: "ent_leaf1", hp: 4 } ],
  relations: [ { kind: "hinged_to", from: "ent_leaf1", to: "ent_frame" } ],
}"#;

#[test]
fn relations_are_read() {
    let prefab = read(
        r#"{
  entities: [ { id: "ent_frame" }, { id: "ent_leaf1" } ],
  instances: [ { id: "ins_lamp1", prefab: "lamp" } ],
  relations: [
    { kind: "hinged_to", from: "ent_leaf1", to: "ent_frame" },
    { kind: "lit_by", from: "ent_frame", to: "ins_lamp1/ent_bulb1" },
  ],
}"#,
    );
    assert_eq!(
        prefab.relations,
        vec![
            Relation {
                kind: "hinged_to".to_owned(),
                from: vec![id("ent_leaf1")],
                to: vec![id("ent_frame")],
            },
            Relation {
                kind: "lit_by".to_owned(),
                from: vec![id("ent_frame")],
                to: vec![id("ins_lamp1"), id("ent_bulb1")],
            },
        ]
    );
}

#[test]
fn bad_relations_are_refused_where_they_are_written() {
    let cases = [
        (r"{ relations: 1 }", "relations"),
        (
            r#"{ relations: [ { from: "ent_aaaaa", to: "ent_bbbbb" } ] }"#,
            "kind",
        ),
        (
            r#"{ relations: [ { kind: "x", to: "ent_bbbbb" } ] }"#,
            "from",
        ),
        (
            r#"{ relations: [ { kind: "x", from: "ent_aaaaa" } ] }"#,
            "to",
        ),
        (
            r#"{ relations: [ { kind: "x", from: "ent_aaaaa", to: "ent_bbbbb", extra: 1 } ] }"#,
            "extra",
        ),
        (
            r#"{ relations: [ { kind: "Hinge", from: "ent_aaaaa", to: "ent_bbbbb" } ] }"#,
            "kind",
        ),
        (
            r#"{ relations: [ { kind: "", from: "ent_aaaaa", to: "ent_bbbbb" } ] }"#,
            "kind",
        ),
        (
            r#"{ relations: [ { kind: "1st", from: "ent_aaaaa", to: "ent_bbbbb" } ] }"#,
            "kind",
        ),
        (
            r#"{ relations: [ { kind: "x", from: "sun", to: "ent_bbbbb" } ] }"#,
            "sun",
        ),
        (
            r#"{ relations: [ { kind: "x", from: "ent_aaaaa", to: "ent_bbbbb/" } ] }"#,
            "to",
        ),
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
fn a_relation_between_the_documents_own_entities_passes_through() {
    let flat = run(HINGED, &[]).unwrap();
    assert_eq!(
        flat.relations,
        vec![edge(&id("ent_leaf1"), "hinged_to", &id("ent_frame"))]
    );
    assert!(flat.dropped_relations.is_empty());
}

#[test]
fn a_relation_inside_an_instanced_prefab_follows_the_derived_identifiers() {
    let scene = r#"{ instances: [
      { id: "ins_door1", prefab: "door" },
      { id: "ins_door2", prefab: "door" },
    ] }"#;
    let flat = run(scene, &[("door", HINGED)]).unwrap();
    let want = |door: &str| {
        edge(
            &nested(&[door], "ent_leaf1"),
            "hinged_to",
            &nested(&[door], "ent_frame"),
        )
    };
    let mut expected = vec![want("ins_door1"), want("ins_door2")];
    expected.sort();
    assert_eq!(flat.relations, expected);
}

#[test]
fn a_relation_may_reach_into_an_instance() {
    let scene = r#"{
      entities: [ { id: "ent_wall1" } ],
      instances: [ { id: "ins_door1", prefab: "door" } ],
      relations: [ { kind: "attached", from: "ins_door1/ent_frame", to: "ent_wall1" } ],
    }"#;
    let flat = run(scene, &[("door", DOOR)]).unwrap();
    assert_eq!(
        flat.relations,
        vec![edge(
            &nested(&["ins_door1"], "ent_frame"),
            "attached",
            &id("ent_wall1")
        )]
    );
}

#[test]
fn a_relation_reaches_through_two_levels() {
    let gate = r#"{ instances: [ { id: "ins_door9", prefab: "door" } ] }"#;
    let scene = r#"{
      entities: [ { id: "ent_wall1" } ],
      instances: [ { id: "ins_gate1", prefab: "gate" } ],
      relations: [ { kind: "attached", from: "ins_gate1/ins_door9/ent_leaf1", to: "ent_wall1" } ],
    }"#;
    let flat = run(scene, &[("door", DOOR), ("gate", gate)]).unwrap();
    assert_eq!(flat.relations.len(), 1);
    assert_eq!(
        flat.relations[0].from,
        nested(&["ins_gate1", "ins_door9"], "ent_leaf1")
    );
}

#[test]
fn relations_are_sorted_and_without_repeats_whatever_the_file_order() {
    let a = r#"{ kind: "k", from: "ent_aaaaa", to: "ent_bbbbb" }"#;
    let b = r#"{ kind: "j", from: "ent_aaaaa", to: "ent_bbbbb" }"#;
    let c = r#"{ kind: "k", from: "ent_bbbbb", to: "ent_aaaaa" }"#;
    let entities = r#"entities: [ { id: "ent_aaaaa" }, { id: "ent_bbbbb" } ]"#;
    let one = run(
        &format!("{{ {entities}, relations: [ {a}, {b}, {c}, {a} ] }}"),
        &[],
    )
    .unwrap();
    let two = run(
        &format!("{{ {entities}, relations: [ {c}, {a}, {b} ] }}"),
        &[],
    )
    .unwrap();
    assert_eq!(one.relations, two.relations);
    assert_eq!(one.relations.len(), 3);
    assert!(one.relations.windows(2).all(|w| w[0] < w[1]));
    assert_eq!(one.relations[0].kind, "j");
}

#[test]
fn a_relation_from_an_entity_to_itself_is_allowed() {
    let scene = r#"{ entities: [ { id: "ent_aaaaa" } ], relations: [ { kind: "k", from: "ent_aaaaa", to: "ent_aaaaa" } ] }"#;
    assert_eq!(run(scene, &[]).unwrap().relations.len(), 1);
}

#[test]
fn an_endpoint_that_names_nothing_is_refused_with_the_relation_and_the_prefab() {
    for endpoint in [
        "ent_gone1",
        "ins_door1",
        "ins_door1/ent_gone1",
        "ins_none9/ent_frame",
    ] {
        let gate = format!(
            r#"{{
          entities: [ {{ id: "ent_wall1" }} ],
          instances: [ {{ id: "ins_door1", prefab: "door" }} ],
          relations: [ {{ kind: "attached", from: "ent_wall1", to: "{endpoint}" }} ],
        }}"#
        );
        let scene = r#"{ instances: [ { id: "ins_gate1", prefab: "gate" } ] }"#;
        let message = error(scene, &[("door", DOOR), ("gate", &gate)]);
        assert!(message.contains("ATL-SCENE-0008"), "{endpoint}: {message}");
        assert!(message.contains("attached"), "{endpoint}: {message}");
        assert!(message.contains(endpoint), "{endpoint}: {message}");
        assert!(message.contains("gate"), "{endpoint}: {message}");
    }
}

#[test]
fn the_source_endpoint_is_checked_as_well() {
    let scene = r#"{ entities: [ { id: "ent_wall1" } ], relations: [ { kind: "k", from: "ent_gone1", to: "ent_wall1" } ] }"#;
    let message = error(scene, &[]);
    assert!(message.contains("ATL-SCENE-0008"), "{message}");
    assert!(message.contains("ent_gone1"), "{message}");
}

#[test]
fn a_relation_to_something_an_inner_override_removed_is_refused() {
    let gate = r#"{
      instances: [ { id: "ins_door9", prefab: "door", overrides: [
        { target: "ent_leaf1", op: "remove" } ] } ],
      relations: [ { kind: "k", from: "ins_door9/ent_frame", to: "ins_door9/ent_leaf1" } ],
    }"#;
    let scene = r#"{ instances: [ { id: "ins_gate1", prefab: "gate" } ] }"#;
    let message = error(scene, &[("door", DOOR), ("gate", gate)]);
    assert!(message.contains("ATL-SCENE-0008"), "{message}");
}

#[test]
fn removing_an_entity_drops_its_relations_and_says_so() {
    let scene = r#"{ instances: [ { id: "ins_door1", prefab: "door", overrides: [
      { target: "ent_leaf1", op: "remove" } ] } ] }"#;
    let flat = run(scene, &[("door", HINGED)]).unwrap();
    assert!(flat.relations.is_empty());
    assert_eq!(
        flat.dropped_relations,
        vec![edge(
            &nested(&["ins_door1"], "ent_leaf1"),
            "hinged_to",
            &nested(&["ins_door1"], "ent_frame")
        )]
    );
}

#[test]
fn removing_the_target_drops_the_relation_too_and_others_stay() {
    let base = r#"{
      entities: [ { id: "ent_aaaaa" }, { id: "ent_bbbbb" }, { id: "ent_ccccc" } ],
      relations: [
        { kind: "k", from: "ent_aaaaa", to: "ent_bbbbb" },
        { kind: "k", from: "ent_aaaaa", to: "ent_ccccc" },
      ],
    }"#;
    let scene = r#"{ instances: [ { id: "ins_item1", prefab: "base", overrides: [
      { target: "ent_bbbbb", op: "remove" } ] } ] }"#;
    let flat = run(scene, &[("base", base)]).unwrap();
    let a = nested(&["ins_item1"], "ent_aaaaa");
    assert_eq!(
        flat.relations,
        vec![edge(&a, "k", &nested(&["ins_item1"], "ent_ccccc"))]
    );
    assert_eq!(
        flat.dropped_relations,
        vec![edge(&a, "k", &nested(&["ins_item1"], "ent_bbbbb"))]
    );
}

#[test]
fn removing_an_instance_drops_the_relations_of_everything_in_it() {
    let gate = r#"{
      entities: [ { id: "ent_post1" } ],
      instances: [ { id: "ins_door9", prefab: "door" } ],
      relations: [ { kind: "k", from: "ent_post1", to: "ins_door9/ent_frame" } ],
    }"#;
    let scene = r#"{ instances: [ { id: "ins_gate1", prefab: "gate", overrides: [
      { target: "ins_door9", op: "remove" } ] } ] }"#;
    let flat = run(scene, &[("door", HINGED), ("gate", gate)]).unwrap();
    assert!(flat.relations.is_empty());
    assert_eq!(flat.dropped_relations.len(), 2);
}

#[test]
fn outgoing_and_incoming_find_relations_in_order_with_an_optional_kind() {
    let scene = r#"{
      entities: [ { id: "ent_aaaaa" }, { id: "ent_bbbbb" }, { id: "ent_ccccc" } ],
      relations: [
        { kind: "k", from: "ent_aaaaa", to: "ent_ccccc" },
        { kind: "j", from: "ent_aaaaa", to: "ent_bbbbb" },
        { kind: "k", from: "ent_bbbbb", to: "ent_ccccc" },
      ],
    }"#;
    let flat = run(scene, &[]).unwrap();
    let a = id("ent_aaaaa");
    let c = id("ent_ccccc");
    let out: Vec<(&str, &str)> = flat
        .outgoing(&a, None)
        .iter()
        .map(|r| (r.kind.as_str(), r.to.as_str()))
        .collect();
    assert_eq!(out, [("j", "ent_bbbbb"), ("k", "ent_ccccc")]);
    assert_eq!(flat.outgoing(&a, Some("k")).len(), 1);
    assert!(flat.outgoing(&a, Some("none")).is_empty());
    assert!(flat.outgoing(&c, None).is_empty());
    let into: Vec<&str> = flat
        .incoming(&c, None)
        .iter()
        .map(|r| r.from.as_str())
        .collect();
    assert_eq!(into, ["ent_aaaaa", "ent_bbbbb"]);
    assert_eq!(flat.incoming(&c, Some("j")).len(), 0);
    assert!(flat.incoming(&a, None).is_empty());
}

#[test]
fn origin_tells_which_instance_brought_an_entity() {
    let gate = r#"{ entities: [ { id: "ent_post1" } ], instances: [ { id: "ins_door9", prefab: "door" } ] }"#;
    let scene = r#"{ entities: [ { id: "ent_floor" } ], instances: [
      { id: "ins_gate1", prefab: "gate" }, { id: "ins_door1", prefab: "door" } ] }"#;
    let flat = run(scene, &[("door", DOOR), ("gate", gate)]).unwrap();
    let ids = |chain: &[&str]| -> Vec<StableId> {
        let chain: Vec<StableId> = chain.iter().map(|c| id(c)).collect();
        flat.from_instance(&chain)
            .iter()
            .map(|e| e.id.clone())
            .collect()
    };
    assert_eq!(ids(&["ins_door1"]).len(), 2);
    assert_eq!(ids(&["ins_gate1"]).len(), 3);
    assert_eq!(ids(&["ins_gate1", "ins_door9"]).len(), 2);
    assert!(ids(&["ins_gate1", "ins_door1"]).is_empty());
    assert!(ids(&["ins_none9"]).is_empty());
    assert_eq!(flat.from_instance(&[]).len(), 6);
}

#[test]
fn a_flat_table_flattens_to_itself_relations_included() {
    let scene = r#"{
      entities: [ { id: "ent_wall1" } ],
      instances: [ { id: "ins_door1", prefab: "door" } ],
      relations: [ { kind: "attached", from: "ins_door1/ent_frame", to: "ent_wall1" } ],
    }"#;
    let flat = run(scene, &[("door", HINGED)]).unwrap();
    let again = flatten(
        &flat.to_prefab(),
        &PrefabLibrary::new(),
        &FlattenLimits::default(),
    )
    .unwrap();
    assert_eq!(again.relations, flat.relations);
    assert_eq!(again.entities.len(), flat.entities.len());
}

// ---- properties ----

const NAMES: [&str; 3] = ["ent_aaaaa", "ent_bbbbb", "ent_ccccc"];

pub(crate) fn edges() -> impl Strategy<Value = Vec<(usize, usize, usize)>> {
    proptest::collection::vec((0..3usize, 0..3usize, 0..2usize), 0..8)
}

const KINDS: [&str; 2] = ["j", "k"];

pub(crate) fn related_base(edges: &[(usize, usize, usize)]) -> Prefab {
    let mut prefab =
        read(r#"{ entities: [ { id: "ent_aaaaa" }, { id: "ent_bbbbb" }, { id: "ent_ccccc" } ] }"#);
    prefab.relations = edges
        .iter()
        .map(|(a, b, k)| Relation {
            kind: KINDS[*k].to_owned(),
            from: vec![id(NAMES[*a])],
            to: vec![id(NAMES[*b])],
        })
        .collect();
    prefab
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn relations_follow_instances_and_removals_like_a_manual_build(
        edges in edges(),
        removals in proptest::collection::vec(proptest::collection::vec(0..3usize, 0..3), 1..4),
        rotate in 0usize..4,
    ) {
        let mut library = PrefabLibrary::new();
        library.insert("base", related_base(&edges));
        let instances: Vec<Instance> = removals
            .iter()
            .enumerate()
            .map(|(i, gone)| {
                let mut seen = BTreeSet::new();
                Instance {
                    id: id(&format!("ins_item{i}")),
                    prefab: "base".to_owned(),
                    overrides: gone
                        .iter()
                        .filter(|g| seen.insert(**g))
                        .map(|g| Override { target: vec![id(NAMES[*g])], path: Vec::new(), op: OverrideOp::Remove })
                        .collect(),
                }
            })
            .collect();
        let mut turned = instances.clone();
        let by = rotate % turned.len();
        turned.rotate_left(by);

        let mut kept = BTreeSet::new();
        let mut dropped = BTreeSet::new();
        for (i, gone) in removals.iter().enumerate() {
            let name = format!("ins_item{i}");
            for (a, b, k) in &edges {
                let r = edge(&nested(&[&name], NAMES[*a]), KINDS[*k], &nested(&[&name], NAMES[*b]));
                if gone.contains(a) || gone.contains(b) { dropped.insert(r); } else { kept.insert(r); }
            }
        }
        for list in [instances, turned] {
            let scene = Prefab { instances: list, ..Prefab::default() };
            let flat = flatten(&scene, &library, &FlattenLimits::default()).unwrap();
            prop_assert_eq!(flat.relations.iter().cloned().collect::<BTreeSet<_>>(), kept.clone());
            prop_assert_eq!(flat.dropped_relations.iter().cloned().collect::<BTreeSet<_>>(), dropped.clone());
            prop_assert!(flat.relations.windows(2).all(|w| w[0] < w[1]));
            // Flattening the table again keeps the relations.
            let again = flatten(&flat.to_prefab(), &PrefabLibrary::new(), &FlattenLimits::default()).unwrap();
            prop_assert_eq!(again.relations, flat.relations);
        }
    }
}

#[test]
fn a_kind_may_have_64_characters_and_not_65() {
    let build = |kind: &str| {
        let text = format!(
            "//! atlas prefab 1\n{{ relations: [ {{ kind: \"{kind}\", from: \"ent_aaaaa\", to: \"ent_bbbbb\" }} ] }}\n"
        );
        let document = parse("p.atl", &text, &Limits::default()).unwrap();
        Prefab::from_value("p.atl", &document.value)
    };
    assert!(build(&"k".repeat(64)).is_ok());
    let message = build(&"k".repeat(65)).unwrap_err().to_string();
    assert!(message.contains("ATL-SCENE-0002"), "{message}");
}

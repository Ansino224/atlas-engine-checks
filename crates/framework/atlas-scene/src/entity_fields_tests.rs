//! The fields of engine components that name an entity by its id (`field_meaning` says which,
//! PH-12) follow the copies a prefab makes of it: in an instance and in a spawn of a run.

use atlas_format::StableId;
use atlas_reflect::Value;

use crate::flatten_tests::{field, nested, run};
use crate::spawn_copy;

/// A door that hangs on its own post, and a lamp that hangs on an entity of the level.
const GATE: &str = r#"{ entities: [
  { id: "ent_post1" },
  { id: "ent_door1", Joint: { kind: "hinge", other: "ent_post1" }, Note: { other: "ent_post1" } },
  { id: "ent_lamp1", Joint: { kind: "ball", other: "ent_floor" } },
  { id: "ent_eye01", CameraFollow: { target: "ent_door1" } },
] }"#;

fn text(component: &Value, name: &str) -> String {
    match component.field(name) {
        Some(Value::Str(text)) => text.clone(),
        other => panic!("{name}: {other:?}"),
    }
}

#[test]
fn a_field_that_names_an_entity_follows_the_instance() {
    let scene = r#"{ entities: [ { id: "ent_floor" } ], instances: [
      { id: "ins_gate1", prefab: "gate" },
      { id: "ins_gate2", prefab: "gate", overrides: [
        { target: "ent_lamp1", op: "set", path: "Joint.other", value: "ent_floor" },
        { target: "ent_door1", op: "set", path: "Joint.min", value: -5.0 } ] } ] }"#;
    let flat = run(scene, &[("gate", GATE)]).unwrap();
    for gate in ["ins_gate1", "ins_gate2"] {
        let of = |entity: &str, component: &str| {
            field(&flat, &nested(&[gate], entity), component).unwrap()
        };
        let (post, door) = (nested(&[gate], "ent_post1"), nested(&[gate], "ent_door1"));
        assert_eq!(text(of("ent_door1", "Joint"), "other"), post.as_str());
        assert_eq!(text(of("ent_door1", "Joint"), "kind"), "hinge");
        assert_eq!(
            text(of("ent_eye01", "CameraFollow"), "target"),
            door.as_str()
        );
        // An id the prefab does not hold is the level's; a component of a project keeps its text.
        assert_eq!(text(of("ent_lamp1", "Joint"), "other"), "ent_floor");
        assert_eq!(text(of("ent_door1", "Note"), "other"), "ent_post1");
    }
}

#[test]
fn a_field_that_names_an_entity_follows_a_spawn() {
    let flat = run(GATE, &[]).unwrap();
    let copy = spawn_copy(&flat, "gate/7").unwrap();
    let derived = |id: &str| StableId::derive("ent", format!("gate/7/{id}").as_bytes()).unwrap();
    let of = |entity: &str, component: &str| field(&copy, &derived(entity), component).unwrap();
    assert_eq!(
        text(of("ent_door1", "Joint"), "other"),
        derived("ent_post1").as_str()
    );
    assert_eq!(
        text(of("ent_eye01", "CameraFollow"), "target"),
        derived("ent_door1").as_str()
    );
    assert_eq!(text(of("ent_lamp1", "Joint"), "other"), "ent_floor");
    assert_eq!(text(of("ent_door1", "Note"), "other"), "ent_post1");
}

//! The second batch of scene commands: duplicate, move among siblings and the component commands.

use atlas_command::Tier;
use atlas_reflect::Value;

use crate::scene_rig::{code, find_ids, obj, text, texts, Rig, SCENE};

fn name_of(rig: &mut Rig, id: &str) -> String {
    let got = rig.run("scene.get", &[("id", text(id))]).unwrap();
    match got.value.field("name") {
        Some(Value::Str(name)) => name.clone(),
        other => panic!("no name: {other:?}"),
    }
}

fn roots(rig: &mut Rig) -> Vec<String> {
    let mut out = Vec::new();
    for id in find_ids(rig) {
        let got = rig.run("scene.get", &[("id", text(&id))]).unwrap();
        if got.value.field("parent").is_none() {
            out.push(id);
        }
    }
    out
}

#[test]
fn duplicate_copies_the_subtree_with_fresh_ids_and_names_the_copy() {
    let mut rig = Rig::new();
    let before = rig.scene_text();
    let done = rig
        .run("scene.entity.duplicate", &[("id", text("ent_floor1"))])
        .unwrap();
    let copy = match done.value.field("id") {
        Some(Value::Str(id)) => id.clone(),
        other => panic!("no id: {other:?}"),
    };
    let copied = texts(&done.value, "copied");
    assert_eq!(copied.len(), 2, "the entity and its child");
    assert_eq!(copied[0], copy, "the root of the copy comes first");
    assert!(copied
        .iter()
        .all(|id| id != "ent_floor1" && id != "ent_light"));
    let ids = find_ids(&mut rig);
    assert_eq!(ids.len(), 4);
    assert_eq!(ids[0], "ent_floor1");
    assert_eq!(ids[1], copy, "the copy is placed right after the original");
    assert_eq!(name_of(&mut rig, &copy), "Floor (2)");
    assert_eq!(
        name_of(&mut rig, &copied[1]),
        "Light",
        "children keep their names"
    );
    let child = rig.run("scene.get", &[("id", text(&copied[1]))]).unwrap();
    assert_eq!(
        child.value.field("parent"),
        Some(&text(&copy)),
        "the child follows the copy"
    );
    let root = rig.run("scene.get", &[("id", text(&copy))]).unwrap();
    assert_eq!(
        root.value.field("fields").and_then(|f| f.field("hp")),
        Some(&Value::UInt(10)),
        "fields are copied"
    );
    let text_now = rig.scene_text();
    assert!(text_now.contains("// the floor") && text_now.contains("// above it"));
    rig.undo(&rig.ana.clone(), done.undo.as_deref().unwrap())
        .unwrap();
    assert_eq!(
        rig.scene_text(),
        before,
        "one undo takes the whole copy back"
    );
    assert_eq!(
        rig.session()
            .scene(crate::scene_rig::SCENE_PATH)
            .unwrap()
            .revision(),
        2
    );
}

#[test]
fn duplicate_names_follow_the_rule_name_n() {
    let mut rig = Rig::new();
    let mut copies = Vec::new();
    for _ in 0..2 {
        let done = rig
            .run("scene.entity.duplicate", &[("id", text("ent_floor1"))])
            .unwrap();
        copies.push(texts(&done.value, "copied")[0].clone());
    }
    assert_eq!(name_of(&mut rig, &copies[0]), "Floor (2)");
    assert_eq!(name_of(&mut rig, &copies[1]), "Floor (3)");
    let again = rig
        .run("scene.entity.duplicate", &[("id", text(&copies[0]))])
        .unwrap();
    let id = texts(&again.value, "copied")[0].clone();
    assert_eq!(
        name_of(&mut rig, &id),
        "Floor (4)",
        "a copy of a copy counts on from the free number"
    );
}

#[test]
fn duplicate_ids_are_deterministic_and_unknown_ids_are_refused() {
    let one = {
        let mut rig = Rig::new();
        rig.run("scene.entity.duplicate", &[("id", text("ent_floor1"))])
            .unwrap()
            .value
    };
    let two = {
        let mut rig = Rig::new();
        rig.run("scene.entity.duplicate", &[("id", text("ent_floor1"))])
            .unwrap()
            .value
    };
    assert_eq!(texts(&one, "copied"), texts(&two, "copied"));
    let mut rig = Rig::new();
    let missing = rig.run("scene.entity.duplicate", &[("id", text("ent_nothing"))]);
    assert_eq!(code(&missing), "ATL-PROJECT-0012");
}

fn three_roots() -> (Rig, [String; 3]) {
    let mut rig = Rig::new();
    let a = rig.create("A");
    let b = rig.create("B");
    let c = rig.create("C");
    (rig, [a, b, c])
}

#[test]
fn move_reorders_among_siblings_by_index_before_and_after() {
    let (mut rig, [a, b, c]) = three_roots();
    let start = rig.scene_text();
    assert_eq!(roots(&mut rig)[1..], [a.clone(), b.clone(), c.clone()]);
    let moved = rig
        .run(
            "scene.entity.move",
            &[("id", text(&c)), ("index", Value::Int(0))],
        )
        .unwrap();
    assert_eq!(
        roots(&mut rig),
        [c.clone(), "ent_floor1".to_owned(), a.clone(), b.clone()]
    );
    rig.undo(&rig.ana.clone(), moved.undo.as_deref().unwrap())
        .unwrap();
    assert_eq!(rig.scene_text(), start, "undo gives the exact text back");
    rig.run(
        "scene.entity.move",
        &[("id", text(&a)), ("after", text(&c))],
    )
    .unwrap();
    assert_eq!(
        roots(&mut rig),
        ["ent_floor1".to_owned(), b.clone(), c.clone(), a.clone()]
    );
    rig.run(
        "scene.entity.move",
        &[("id", text(&a)), ("before", text("ent_floor1"))],
    )
    .unwrap();
    assert_eq!(roots(&mut rig), [a.clone(), "ent_floor1".to_owned(), b, c]);
    assert!(
        rig.scene_text().contains("// the floor"),
        "comments elsewhere stay"
    );
}

#[test]
fn move_among_children_keeps_the_parent() {
    let mut rig = Rig::new();
    let lamp = rig
        .run(
            "scene.entity.create",
            &[("name", text("Lamp")), ("parent", text("ent_floor1"))],
        )
        .unwrap();
    let lamp = texts(
        &obj(&[(
            "l",
            Value::List(vec![lamp.value.field("id").cloned().unwrap()]),
        )]),
        "l",
    )[0]
    .clone();
    rig.run(
        "scene.entity.move",
        &[("id", text(&lamp)), ("index", Value::Int(0))],
    )
    .unwrap();
    let kids = rig
        .run("scene.find", &[("parent", text("ent_floor1"))])
        .unwrap();
    let order: Vec<String> = match kids.value.field("entities") {
        Some(Value::List(rows)) => rows
            .iter()
            .filter_map(|r| match r.field("id") {
                Some(Value::Str(s)) => Some(s.clone()),
                _ => None,
            })
            .collect(),
        other => panic!("{other:?}"),
    };
    assert_eq!(order, [lamp, "ent_light".to_owned()]);
}

#[test]
fn move_refuses_bad_arguments_and_a_noop_changes_nothing() {
    let (mut rig, [a, b, _c]) = three_roots();
    let rev = rig.revision();
    let text_before = rig.scene_text();
    for args in [
        vec![("id", text(&a))],
        vec![
            ("id", text(&a)),
            ("index", Value::Int(0)),
            ("before", text(&b)),
        ],
        vec![("id", text(&a)), ("index", Value::Int(9))],
        vec![("id", text(&a)), ("index", Value::Int(-1))],
        vec![("id", text(&a)), ("before", text(&a))],
        vec![("id", text(&a)), ("before", text("ent_light"))],
    ] {
        assert_eq!(
            code(&rig.run("scene.entity.move", &args)),
            "ATL-PROJECT-0014",
            "{args:?}"
        );
    }
    assert_eq!(
        code(&rig.run(
            "scene.entity.move",
            &[("id", text("ent_nope")), ("index", Value::Int(0))]
        )),
        "ATL-PROJECT-0012"
    );
    rig.run(
        "scene.entity.move",
        &[("id", text(&a)), ("index", Value::Int(1))],
    )
    .unwrap();
    assert_eq!(
        (rig.scene_text(), rig.revision()),
        (text_before, rev),
        "already there"
    );
}

#[test]
fn component_add_get_set_remove_and_undo() {
    let mut rig = Rig::new();
    let start = rig.scene_text();
    let added = rig
        .run(
            "scene.component.add",
            &[
                ("id", text("ent_light")),
                ("component", text("Health")),
                ("value", obj(&[("hp", Value::Int(5))])),
            ],
        )
        .unwrap();
    assert!(rig.scene_text().contains("Health"));
    let got = rig
        .run(
            "scene.component.get",
            &[("id", text("ent_light")), ("component", text("Health"))],
        )
        .unwrap();
    assert_eq!(
        got.value.field("value").and_then(|v| v.field("hp")),
        Some(&Value::UInt(5))
    );
    let set = rig
        .run(
            "scene.component.set",
            &[
                ("id", text("ent_light")),
                ("component", text("Health")),
                ("field", text("regen")),
                ("value", Value::Float(0.5)),
            ],
        )
        .unwrap();
    let got = rig
        .run(
            "scene.component.get",
            &[("id", text("ent_light")), ("component", text("Health"))],
        )
        .unwrap();
    assert_eq!(
        got.value.field("value").and_then(|v| v.field("regen")),
        Some(&Value::Float(0.5))
    );
    let after_set = rig.scene_text();
    let removed = rig
        .run(
            "scene.component.remove",
            &[("id", text("ent_light")), ("component", text("Health"))],
        )
        .unwrap();
    assert!(!rig.scene_text().contains("Health"));
    rig.undo(&rig.ana.clone(), removed.undo.as_deref().unwrap())
        .unwrap();
    assert_eq!(rig.scene_text(), after_set);
    rig.undo(&rig.ana.clone(), set.undo.as_deref().unwrap())
        .unwrap();
    rig.undo(&rig.ana.clone(), added.undo.as_deref().unwrap())
        .unwrap();
    assert_eq!(rig.scene_text(), start, "three undos, the exact text");
    assert!(rig.scene_text().contains("// above it"), "comments stay");
}

#[test]
fn component_commands_validate_against_the_registered_schema() {
    let mut rig = Rig::new();
    let start = rig.scene_text();
    let add = |rig: &mut Rig, component: &str, value: Value| {
        rig.run(
            "scene.component.add",
            &[
                ("id", text("ent_light")),
                ("component", text(component)),
                ("value", value),
            ],
        )
    };
    let unknown = add(&mut rig, "Nothing", obj(&[]));
    assert_eq!(code(&unknown), "ATL-PROJECT-0021");
    let message = unknown.unwrap_err().to_string();
    assert!(
        message.contains("Health") && message.contains("Tag"),
        "valid names listed: {message}"
    );
    let bad_field = add(&mut rig, "Health", obj(&[("mana", Value::Int(1))]));
    assert_eq!(code(&bad_field), "ATL-PROJECT-0014");
    let message = bad_field.unwrap_err().to_string();
    assert!(
        message.contains("hp") && message.contains("regen"),
        "valid fields listed: {message}"
    );
    assert_eq!(
        code(&add(&mut rig, "Health", obj(&[("hp", text("many"))]))),
        "ATL-PROJECT-0014"
    );
    assert_eq!(
        code(&add(&mut rig, "Health", Value::Int(3))),
        "ATL-PROJECT-0014"
    );
    assert_eq!(
        code(&rig.run(
            "scene.component.add",
            &[("id", text("ent_nope")), ("component", text("Tag"))]
        )),
        "ATL-PROJECT-0012"
    );
    assert_eq!(rig.scene_text(), start, "refusals change nothing");
    add(&mut rig, "Tag", obj(&[("label", text("lamp"))])).unwrap();
    assert_eq!(
        code(&add(&mut rig, "Tag", obj(&[]))),
        "ATL-PROJECT-0014",
        "twice"
    );
    let set_bad = |rig: &mut Rig, field: &str, value: Value| {
        rig.run(
            "scene.component.set",
            &[
                ("id", text("ent_light")),
                ("component", text("Tag")),
                ("field", text(field)),
                ("value", value),
            ],
        )
    };
    assert_eq!(
        code(&set_bad(&mut rig, "label", Value::Int(1))),
        "ATL-PROJECT-0014"
    );
    assert_eq!(
        code(&set_bad(&mut rig, "colour", text("red"))),
        "ATL-PROJECT-0014"
    );
    assert_eq!(
        code(&rig.run(
            "scene.component.set",
            &[
                ("id", text("ent_floor1")),
                ("component", text("Tag")),
                ("field", text("label")),
                ("value", text("x"))
            ]
        )),
        "ATL-PROJECT-0014",
        "the entity has no such component yet"
    );
    assert_eq!(
        code(&rig.run(
            "scene.component.remove",
            &[("id", text("ent_floor1")), ("component", text("Tag"))]
        )),
        "ATL-PROJECT-0014"
    );
    assert_eq!(
        code(&rig.run(
            "scene.component.get",
            &[("id", text("ent_floor1")), ("component", text("Nothing"))]
        )),
        "ATL-PROJECT-0021"
    );
}

#[test]
fn the_new_commands_have_the_right_tiers_and_are_remote() {
    let rig = Rig::new();
    for (id, tier, undoable) in [
        ("scene.entity.duplicate", Tier::Edit, true),
        ("scene.entity.move", Tier::Edit, true),
        ("scene.component.add", Tier::Edit, true),
        ("scene.component.remove", Tier::Edit, true),
        ("scene.component.set", Tier::Edit, true),
        ("scene.component.get", Tier::Read, false),
        ("scene.changes", Tier::Read, false),
        ("scene.claim", Tier::Edit, false),
        ("scene.release", Tier::Edit, false),
        ("scene.claims", Tier::Read, false),
        ("scene.redo", Tier::Edit, true),
    ] {
        let spec = rig
            .d
            .spec(id)
            .unwrap_or_else(|| panic!("{id} is not registered"));
        assert_eq!(
            (spec.tier, spec.remote, spec.undoable),
            (tier, true, undoable),
            "{id}"
        );
    }
    assert!(SCENE.contains("ent_floor1"));
}

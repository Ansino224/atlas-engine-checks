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

/// Without its field a component goes; with it only that value does, and what is around it stays.
#[test]
fn component_remove_takes_one_field_out() {
    let mut rig = Rig::new();
    let args = |field: &str| {
        [
            ("id", text("ent_light")),
            ("component", text("Health")),
            ("field", text(field)),
        ]
    };
    let value = obj(&[("hp", Value::Int(4)), ("regen", Value::Float(0.5))]);
    let add = [
        ("id", text("ent_light")),
        ("component", text("Health")),
        ("value", value),
    ];
    rig.run("scene.component.add", &add).unwrap();
    let before = rig.scene_text();
    let done = rig.run("scene.component.remove", &args("hp")).unwrap();
    let after = rig.scene_text();
    assert!(!after.contains("hp: 4"), "{after}");
    assert!(after.contains("regen: 0.5"), "{after}");
    assert!(after.contains("// above it"), "comments stay");
    let twice = rig.run("scene.component.remove", &args("hp"));
    assert_eq!(code(&twice), "ATL-PROJECT-0014");
    rig.run("scene.component.remove", &args("regen")).unwrap();
    assert!(rig.scene_text().contains("Health"), "it stays, empty");
    let last = rig.d.latest_undo(&rig.ana).unwrap();
    rig.undo(&rig.ana.clone(), &last).unwrap();
    rig.undo(&rig.ana.clone(), done.undo.as_deref().unwrap())
        .unwrap();
    assert_eq!(rig.scene_text(), before, "one undo each, the exact text");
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
        ("scene.entity.references", Tier::Read, false),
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

/// A door with links of every kind to its lever and its post, and a group of both.
const GATE: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_gate1\", name: \"Gate\", Group: { primary: \"ent_door1\" } },
    { id: \"ent_door1\", name: \"Door\", Door: { lever: { ref: \"ent_lever1\" }, spare: { ref: \"\" }, sound: { ref: \"sounds/open.wav\" }, note: \"ent_lever1\", waves: [ { from: { ref: \"ent_lever1\" }, count: 2 } ] }, Joint: { kind: \"hinge\", other: \"ent_post1\" } },
    { id: \"ent_post1\", name: \"Post\" },
    { id: \"ent_lever1\", name: \"Lever\" },
    { id: \"ent_eye01\", name: \"Eye\", CameraFollow: { target: \"ent_door1\" } },
  ],
  relations: [
    { kind: \"parent\", from: \"ent_door1\", to: \"ent_gate1\" },
    { kind: \"parent\", from: \"ent_post1\", to: \"ent_gate1\" },
    { kind: \"owns\", from: \"ent_lever1\", to: \"ent_door1\" },
  ],
}
";

fn ids(items: &[&str]) -> Value {
    Value::List(items.iter().map(|i| text(i)).collect())
}

fn link(id: &str) -> Value {
    obj(&[("ref", text(id))])
}

/// The value of `component.field` of the entity.
fn held(rig: &mut Rig, id: &str, component: &str, field: &str) -> Value {
    let got = rig.run("scene.get", &[("id", text(id))]).unwrap();
    let fields = got.value.field("fields").unwrap();
    let component = fields.field(component).expect(component);
    component.field(field).expect(field).clone()
}

#[test]
fn a_copied_door_names_the_copied_lever() {
    let mut rig = Rig::with_scene(GATE);
    let before = rig.scene_text();
    // The order given does not matter: copies come in file order.
    let done = rig
        .run(
            "scene.entity.duplicate",
            &[("ids", ids(&["ent_lever1", "ent_door1"]))],
        )
        .unwrap();
    let copied = texts(&done.value, "copied");
    assert_eq!(copied.len(), 2);
    assert_eq!(texts(&done.value, "roots"), copied);
    assert_eq!(done.value.field("id"), Some(&text(&copied[0])));
    let [door, lever] = [&copied[0], &copied[1]];
    assert_eq!(name_of(&mut rig, door), "Door (2)");
    assert_eq!(name_of(&mut rig, lever), "Lever (2)");
    let order = find_ids(&mut rig);
    let expected = [
        "ent_gate1",
        "ent_door1",
        door,
        "ent_post1",
        "ent_lever1",
        lever,
        "ent_eye01",
    ];
    assert_eq!(order, expected, "each copy right after its original");
    assert_eq!(held(&mut rig, door, "Door", "lever"), link(lever));
    let wave = obj(&[("from", link(lever)), ("count", Value::UInt(2))]);
    assert_eq!(
        held(&mut rig, door, "Door", "waves"),
        Value::List(vec![wave]),
        "at any depth"
    );
    assert_eq!(held(&mut rig, door, "Door", "spare"), link(""));
    let sound = held(&mut rig, door, "Door", "sound");
    assert_eq!(sound, link("sounds/open.wav"));
    assert_eq!(
        held(&mut rig, door, "Door", "note"),
        text("ent_lever1"),
        "a plain text that happens to be an id is not a link"
    );
    let post = held(&mut rig, door, "Joint", "other");
    assert_eq!(post, text("ent_post1"), "the post was not copied");
    assert_eq!(
        held(&mut rig, "ent_door1", "Door", "lever"),
        link("ent_lever1"),
        "the original keeps its lever"
    );
    let scene = rig.session().scene(crate::scene_rig::SCENE_PATH).unwrap();
    let made: Vec<(&str, &str, &str)> = scene.index.relations[3..]
        .iter()
        .map(|r| (r.kind.as_str(), r.from.as_str(), r.to.as_str()))
        .collect();
    assert_eq!(
        made,
        [
            ("owns", lever.as_str(), door.as_str()),
            ("parent", door.as_str(), "ent_gate1"),
        ],
        "the relation between the two chosen ones is copied too"
    );
    rig.undo(&rig.ana.clone(), done.undo.as_deref().unwrap())
        .unwrap();
    assert_eq!(rig.scene_text(), before, "one undo takes both back");
}

#[test]
fn a_door_copied_alone_keeps_its_lever() {
    let mut rig = Rig::with_scene(GATE);
    let done = rig
        .run("scene.entity.duplicate", &[("id", text("ent_door1"))])
        .unwrap();
    let door = texts(&done.value, "copied")[0].clone();
    assert_eq!(held(&mut rig, &door, "Door", "lever"), link("ent_lever1"));
    assert_eq!(held(&mut rig, &door, "Joint", "other"), text("ent_post1"));
}

#[test]
fn a_duplicated_joint_holds_the_copied_post() {
    let mut rig = Rig::with_scene(GATE);
    let done = rig
        .run(
            "scene.entity.duplicate",
            &[("ids", ids(&["ent_eye01", "ent_gate1"]))],
        )
        .unwrap();
    let copied = texts(&done.value, "copied");
    let [gate, door, post, eye] = [&copied[0], &copied[1], &copied[2], &copied[3]];
    assert_eq!(texts(&done.value, "roots"), [gate.clone(), eye.clone()]);
    assert_eq!(held(&mut rig, door, "Joint", "other"), text(post));
    assert_eq!(held(&mut rig, door, "Joint", "kind"), text("hinge"));
    assert_eq!(held(&mut rig, gate, "Group", "primary"), text(door));
    assert_eq!(held(&mut rig, eye, "CameraFollow", "target"), text(door));
    assert_eq!(held(&mut rig, door, "Door", "lever"), link("ent_lever1"));
}

#[test]
fn an_entity_given_twice_or_under_another_is_duplicated_once() {
    let mut rig = Rig::with_scene(GATE);
    let done = rig
        .run(
            "scene.entity.duplicate",
            &[("ids", ids(&["ent_post1", "ent_gate1", "ent_gate1"]))],
        )
        .unwrap();
    assert_eq!(texts(&done.value, "copied").len(), 3);
    assert_eq!(texts(&done.value, "roots").len(), 1);
}

#[test]
fn siblings_of_one_name_duplicated_together_get_two_names() {
    let mut rig = Rig::new();
    let (a, b) = (rig.create("Lamp"), rig.create("Lamp"));
    let done = rig
        .run("scene.entity.duplicate", &[("ids", ids(&[&a, &b]))])
        .unwrap();
    let copied = texts(&done.value, "copied");
    assert_eq!(name_of(&mut rig, &copied[0]), "Lamp (2)");
    assert_eq!(name_of(&mut rig, &copied[1]), "Lamp (3)");
}

#[test]
fn duplicate_takes_one_of_id_and_ids_and_refuses_what_is_missing() {
    let mut rig = Rig::with_scene(GATE);
    let before = rig.scene_text();
    let both = [("id", text("ent_post1")), ("ids", ids(&["ent_door1"]))];
    for (args, expected) in [
        (vec![], "ATL-PROJECT-0014"),
        (both.to_vec(), "ATL-PROJECT-0014"),
        (vec![("ids", ids(&[]))], "ATL-PROJECT-0014"),
        (
            vec![("ids", ids(&["ent_door1", "ent_gone1"]))],
            "ATL-PROJECT-0012",
        ),
    ] {
        let refused = rig.run("scene.entity.duplicate", &args);
        assert_eq!(code(&refused), expected, "{args:?}");
    }
    assert_eq!(rig.scene_text(), before);
    let bob = rig.bob.clone();
    rig.run_as(
        &bob,
        "scene.claim",
        &[("id", text("ent_lever1")), ("ms", Value::Int(60_000))],
    )
    .unwrap();
    let claimed = rig.run(
        "scene.entity.duplicate",
        &[("ids", ids(&["ent_post1", "ent_lever1"]))],
    );
    assert_eq!(code(&claimed), "ATL-PROJECT-0018");
}

#[test]
fn references_lists_script_and_engine_fields_that_name_an_entity() {
    let mut rig = Rig::with_scene(GATE);
    let revision = rig.revision();
    let mut named = |id: &str| -> Vec<(String, String)> {
        let got = rig
            .run("scene.entity.references", &[("id", text(id))])
            .unwrap();
        let Some(Value::List(rows)) = got.value.field("references") else {
            panic!("no list: {:?}", got.value);
        };
        let count = i64::try_from(rows.len()).unwrap();
        assert_eq!(got.value.field("count"), Some(&Value::Int(count)));
        let part = |row: &Value, name: &str| match row.field(name) {
            Some(Value::Str(s)) => s.clone(),
            other => panic!("{name}: {other:?}"),
        };
        rows.iter()
            .map(|row| (part(row, "id"), part(row, "path")))
            .collect()
    };
    let at = |id: &str, path: &str| (id.to_owned(), path.to_owned());
    assert_eq!(
        named("ent_lever1"),
        [
            at("ent_door1", "Door.lever"),
            at("ent_door1", "Door.waves[0].from"),
        ],
        "not the plain text `note`, not the relation"
    );
    assert_eq!(
        named("ent_door1"),
        [
            at("ent_gate1", "Group.primary"),
            at("ent_eye01", "CameraFollow.target"),
        ]
    );
    assert_eq!(named("ent_post1"), [at("ent_door1", "Joint.other")]);
    assert!(named("ent_eye01").is_empty());
    assert_eq!(named("Lever").len(), 2, "by its name too");
    assert_eq!(rig.revision(), revision, "a read");
    let missing = rig.run("scene.entity.references", &[("id", text("ent_gone1"))]);
    assert_eq!(code(&missing), "ATL-PROJECT-0012");
}

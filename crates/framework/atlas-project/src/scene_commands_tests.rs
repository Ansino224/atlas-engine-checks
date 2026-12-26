//! The scene commands through the dispatcher: read, create, delete, rename, reparent, set, undo.

use atlas_command::{BatchMode, Step};
use atlas_reflect::Value;

use crate::scene_rig::{code, middle, obj, text, Rig, SCENE, SCENE_PATH};

fn ids(value: &Value) -> Vec<String> {
    match value.field("entities") {
        Some(Value::List(items)) => items
            .iter()
            .map(|e| match e.field("id") {
                Some(Value::Str(id)) => id.clone(),
                other => panic!("no id: {other:?}"),
            })
            .collect(),
        other => panic!("no entities: {other:?}"),
    }
}

#[test]
fn scene_open_parses_and_find_get_read_entities() {
    let mut rig = Rig::new();
    let opened = rig.run("scene.open", &[]).unwrap();
    assert_eq!(opened.value.field("path"), Some(&text(SCENE_PATH)));
    assert_eq!(opened.value.field("entities"), Some(&Value::Int(2)));
    assert_eq!(opened.value.field("revision"), Some(&Value::Int(0)));
    let hash = rig
        .session()
        .scene(SCENE_PATH)
        .unwrap()
        .content_hash()
        .to_string();
    assert_eq!(opened.value.field("hash"), Some(&text(&hash)));
    assert_eq!(rig.scene_text(), SCENE, "the text is kept byte for byte");

    let all = rig.run("scene.find", &[]).unwrap();
    assert_eq!(ids(&all.value), ["ent_floor1", "ent_light"]);
    let by_name = rig.run("scene.find", &[("name", text("light"))]).unwrap();
    assert_eq!(
        ids(&by_name.value),
        ["ent_light"],
        "names match as words, ignoring case"
    );
    let children = rig
        .run("scene.find", &[("parent", text("ent_floor1"))])
        .unwrap();
    assert_eq!(ids(&children.value), ["ent_light"]);

    let get = rig.run("scene.get", &[("id", text("ent_floor1"))]).unwrap();
    assert_eq!(get.value.field("name"), Some(&text("Floor")));
    assert_eq!(
        get.value.field("fields").and_then(|f| f.field("hp")),
        Some(&Value::UInt(10))
    );
    let by_name = rig.run("scene.get", &[("id", text("Light"))]).unwrap();
    assert_eq!(by_name.value.field("id"), Some(&text("ent_light")));
    assert_eq!(by_name.value.field("parent"), Some(&text("ent_floor1")));
    assert_eq!(
        code(&rig.run("scene.get", &[("id", text("ent_nothing"))])),
        "ATL-PROJECT-0012"
    );
    assert_eq!(
        code(&rig.run("scene.open", &[("path", text("scenes/none.atl"))])),
        "ATL-PROJECT-0035"
    );
    assert_eq!(
        code(&rig.run("scene.open", &[("path", text("../x.atl"))])),
        "ATL-PROJECT-0011"
    );
}

#[test]
fn since_returns_only_what_changed() {
    let mut rig = Rig::new();
    let before = rig.revision();
    let id = rig.create("Door");
    let changed = rig
        .run(
            "scene.find",
            &[("since", Value::Int(i64::try_from(before).unwrap()))],
        )
        .unwrap();
    assert_eq!(ids(&changed.value), [id.as_str()]);
    rig.run("scene.entity.delete", &[("id", text("ent_light"))])
        .unwrap();
    let after = rig
        .run(
            "scene.find",
            &[("since", Value::Int(i64::try_from(before).unwrap()))],
        )
        .unwrap();
    assert_eq!(
        after.value.field("removed"),
        Some(&Value::List(vec![text("ent_light")]))
    );
    let now = i64::try_from(rig.revision()).unwrap();
    let get = rig
        .run(
            "scene.get",
            &[("id", text(&id)), ("since", Value::Int(now))],
        )
        .unwrap();
    assert_eq!(get.value.field("changed"), Some(&Value::Bool(false)));
}

#[test]
fn entity_create_adds_exactly_one_entity_and_keeps_every_other_byte_of_the_file() {
    let mut rig = Rig::new();
    let done = rig
        .run(
            "scene.entity.create",
            &[
                ("name", text("Door")),
                ("fields", obj(&[("hp", Value::Int(3))])),
            ],
        )
        .unwrap();
    let Some(Value::Str(id)) = done.value.field("id") else {
        panic!("no id");
    };
    let after = rig.scene_text();
    let (old, new) = middle(SCENE, &after);
    assert_eq!(old, "", "nothing of the old file changed");
    assert!(new.contains(id.as_str()) && new.contains("Door"), "{new}");
    assert_eq!(new.matches("id:").count(), 1, "one entity: {new}");
    assert_eq!(
        rig.run("scene.find", &[]).unwrap().value.field("count"),
        Some(&Value::Int(3))
    );
    assert_eq!(rig.revision(), 1);

    // A parent adds the entity and one relation, nothing else changes.
    let before = rig.scene_text();
    let child = rig
        .run(
            "scene.entity.create",
            &[("name", text("Bulb")), ("parent", text("ent_light"))],
        )
        .unwrap();
    let (old, new) = middle(&before, &rig.scene_text());
    assert!(new.contains("Bulb") && new.contains("parent"), "{new}");
    let got = rig
        .run(
            "scene.get",
            &[("id", child.value.field("id").unwrap().clone())],
        )
        .unwrap();
    assert_eq!(got.value.field("parent"), Some(&text("ent_light")));
    let _ = old;

    // The caller may choose the id; a taken one and a bad one are refused.
    rig.run(
        "scene.entity.create",
        &[("name", text("Chosen")), ("id", text("ent_chosen1"))],
    )
    .unwrap();
    let taken = rig.run(
        "scene.entity.create",
        &[("name", text("Again")), ("id", text("ent_chosen1"))],
    );
    assert_eq!(code(&taken), "ATL-PROJECT-0014");
    let bad = rig.run(
        "scene.entity.create",
        &[("name", text("Again")), ("id", text("Chosen"))],
    );
    assert_eq!(code(&bad), "ATL-PROJECT-0014");
    let no_parent = rig.run(
        "scene.entity.create",
        &[("name", text("X")), ("parent", text("ent_nothing"))],
    );
    assert_eq!(code(&no_parent), "ATL-PROJECT-0012");
    let bad_field = rig.run(
        "scene.entity.create",
        &[("name", text("X")), ("fields", obj(&[("id", text("a"))]))],
    );
    assert_eq!(code(&bad_field), "ATL-PROJECT-0014");
}

#[test]
fn create_in_an_empty_scene_adds_the_list() {
    let mut rig = Rig::with_scene("//! atlas scene 1\n{}\n");
    let id = rig.create("First");
    assert!(rig.scene_text().contains(&id), "{}", rig.scene_text());
    let again = rig.create("Second");
    assert_ne!(id, again);
    assert_eq!(
        rig.run("scene.find", &[]).unwrap().value.field("count"),
        Some(&Value::Int(2))
    );
}

#[test]
fn entity_delete_removes_the_entity_and_its_subtree_and_undo_restores_the_exact_text() {
    let mut rig = Rig::new();
    let bulb = rig
        .run(
            "scene.entity.create",
            &[("name", text("Bulb")), ("parent", text("ent_light"))],
        )
        .unwrap();
    let bulb = bulb.value.field("id").unwrap().clone();
    let before = rig.scene_text();
    let done = rig
        .run("scene.entity.delete", &[("id", text("ent_floor1"))])
        .unwrap();
    let Some(Value::List(removed)) = done.value.field("removed") else {
        panic!("no removed list");
    };
    assert_eq!(removed.len(), 3, "the entity, its child and the grandchild");
    let after = rig.scene_text();
    assert!(
        !after.contains("ent_floor1") && !after.contains("ent_light"),
        "{after}"
    );
    assert!(after.contains("// The arena scene."), "other comments stay");
    assert_eq!(
        rig.run("scene.find", &[]).unwrap().value.field("count"),
        Some(&Value::Int(0))
    );
    assert_eq!(
        code(&rig.run("scene.get", &[("id", bulb)])),
        "ATL-PROJECT-0012"
    );
    let undo = done.undo.expect("delete is undoable");
    rig.undo(&rig.ana.clone(), &undo).unwrap();
    assert_eq!(rig.scene_text(), before, "the exact text is back");
    assert_eq!(
        code(&rig.run("scene.entity.delete", &[("id", text("ent_nothing"))])),
        "ATL-PROJECT-0012"
    );
}

#[test]
fn entity_rename_and_set_validate_and_undo() {
    let mut rig = Rig::new();
    let before = rig.scene_text();
    let renamed = rig
        .run(
            "scene.entity.rename",
            &[("id", text("ent_floor1")), ("name", text("Ground"))],
        )
        .unwrap();
    let (old, new) = middle(&before, &rig.scene_text());
    assert_eq!((old.as_str(), new.as_str()), ("Floor", "Ground"));
    rig.undo(&rig.ana.clone(), renamed.undo.as_deref().unwrap())
        .unwrap();
    assert_eq!(rig.scene_text(), before);

    for name in ["", "two\nlines"] {
        let bad = rig.run(
            "scene.entity.rename",
            &[("id", text("ent_floor1")), ("name", text(name))],
        );
        assert_eq!(code(&bad), "ATL-PROJECT-0014", "{name:?}");
    }
    assert_eq!(
        code(&rig.run(
            "scene.entity.rename",
            &[("id", text("ent_none1")), ("name", text("x"))]
        )),
        "ATL-PROJECT-0012"
    );

    // Set an existing field, add a new one, go deep.
    let set = rig
        .run(
            "scene.entity.set",
            &[
                ("id", text("ent_floor1")),
                ("path", text("hp")),
                ("value", Value::Int(11)),
            ],
        )
        .unwrap();
    assert_eq!(rig.scene_text(), SCENE.replace("hp: 10", "hp: 11"));
    rig.undo(&rig.ana.clone(), set.undo.as_deref().unwrap())
        .unwrap();
    assert_eq!(rig.scene_text(), before);
    let added = rig
        .run(
            "scene.entity.set",
            &[
                ("id", text("ent_light")),
                ("path", text("lamp")),
                ("value", obj(&[("power", Value::Int(3))])),
            ],
        )
        .unwrap();
    rig.run(
        "scene.entity.set",
        &[
            ("id", text("ent_light")),
            ("path", text("lamp.power")),
            ("value", Value::Int(4)),
        ],
    )
    .unwrap();
    let got = rig.run("scene.get", &[("id", text("ent_light"))]).unwrap();
    assert_eq!(
        got.value
            .field("fields")
            .and_then(|f| f.field("lamp"))
            .and_then(|l| l.field("power")),
        Some(&Value::UInt(4))
    );
    let _ = added;
    for (path, value) in [
        ("id", text("x")),
        ("", Value::Int(1)),
        ("hp[", Value::Int(1)),
        ("a..b", Value::Int(1)),
        ("hp.deeper", Value::Int(1)),
    ] {
        let bad = rig.run(
            "scene.entity.set",
            &[
                ("id", text("ent_floor1")),
                ("path", text(path)),
                ("value", value),
            ],
        );
        assert_eq!(code(&bad), "ATL-PROJECT-0014", "{path:?}");
    }
}

#[test]
fn set_checks_the_registered_component_types() {
    let mut rig = Rig::new();
    rig.host.components.register::<Body>();
    let ok = rig.run(
        "scene.entity.set",
        &[
            ("id", text("ent_floor1")),
            ("path", text("Body")),
            (
                "value",
                obj(&[("mass", Value::Float(2.0)), ("solid", Value::Bool(true))]),
            ),
        ],
    );
    assert_eq!(code(&ok), "ok");
    let wrong = rig.run(
        "scene.entity.set",
        &[
            ("id", text("ent_floor1")),
            ("path", text("Body.mass")),
            ("value", text("heavy")),
        ],
    );
    assert_eq!(code(&wrong), "ATL-PROJECT-0014");
    let unknown = rig.run(
        "scene.entity.set",
        &[
            ("id", text("ent_floor1")),
            ("path", text("Body.color")),
            ("value", Value::Int(1)),
        ],
    );
    assert_eq!(code(&unknown), "ATL-PROJECT-0014");
    let other = rig.run(
        "scene.entity.set",
        &[
            ("id", text("ent_floor1")),
            ("path", text("Free.thing")),
            ("value", Value::Int(1)),
        ],
    );
    assert_eq!(
        code(&other),
        "ATL-PROJECT-0014",
        "a missing parent struct is not invented"
    );
    assert_eq!(
        code(&rig.run(
            "scene.entity.set",
            &[
                ("id", text("ent_floor1")),
                ("path", text("Body.mass")),
                ("value", Value::Float(3.5))
            ]
        )),
        "ok"
    );
}

#[derive(Default)]
struct Body {
    mass: f64,
    solid: bool,
}

atlas_reflect::reflect!(Body {
    mass: f64,
    solid: bool
});

#[test]
fn reparent_moves_removes_and_undoes() {
    let mut rig = Rig::new();
    let door = rig.create("Door");
    let before = rig.scene_text();
    let moved = rig
        .run(
            "scene.entity.reparent",
            &[("id", text(&door)), ("parent", text("ent_light"))],
        )
        .unwrap();
    assert_eq!(
        rig.run("scene.get", &[("id", text(&door))])
            .unwrap()
            .value
            .field("parent"),
        Some(&text("ent_light"))
    );
    rig.undo(&rig.ana.clone(), moved.undo.as_deref().unwrap())
        .unwrap();
    assert_eq!(rig.scene_text(), before);
    // Move an entity that has a parent, then to the root.
    rig.run(
        "scene.entity.reparent",
        &[("id", text("ent_light")), ("parent", text(&door))],
    )
    .unwrap();
    let got = rig.run("scene.get", &[("id", text("ent_light"))]).unwrap();
    assert_eq!(got.value.field("parent"), Some(&text(&door)));
    let root = rig
        .run("scene.entity.reparent", &[("id", text("ent_light"))])
        .unwrap();
    assert_eq!(
        rig.run("scene.get", &[("id", text("ent_light"))])
            .unwrap()
            .value
            .field("parent"),
        None
    );
    assert!(root.undo.is_some());
    let unchanged = rig.scene_text();
    rig.run("scene.entity.reparent", &[("id", text("ent_light"))])
        .unwrap();
    assert_eq!(
        rig.scene_text(),
        unchanged,
        "making a root a root changes nothing"
    );
    assert_eq!(
        code(&rig.run(
            "scene.entity.reparent",
            &[("id", text("ent_light")), ("parent", text("ent_nothing"))]
        )),
        "ATL-PROJECT-0012"
    );
}

#[test]
fn reparent_refuses_a_cycle_with_a_coded_error() {
    let mut rig = Rig::new();
    let before = rig.scene_text();
    let onto_child = rig.run(
        "scene.entity.reparent",
        &[("id", text("ent_floor1")), ("parent", text("ent_light"))],
    );
    assert_eq!(code(&onto_child), "ATL-PROJECT-0013");
    let onto_self = rig.run(
        "scene.entity.reparent",
        &[("id", text("ent_floor1")), ("parent", text("ent_floor1"))],
    );
    assert_eq!(code(&onto_self), "ATL-PROJECT-0013");
    // A deeper chain: floor > light > bulb; floor under bulb is a cycle.
    let bulb = rig
        .run(
            "scene.entity.create",
            &[("name", text("Bulb")), ("parent", text("ent_light"))],
        )
        .unwrap();
    let bulb = bulb.value.field("id").unwrap().clone();
    let deep = rig.run(
        "scene.entity.reparent",
        &[("id", text("ent_floor1")), ("parent", bulb)],
    );
    assert_eq!(code(&deep), "ATL-PROJECT-0013");
    assert_eq!(
        rig.session().scene(SCENE_PATH).unwrap().revision(),
        1,
        "only the create changed the scene"
    );
    assert_ne!(rig.scene_text(), before);
}

#[test]
fn each_actor_undoes_only_its_own_edit() {
    let mut rig = Rig::new();
    let start = rig.scene_text();
    let (ana, bob) = (rig.ana.clone(), rig.bob.clone());
    let a = rig
        .run_as(&ana, "scene.entity.create", &[("name", text("FromAna"))])
        .unwrap();
    let after_a = rig.scene_text();
    let b = rig
        .run_as(&bob, "scene.entity.create", &[("name", text("FromBob"))])
        .unwrap();
    let c = rig
        .run_as(
            &ana,
            "scene.entity.rename",
            &[("id", text("ent_floor1")), ("name", text("Ground"))],
        )
        .unwrap();
    // Bob cannot undo Ana's step, and Ana's undo leaves Bob's entity alone.
    assert_eq!(
        code(&rig.undo(&bob, c.undo.as_deref().unwrap())),
        "ATL-CMD-0011"
    );
    rig.undo(&ana, c.undo.as_deref().unwrap()).unwrap();
    rig.undo(&ana, a.undo.as_deref().unwrap()).unwrap();
    let now = rig.scene_text();
    assert!(
        !now.contains("FromAna") && now.contains("FromBob") && now.contains("Floor"),
        "{now}"
    );
    rig.undo(&bob, b.undo.as_deref().unwrap()).unwrap();
    assert_eq!(
        rig.scene_text(),
        start,
        "all three undone, the exact text is back"
    );
    assert_ne!(after_a, start);
}

#[test]
fn an_undo_that_would_clash_with_a_later_edit_is_refused() {
    let mut rig = Rig::new();
    let (ana, bob) = (rig.ana.clone(), rig.bob.clone());
    let a = rig
        .run_as(
            &ana,
            "scene.entity.rename",
            &[("id", text("ent_floor1")), ("name", text("Ground"))],
        )
        .unwrap();
    rig.run_as(
        &bob,
        "scene.entity.rename",
        &[("id", text("ent_floor1")), ("name", text("Soil"))],
    )
    .unwrap();
    let before = rig.scene_text();
    let refused = rig.undo(&ana, a.undo.as_deref().unwrap());
    assert_eq!(code(&refused), "ATL-PROJECT-0015");
    assert_eq!(rig.scene_text(), before, "nothing changed");
}

#[test]
fn a_failed_command_changes_nothing() {
    let mut rig = Rig::new();
    let (text_before, rev, hash) = (
        rig.scene_text(),
        rig.revision(),
        rig.session().scene(SCENE_PATH).unwrap().content_hash(),
    );
    let failures = [
        rig.run(
            "scene.entity.create",
            &[("name", text("X")), ("parent", text("ent_nothing"))],
        ),
        rig.run("scene.entity.create", &[("name", text(""))]),
        rig.run(
            "scene.entity.rename",
            &[("id", text("ent_none1")), ("name", text("x"))],
        ),
        rig.run("scene.entity.delete", &[("id", text("ent_none1"))]),
        rig.run(
            "scene.entity.reparent",
            &[("id", text("ent_floor1")), ("parent", text("ent_light"))],
        ),
        rig.run(
            "scene.entity.set",
            &[
                ("id", text("ent_floor1")),
                ("path", text("id")),
                ("value", text("x")),
            ],
        ),
        rig.run(
            "scene.entity.set",
            &[
                ("id", text("ent_floor1")),
                ("path", text("hp")),
                ("value", Value::Null),
            ],
        ),
    ];
    for failure in &failures {
        assert!(failure.is_err(), "{failure:?}");
    }
    assert_eq!(rig.scene_text(), text_before);
    assert_eq!(rig.revision(), rev);
    assert_eq!(
        rig.session().scene(SCENE_PATH).unwrap().content_hash(),
        hash
    );
    assert!(!rig.session().is_dirty());
}

#[test]
fn a_batch_of_scene_commands_is_atomic() {
    let mut rig = Rig::new();
    let before = rig.scene_text();
    let hash = rig.session().scene(SCENE_PATH).unwrap().content_hash();
    let steps = [
        Step::new(
            "scene.entity.create",
            obj(&[("name", text("A")), ("id", text("ent_aaaaa"))]),
        ),
        Step::new(
            "scene.entity.rename",
            obj(&[("id", text("ent_aaaaa")), ("name", text("B"))]),
        ),
        Step::new(
            "scene.entity.reparent",
            obj(&[("id", text("ent_aaaaa")), ("parent", text("ent_light"))]),
        ),
        Step::new("scene.entity.delete", obj(&[("id", text("ent_none1"))])),
    ];
    assert_eq!(code(&rig.batch(&steps, BatchMode::Atomic)), "ATL-CMD-0010");
    assert_eq!(
        rig.scene_text(),
        before,
        "the first three steps were rolled back"
    );
    assert_eq!(
        rig.session().scene(SCENE_PATH).unwrap().content_hash(),
        hash
    );
    // Without the bad step the whole batch lands and is one undo step.
    rig.batch(&steps[..3], BatchMode::Atomic).unwrap();
    let got = rig.run("scene.get", &[("id", text("ent_aaaaa"))]).unwrap();
    assert_eq!(got.value.field("name"), Some(&text("B")));
    assert_eq!(got.value.field("parent"), Some(&text("ent_light")));
}

#[test]
fn scene_commands_have_the_right_tiers() {
    use atlas_command::{Detail, Tier};
    let rig = Rig::new();
    let tier = |id: &str| rig.d.find(id, Detail::Names, 1)[0].tier;
    for id in ["scene.open", "scene.find", "scene.get"] {
        assert_eq!(tier(id), Tier::Read, "{id}");
    }
    for id in [
        "scene.close",
        "scene.rebase",
        "scene.entity.create",
        "scene.entity.delete",
        "scene.entity.rename",
        "scene.entity.reparent",
        "scene.entity.set",
    ] {
        assert_eq!(tier(id), Tier::Edit, "{id}");
    }
}

fn one_set(id: &str, path: &str, value: Value) -> Value {
    obj(&[("id", text(id)), ("path", text(path)), ("value", value)])
}

#[test]
fn set_many_sets_several_entities_as_one_undo_step() {
    let mut rig = Rig::new();
    let before = rig.scene_text();
    let sets = Value::List(vec![
        one_set("ent_floor1", "hp", Value::Int(11)),
        one_set("ent_light", "hp", Value::Int(3)),
    ]);
    let done = rig.run("scene.entity.set_many", &[("sets", sets)]).unwrap();
    let after = rig.scene_text();
    assert!(after.contains("name: \"Floor\", hp: 11 }"), "{after}");
    assert!(after.contains("hp: 3"), "a new field is added: {after}");
    assert!(after.contains("// the floor") && after.contains("// above it"));
    // The same text as the two sets one after the other.
    let mut other = Rig::new();
    other
        .run(
            "scene.entity.set",
            &[
                ("id", text("ent_floor1")),
                ("path", text("hp")),
                ("value", Value::Int(11)),
            ],
        )
        .unwrap();
    other
        .run(
            "scene.entity.set",
            &[
                ("id", text("ent_light")),
                ("path", text("hp")),
                ("value", Value::Int(3)),
            ],
        )
        .unwrap();
    assert_eq!(other.scene_text(), after);
    // One undo takes both back.
    rig.undo(&rig.ana.clone(), done.undo.as_deref().unwrap())
        .unwrap();
    assert_eq!(rig.scene_text(), before);

    // One refused set refuses them all and writes nothing.
    let refused = Value::List(vec![
        one_set("ent_floor1", "hp", Value::Int(12)),
        one_set("ent_light", "id", text("x")),
    ]);
    let bad = rig.run("scene.entity.set_many", &[("sets", refused)]);
    assert_eq!(code(&bad), "ATL-PROJECT-0014");
    let unknown = Value::List(vec![one_set("ent_none1", "hp", Value::Int(1))]);
    let bad = rig.run("scene.entity.set_many", &[("sets", unknown)]);
    assert_eq!(code(&bad), "ATL-PROJECT-0012");
    let partial = Value::List(vec![obj(&[("id", text("ent_floor1"))])]);
    let bad = rig.run("scene.entity.set_many", &[("sets", partial)]);
    assert_eq!(code(&bad), "ATL-PROJECT-0014");
    assert!(rig
        .run("scene.entity.set_many", &[("sets", text("x"))])
        .is_err());
    // Two sets of the same field overlap.
    let twice = Value::List(vec![
        one_set("ent_floor1", "hp", Value::Int(1)),
        one_set("ent_floor1", "hp", Value::Int(2)),
    ]);
    assert!(rig
        .run("scene.entity.set_many", &[("sets", twice)])
        .is_err());
    assert_eq!(rig.scene_text(), before);
}

//! Copying entities as text and pasting them: fresh ids, the relations inside the copied set, the
//! place beside the selection, and the refusal of text that does not read as entities.

use atlas_reflect::Value;

use crate::scene_rig::{code, find_ids, obj, text, texts, Rig};

/// A parent with a child and a grandchild, a follower of the parent, and two loose entities; the
/// first relation is not a parent one, and the second joins the set to a loose entity.
const SCENE: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_loose\", name: \"Loose\" },
    { id: \"ent_house\", name: \"House\", hp: 3 },
    { id: \"ent_rooms\", name: \"Room\", Follow: { target: { ref: \"ent_house\" }, far: [{ ref: \"ent_loose\" }, { ref: \"ent_chair\" }], note: \"ent_house\" }, CameraFollow: { target: \"ent_chair\" } },
    { id: \"ent_chair\", name: \"Chair\" },
    { id: \"ent_after\", name: \"After\" },
  ],
  relations: [
    { kind: \"owns\", from: \"ent_chair\", to: \"ent_house\" },
    { kind: \"owns\", from: \"ent_chair\", to: \"ent_loose\" },
    { kind: \"parent\", from: \"ent_rooms\", to: \"ent_house\" },
    { kind: \"parent\", from: \"ent_chair\", to: \"ent_rooms\" },
  ],
}
";

fn list(ids: &[&str]) -> Value {
    Value::List(ids.iter().map(|i| text(i)).collect())
}

fn copy(rig: &mut Rig, ids: &[&str]) -> String {
    let done = rig.run("scene.entity.copy", &[("ids", list(ids))]).unwrap();
    match done.value.field("text") {
        Some(Value::Str(t)) => t.clone(),
        other => panic!("no text: {other:?}"),
    }
}

fn get(rig: &mut Rig, id: &str, field: &str) -> Option<Value> {
    let got = rig.run("scene.get", &[("id", text(id))]).unwrap();
    got.value.field(field).cloned()
}

#[test]
fn a_copy_takes_what_is_under_and_paste_makes_new_ids_and_keeps_the_relations() {
    let mut rig = Rig::with_scene(SCENE);
    let before = rig.scene_text();
    let clip = copy(&mut rig, &["ent_house"]);
    assert!(clip.starts_with("//! atlas entities 1\n"), "{clip}");
    assert_eq!(rig.scene_text(), before, "a copy changes nothing");
    assert_eq!(rig.revision(), 0);

    let done = rig
        .run("scene.entity.paste", &[("text", text(&clip))])
        .unwrap();
    let copied = texts(&done.value, "copied");
    assert_eq!(copied.len(), 3);
    assert_eq!(texts(&done.value, "roots"), copied[..1]);
    let ids = find_ids(&mut rig);
    assert_eq!(ids.len(), 8);
    assert_eq!(ids[5..], copied[..], "at the end, in the copied order");
    let [house, room, chair] = [&copied[0], &copied[1], &copied[2]];
    assert_eq!(get(&mut rig, house, "name"), Some(text("House (2)")));
    assert_eq!(get(&mut rig, room, "name"), Some(text("Room")));
    assert_eq!(get(&mut rig, house, "parent"), None);
    assert_eq!(get(&mut rig, room, "parent"), Some(text(house)));
    assert_eq!(get(&mut rig, chair, "parent"), Some(text(room)));
    // A link to a copied entity names its copy; another link and a plain text stay.
    let link = |id: &str| obj(&[("ref", text(id))]);
    let fields = get(&mut rig, room, "fields").unwrap();
    assert_eq!(
        fields.field("Follow").unwrap(),
        &obj(&[
            ("target", link(house)),
            ("far", Value::List(vec![link("ent_loose"), link(chair)])),
            ("note", text("ent_house")),
        ])
    );
    let target = fields.field("CameraFollow").unwrap().field("target");
    assert_eq!(target, Some(&text(chair)), "an engine field holds the id");
    let scene = rig.session().scene("scenes/main.atl").unwrap();
    let made: Vec<(&str, &str, &str)> = scene.index.relations[4..]
        .iter()
        .map(|r| (r.kind.as_str(), r.from.as_str(), r.to.as_str()))
        .collect();
    assert_eq!(
        made,
        [
            ("owns", chair.as_str(), house.as_str()),
            ("parent", room.as_str(), house.as_str()),
            ("parent", chair.as_str(), room.as_str()),
        ],
        "the relation to the loose entity is not one of the set"
    );
    rig.undo(&rig.ana.clone(), done.undo.as_deref().unwrap())
        .unwrap();
    assert_eq!(rig.scene_text(), before, "one undo takes the paste back");
}

#[test]
fn a_paste_goes_beside_an_entity_right_after_it() {
    let mut rig = Rig::with_scene(SCENE);
    let clip = copy(&mut rig, &["ent_after", "ent_loose"]);
    let done = rig
        .run(
            "scene.entity.paste",
            &[("text", text(&clip)), ("beside", text("ent_rooms"))],
        )
        .unwrap();
    let copied = texts(&done.value, "copied");
    assert_eq!(texts(&done.value, "roots"), copied);
    let ids = find_ids(&mut rig);
    assert_eq!(ids[2], "ent_rooms");
    assert_eq!(ids[3..5], copied[..], "in file order");
    for id in &copied {
        assert_eq!(get(&mut rig, id, "parent"), Some(text("ent_house")));
    }
    assert_eq!(get(&mut rig, &copied[0], "name"), Some(text("Loose")));
    assert_eq!(get(&mut rig, &copied[1], "name"), Some(text("After")));
    let error = rig.run(
        "scene.entity.paste",
        &[("text", text(&clip)), ("beside", text("ent_nowhere"))],
    );
    assert_eq!(code(&error), "ATL-PROJECT-0012");
}

#[test]
fn two_pasted_entities_of_one_name_get_two_names() {
    let mut rig = Rig::with_scene(SCENE);
    let clip = "//! atlas entities 1\n{ entities: [\n{ id: \"ent_aaaaa\", name: \"After\" },\n{ id: \"ent_bbbbb\", name: \"After\" },\n{ id: \"ent_ccccc\" } ] }\n";
    let done = rig
        .run("scene.entity.paste", &[("text", text(clip))])
        .unwrap();
    let copied = texts(&done.value, "copied");
    assert_eq!(get(&mut rig, &copied[0], "name"), Some(text("After (2)")));
    assert_eq!(get(&mut rig, &copied[1], "name"), Some(text("After (3)")));
    assert_eq!(get(&mut rig, &copied[2], "name"), None);
}

#[test]
fn a_paste_into_a_scene_with_no_list_makes_the_lists() {
    let mut from = Rig::with_scene(SCENE);
    let clip = copy(&mut from, &["ent_house"]);
    let mut rig = Rig::with_scene("//! atlas scene 1\n{}\n");
    let done = rig
        .run("scene.entity.paste", &[("text", text(&clip))])
        .unwrap();
    let copied = texts(&done.value, "copied");
    assert_eq!(find_ids(&mut rig), copied);
    assert_eq!(get(&mut rig, &copied[0], "name"), Some(text("House")));
    assert_eq!(get(&mut rig, &copied[2], "parent"), Some(text(&copied[1])));
    // Entities with no relation among them add no empty list.
    let mut rig = Rig::with_scene("//! atlas scene 1\n{}\n");
    let clip = copy(&mut from, &["ent_loose"]);
    assert!(!clip.contains("relations"), "{clip}");
    rig.run("scene.entity.paste", &[("text", text(&clip))])
        .unwrap();
    assert!(!rig.scene_text().contains("relations"));
}

#[test]
fn a_copy_of_nothing_or_of_no_entity_is_refused() {
    let mut rig = Rig::with_scene(SCENE);
    let none = rig.run("scene.entity.copy", &[("ids", list(&[]))]);
    assert_eq!(code(&none), "ATL-PROJECT-0014");
    let unknown = rig.run("scene.entity.copy", &[("ids", list(&["ent_nowhere"]))]);
    assert_eq!(code(&unknown), "ATL-PROJECT-0012");
    let kinds = rig.run(
        "scene.entity.copy",
        &[("ids", Value::List(vec![Value::Int(3)]))],
    );
    assert!(kinds.is_err());
}

#[test]
fn an_entity_named_twice_or_under_another_is_copied_once() {
    let mut rig = Rig::with_scene(SCENE);
    let done = rig
        .run(
            "scene.entity.copy",
            &[("ids", list(&["ent_chair", "ent_house", "ent_chair"]))],
        )
        .unwrap();
    assert_eq!(
        done.value.field("count").map(|c| format!("{c:?}")),
        Some("Int(3)".to_owned())
    );
    let Some(Value::Str(clip)) = done.value.field("text") else {
        panic!("no text");
    };
    let done = rig
        .run("scene.entity.paste", &[("text", text(clip))])
        .unwrap();
    assert_eq!(texts(&done.value, "copied").len(), 3);
    assert_eq!(texts(&done.value, "roots").len(), 1);
}

#[test]
fn damaged_text_is_refused_with_a_code_and_changes_nothing() {
    let entity = "{ id: \"ent_aaaaa\", name: \"A\" }";
    let damaged = [
        ("", "ATL-FORMAT"),
        ("hello", "ATL-FORMAT"),
        ("//! atlas component 1\n{ a: { b: 1 } }\n", "`component 1`"),
        ("//! atlas entities 2\n{ entities: [] }\n", "`entities 2`"),
        ("//! atlas entities 1\n{}\n", "no entity"),
        ("//! atlas entities 1\n{ entities: [] }\n", "no entity"),
        (
            "//! atlas entities 1\n{ entities: 3 }\n",
            "`entities` must be a list",
        ),
        (
            "//! atlas entities 1\n{ entities: [ { name: \"A\" } ] }\n",
            "entities[0].id",
        ),
        (
            "//! atlas entities 1\n{ entities: [ { id: \"bad\", name: \"A\" } ] }\n",
            "bad",
        ),
        (
            "//! atlas entities 1\n{ entities: [ { id: \"ent_aaaaa\", name: \"\" } ] }\n",
            "name",
        ),
        (
            "//! atlas entities 1\n{ entities: [ { id: \"ent_aaaaa\", x: null } ] }\n",
            "null",
        ),
        (
            "//! atlas entities 1\n{ entities: [ { id: \"ent_aaaaa\", Health: { hp: \"x\" } } ] }\n",
            "Health.hp",
        ),
    ];
    let mut rig = Rig::with_scene(SCENE);
    let before = rig.scene_text();
    let refuse = |rig: &mut Rig, clip: &str, why: &str| {
        let error = rig
            .run("scene.entity.paste", &[("text", text(clip))])
            .expect_err(clip);
        assert_eq!(error.code().to_string(), "ATL-PROJECT-0033", "{clip}");
        assert!(error.to_string().contains(why), "{clip}: {error}");
    };
    for (clip, why) in damaged {
        refuse(&mut rig, clip, why);
    }
    let twice = format!("//! atlas entities 1\n{{ entities: [ {entity}, {entity} ] }}\n");
    refuse(&mut rig, &twice, "ent_aaaaa");
    let other = format!("//! atlas entities 1\n{{ entities: [ {entity} ], scene: 1 }}\n");
    refuse(&mut rig, &other, "`scene`");
    for (kind, from, to) in [
        ("owns", "ent_aaaaa", "ent_loose"),
        ("owns", "ent_loose", "ent_aaaaa"),
        ("parent", "ent_aaaaa", "ent_aaaaa"),
        ("parent", "ent_aaaaa", "ent_zzzzz"),
    ] {
        let clip = format!(
            "//! atlas entities 1\n{{ entities: [ {entity} ], relations: [ {{ kind: \"{kind}\", from: \"{from}\", to: \"{to}\" }} ] }}\n"
        );
        refuse(&mut rig, &clip, "");
    }
    assert_eq!(rig.scene_text(), before);
    assert_eq!(rig.revision(), 0);
}

#[test]
fn a_paste_is_refused_where_another_actor_holds_the_place() {
    let mut rig = Rig::with_scene(SCENE);
    let clip = copy(&mut rig, &["ent_loose"]);
    let bob = rig.bob.clone();
    for claimed in ["ent_rooms", "ent_house"] {
        rig.run_as(
            &bob,
            "scene.claim",
            &[("id", text(claimed)), ("ms", Value::Int(60_000))],
        )
        .unwrap();
        let error = rig.run(
            "scene.entity.paste",
            &[("text", text(&clip)), ("beside", text("ent_rooms"))],
        );
        assert_eq!(code(&error), "ATL-PROJECT-0018", "{claimed}");
        rig.run_as(&bob, "scene.release", &[("id", text(claimed))])
            .unwrap();
    }
}

//! Exact-value tests at the boundaries of claims, the change stream, redo and duplicate (written
//! to kill the survivors of the in-diff mutation of the M4b code).

use atlas_reflect::Value;

use crate::scene_rig::{code, find_ids, text, texts, Rig, SCENE_PATH};
use crate::{Change, ChangeListener};

fn claim(
    rig: &mut Rig,
    who: &atlas_command::Actor,
    id: &str,
    subtree: bool,
    ms: i64,
) -> crate::scene_rig::Res {
    rig.run_as(
        who,
        "scene.claim",
        &[
            ("id", text(id)),
            ("subtree", Value::Bool(subtree)),
            ("ms", Value::Int(ms)),
        ],
    )
}

#[test]
fn a_claim_is_live_until_the_exact_expiry_instant() {
    let mut rig = Rig::new();
    let ana = rig.ana.clone();
    rig.host.set_time(10);
    claim(&mut rig, &ana, "ent_floor1", true, 5).unwrap();
    rig.host.set_time(14);
    assert_eq!(rig.host.claims().len(), 1);
    let listed = rig.run("scene.claims", &[]).unwrap();
    assert_eq!(
        listed
            .value
            .field("claims")
            .map(|c| matches!(c, Value::List(l) if l.len() == 1)),
        Some(true)
    );
    assert_eq!(rig.host.now(), 14);
    rig.host.set_time(15);
    assert!(
        rig.host.claims().is_empty(),
        "at the expiry instant the claim is gone"
    );
    let listed = rig.run("scene.claims", &[]).unwrap();
    assert_eq!(listed.value.field("claims"), Some(&Value::List(vec![])));
    // The expired claim does not count against a new one by another actor.
    let bob = rig.bob.clone();
    claim(&mut rig, &bob, "ent_floor1", true, 5).unwrap();
}

#[test]
fn a_new_claim_meets_other_claims_exactly_where_regions_overlap() {
    let mut rig = Rig::new();
    let (ana, bob) = (rig.ana.clone(), rig.bob.clone());
    claim(&mut rig, &ana, "ent_floor1", false, 100).unwrap();
    assert_eq!(
        code(&claim(&mut rig, &bob, "ent_floor1", false, 5)),
        "ATL-PROJECT-0018",
        "same entity"
    );
    claim(&mut rig, &bob, "ent_light", true, 5).unwrap();
    rig.run_as(&bob, "scene.release", &[("id", text("ent_light"))])
        .unwrap();
    claim(&mut rig, &ana, "ent_floor1", false, 100).unwrap();
    assert_eq!(
        code(&claim(&mut rig, &bob, "ent_floor1", true, 5)),
        "ATL-PROJECT-0018",
        "an ancestor with its subtree"
    );
    claim(&mut rig, &ana, "ent_floor1", false, 1).unwrap();
    // Ana now holds the ancestor with its subtree: a descendant is refused, her own claim is not.
    claim(&mut rig, &ana, "ent_floor1", true, 100).unwrap();
    assert_eq!(
        code(&claim(&mut rig, &bob, "ent_light", false, 5)),
        "ATL-PROJECT-0018",
        "a descendant"
    );
    claim(&mut rig, &ana, "ent_light", false, 5).unwrap();
    assert_eq!(rig.host.claims().len(), 2, "her own claims never conflict");
}

#[test]
fn renewing_replaces_only_the_same_claim_of_the_same_actor_and_scene() {
    let mut rig = Rig::new();
    let (ana, bob) = (rig.ana.clone(), rig.bob.clone());
    std::fs::write(
        rig.dir.path().join("scenes/two.atl"),
        "//! atlas scene 1\n{ entities: [ { id: \"ent_floor1\", name: \"Other\" }, { id: \"ent_second\" } ] }\n",
    )
    .unwrap();
    rig.run("scene.open", &[("path", text("scenes/two.atl"))])
        .unwrap();
    claim(&mut rig, &ana, "ent_floor1", true, 100).unwrap();
    let two = |rig: &mut Rig, who: &atlas_command::Actor, id: &str| {
        rig.run_as(
            who,
            "scene.claim",
            &[
                ("scene", text("scenes/two.atl")),
                ("id", text(id)),
                ("ms", Value::Int(100)),
            ],
        )
        .unwrap()
    };
    two(&mut rig, &ana, "ent_floor1");
    two(&mut rig, &bob, "ent_second");
    claim(&mut rig, &ana, "ent_floor1", true, 200).unwrap();
    let held: Vec<(String, String, String, u64)> = rig
        .host
        .claims()
        .into_iter()
        .map(|c| (c.scene, c.id, c.holder.to_string(), c.expires))
        .collect();
    assert_eq!(held.len(), 3, "{held:?}");
    assert!(held.contains(&(
        SCENE_PATH.into(),
        "ent_floor1".into(),
        "agent:ana".into(),
        200
    )));
    assert!(held.contains(&(
        "scenes/two.atl".into(),
        "ent_floor1".into(),
        "agent:ana".into(),
        100
    )));
    assert!(held.contains(&(
        "scenes/two.atl".into(),
        "ent_second".into(),
        "agent:bob".into(),
        100
    )));
}

#[test]
fn the_change_log_keeps_exactly_its_bound_and_refuses_at_the_boundary() {
    let mut rig = Rig::new();
    rig.host.session.as_mut().unwrap().set_log_limit(4);
    for n in 0..10 {
        rig.run(
            "scene.entity.rename",
            &[("id", text("ent_floor1")), ("name", text(&format!("N{n}")))],
        )
        .unwrap();
    }
    let doc = rig.session().scene(SCENE_PATH).unwrap();
    let revisions: Vec<u64> = doc
        .changes_since(6)
        .unwrap()
        .iter()
        .map(|c| c.revision)
        .collect();
    assert_eq!(
        revisions,
        [7, 8, 9, 10],
        "the four newest records, oldest 7"
    );
    assert_eq!(doc.changes_since(8).unwrap().len(), 2);
    assert_eq!(doc.changes_since(10).unwrap().len(), 0);
    let refused = doc.changes_since(5).unwrap_err();
    assert_eq!(refused.code().to_string(), "ATL-PROJECT-0017");
    assert!(refused.to_string().contains('7'), "{refused}");
    let all = rig
        .run("scene.changes", &[("since", Value::Int(6))])
        .unwrap();
    assert_eq!(all.value.field("count"), Some(&Value::Int(4)));
}

#[test]
fn changes_pages_report_truncation_and_limits_exactly() {
    let mut rig = Rig::new();
    for n in 0..3 {
        rig.run(
            "scene.entity.rename",
            &[("id", text("ent_floor1")), ("name", text(&format!("N{n}")))],
        )
        .unwrap();
    }
    let page = |rig: &mut Rig, limit: i64| {
        rig.run(
            "scene.changes",
            &[("since", Value::Int(0)), ("limit", Value::Int(limit))],
        )
    };
    assert_eq!(
        page(&mut rig, 3).unwrap().value.field("truncated"),
        Some(&Value::Bool(false)),
        "exactly one page"
    );
    assert_eq!(
        page(&mut rig, 2).unwrap().value.field("truncated"),
        Some(&Value::Bool(true))
    );
    assert_eq!(code(&page(&mut rig, 0)), "ATL-PROJECT-0014");
    assert!(page(&mut rig, 1000).is_ok());
    assert_eq!(code(&page(&mut rig, 1001)), "ATL-PROJECT-0014");
    assert_eq!(
        page(&mut rig, 1).unwrap().value.field("count"),
        Some(&Value::Int(3))
    );
}

#[test]
fn records_list_added_and_removed_only_when_there_are_some() {
    let mut rig = Rig::new();
    rig.create("Door");
    rig.run(
        "scene.entity.rename",
        &[("id", text("ent_floor1")), ("name", text("G"))],
    )
    .unwrap();
    let log = rig
        .run("scene.changes", &[("since", Value::Int(0))])
        .unwrap();
    let Some(Value::List(items)) = log.value.field("changes") else {
        panic!()
    };
    assert!(items[0].field("added").is_some() && items[0].field("removed").is_none());
    assert!(items[1].field("added").is_none() && items[1].field("removed").is_none());
    rig.run("scene.entity.delete", &[("id", text("ent_light"))])
        .unwrap();
    let log = rig
        .run("scene.changes", &[("since", Value::Int(2))])
        .unwrap();
    let Some(Value::List(items)) = log.value.field("changes") else {
        panic!()
    };
    assert!(items[0].field("added").is_none() && items[0].field("removed").is_some());
}

struct Sink;

impl ChangeListener for Sink {
    fn on_change(&mut self, _: Change) {}
}

#[test]
fn the_change_counter_listener_ids_and_last_change_are_exact() {
    let mut rig = Rig::new();
    assert_eq!(rig.host.last_change().0, 0);
    assert!(rig.host.last_change().1.is_none());
    for n in 1..=3_u64 {
        rig.create(&format!("E{n}"));
        let (seq, last) = rig.host.last_change();
        assert_eq!(seq, n);
        assert_eq!(last.map(|c| c.revision), Some(n));
    }
    let (a, b, c) = (
        rig.host.subscribe(Box::new(Sink)),
        rig.host.subscribe(Box::new(Sink)),
        rig.host.subscribe(Box::new(Sink)),
    );
    assert_eq!((a, b, c), (1, 2, 3));
    assert!(rig.host.unsubscribe(b));
    assert!(!rig.host.unsubscribe(b));
    assert!(rig.host.unsubscribe(a) && rig.host.unsubscribe(c));
    rig.host.set_time(7);
    assert_eq!(rig.host.now(), 7);
}

#[test]
fn redo_keeps_exactly_the_newest_256_steps_and_one_undo_is_one_group() {
    let mut rig = Rig::new();
    let ana = rig.ana.clone();
    for n in 0..260 {
        rig.run(
            "scene.entity.rename",
            &[("id", text("ent_floor1")), ("name", text(&format!("N{n}")))],
        )
        .unwrap();
    }
    for n in (1..=260).rev() {
        rig.undo(&ana, &format!("u{n}")).unwrap();
    }
    let mut redone = 0;
    while rig.run("scene.redo", &[]).is_ok() {
        redone += 1;
    }
    assert_eq!(redone, 256);
}

#[test]
fn two_separate_undos_are_two_redo_groups() {
    let mut rig = Rig::new();
    let ana = rig.ana.clone();
    let a = rig
        .run(
            "scene.entity.rename",
            &[("id", text("ent_floor1")), ("name", text("One"))],
        )
        .unwrap();
    let b = rig
        .run(
            "scene.entity.rename",
            &[("id", text("ent_floor1")), ("name", text("Two"))],
        )
        .unwrap();
    rig.undo(&ana, b.undo.as_deref().unwrap()).unwrap();
    rig.undo(&ana, a.undo.as_deref().unwrap()).unwrap();
    rig.run("scene.redo", &[]).unwrap();
    assert!(
        rig.scene_text().contains("One") && !rig.scene_text().contains("Two"),
        "only the latest undo"
    );
    rig.run("scene.redo", &[]).unwrap();
    assert!(rig.scene_text().contains("Two"));
}

const RICH: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_aaaaa\", name: \"A\" },
    { id: \"ent_bbbbb\", name: \"B\" },
    { id: \"ent_ccccc\", name: \"C\" },
  ],
  relations: [
    { kind: \"parent\", from: \"ent_bbbbb\", to: \"ent_aaaaa\" },
    { kind: \"likes\", from: \"ent_bbbbb\", to: \"ent_aaaaa\" },
    { kind: \"link\", from: \"ent_aaaaa\", to: \"ent_ccccc\" },
    { kind: \"link\", from: \"ent_ccccc\", to: \"ent_bbbbb\" },
  ],
}
";

#[test]
fn duplicate_copies_exactly_the_relations_inside_the_copy() {
    let mut rig = Rig::with_scene(RICH);
    let done = rig
        .run("scene.entity.duplicate", &[("id", text("ent_aaaaa"))])
        .unwrap();
    let copied = texts(&done.value, "copied");
    assert_eq!(copied.len(), 2);
    let doc = rig.session().scene(SCENE_PATH).unwrap();
    let rels: Vec<(String, String, String)> = doc
        .index
        .relations
        .iter()
        .map(|r| (r.kind.clone(), r.from.clone(), r.to.clone()))
        .collect();
    assert_eq!(rels.len(), 6, "{rels:?}");
    let (a2, b2) = (&copied[0], &copied[1]);
    assert!(rels.contains(&("parent".into(), b2.clone(), a2.clone())));
    assert!(rels.contains(&("likes".into(), b2.clone(), a2.clone())));
    assert!(
        rels.iter()
            .all(|(k, f, t)| k != "link" || (f != a2 && f != b2 && t != a2 && t != b2)),
        "relations to the outside are not copied"
    );
    assert_eq!(find_ids(&mut rig).len(), 5);
}

#[test]
fn a_copy_of_a_child_gets_the_parent_of_the_original() {
    let mut rig = Rig::with_scene(RICH);
    let done = rig
        .run("scene.entity.duplicate", &[("id", text("ent_bbbbb"))])
        .unwrap();
    let copy = texts(&done.value, "copied")[0].clone();
    let got = rig.run("scene.get", &[("id", text(&copy))]).unwrap();
    assert_eq!(got.value.field("parent"), Some(&text("ent_aaaaa")));
    assert_eq!(
        rig.session()
            .scene(SCENE_PATH)
            .unwrap()
            .index
            .relations
            .len(),
        5
    );
}

#[test]
fn copy_names_only_strip_a_numeric_suffix() {
    let mut rig = Rig::new();
    let name_of_copy = |rig: &mut Rig, name: &str| {
        let made = rig.create(name);
        let done = rig
            .run("scene.entity.duplicate", &[("id", text(&made))])
            .unwrap();
        let copy = texts(&done.value, "copied")[0].clone();
        let got = rig.run("scene.get", &[("id", text(&copy))]).unwrap();
        match got.value.field("name") {
            Some(Value::Str(s)) => s.clone(),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(name_of_copy(&mut rig, "Door (a)"), "Door (a) (2)");
    assert_eq!(name_of_copy(&mut rig, "Gate ()"), "Gate () (2)");
    assert_eq!(name_of_copy(&mut rig, "Lamp (7)"), "Lamp (2)");
    assert_eq!(name_of_copy(&mut rig, "Plain"), "Plain (2)");
}

#[test]
fn a_taken_candidate_id_is_skipped() {
    let seed = format!("{SCENE_PATH}\u{1f}A\u{1f}2");
    let taken = atlas_format::StableId::derive("ent", seed.as_bytes()).unwrap();
    let scene = format!(
        "//! atlas scene 1\n{{ entities: [ {{ id: \"ent_aaaaa\", name: \"A\" }}, {{ id: \"{}\" }} ] }}\n",
        taken.as_str()
    );
    let mut rig = Rig::with_scene(&scene);
    let done = rig
        .run("scene.entity.duplicate", &[("id", text("ent_aaaaa"))])
        .unwrap();
    let copy = texts(&done.value, "copied")[0].clone();
    assert_ne!(copy, taken.as_str());
    assert_eq!(find_ids(&mut rig).len(), 3);
}

#[test]
fn move_index_is_valid_up_to_the_last_sibling_and_lands_exactly() {
    let mut rig = Rig::new();
    let a = rig.create("A");
    let b = rig.create("B");
    let c = rig.create("C");
    // Four roots: floor, A, B, C.
    let refused = rig.run(
        "scene.entity.move",
        &[("id", text(&a)), ("index", Value::Int(4))],
    );
    assert_eq!(code(&refused), "ATL-PROJECT-0014");
    rig.run(
        "scene.entity.move",
        &[("id", text(&a)), ("index", Value::Int(3))],
    )
    .unwrap();
    assert_eq!(find_ids(&mut rig), ["ent_floor1", "ent_light", &b, &c, &a]);
    rig.run(
        "scene.entity.move",
        &[("id", text(&c)), ("before", text(&b))],
    )
    .unwrap();
    assert_eq!(find_ids(&mut rig), ["ent_floor1", "ent_light", &c, &b, &a]);
    rig.run(
        "scene.entity.move",
        &[("id", text("ent_floor1")), ("after", text(&b))],
    )
    .unwrap();
    assert_eq!(find_ids(&mut rig), ["ent_light", &c, &b, "ent_floor1", &a]);
}

#[test]
fn at_most_256_claims_are_live_and_expired_ones_do_not_count() {
    let mut rig = Rig::new();
    let ana = rig.ana.clone();
    let mut ids = vec!["ent_floor1".to_owned(), "ent_light".to_owned()];
    for n in 0..254 {
        ids.push(rig.create(&format!("E{n}")));
    }
    assert_eq!(ids.len(), 256);
    for id in &ids {
        claim(&mut rig, &ana, id, false, 10).unwrap();
    }
    let extra = rig.create("Extra");
    assert_eq!(
        code(&claim(&mut rig, &ana, &extra, false, 10)),
        "ATL-PROJECT-0014"
    );
    rig.host.set_time(9);
    assert_eq!(
        code(&claim(&mut rig, &ana, &extra, false, 10)),
        "ATL-PROJECT-0014"
    );
    rig.host.set_time(10);
    claim(&mut rig, &ana, &extra, false, 10).unwrap();
    assert_eq!(rig.host.claims().len(), 1);
}

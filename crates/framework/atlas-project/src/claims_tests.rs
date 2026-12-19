//! Claims: an actor holds an entity or a subtree for a time given as input; another actor's
//! mutating command on it is refused; reads never are; claims are not in the scene text.

use atlas_reflect::Value;

use crate::scene_rig::{code, text, Rig};

fn claim(rig: &mut Rig, who: &str, id: &str, subtree: bool, ms: i64) -> crate::scene_rig::Res {
    let actor = if who == "ana" {
        rig.ana.clone()
    } else {
        rig.bob.clone()
    };
    rig.run_as(
        &actor,
        "scene.claim",
        &[
            ("id", text(id)),
            ("subtree", Value::Bool(subtree)),
            ("ms", Value::Int(ms)),
        ],
    )
}

fn rename(rig: &mut Rig, who: &str, id: &str, name: &str) -> crate::scene_rig::Res {
    let actor = if who == "ana" {
        rig.ana.clone()
    } else {
        rig.bob.clone()
    };
    rig.run_as(
        &actor,
        "scene.entity.rename",
        &[("id", text(id)), ("name", text(name))],
    )
}

#[test]
fn a_claimed_subtree_refuses_the_other_actor_and_names_holder_and_expiry() {
    let mut rig = Rig::new();
    claim(&mut rig, "ana", "ent_floor1", true, 500).unwrap();
    let refused = rename(&mut rig, "bob", "ent_floor1", "Mine");
    assert_eq!(code(&refused), "ATL-PROJECT-0018");
    let message = refused.unwrap_err().to_string();
    assert!(
        message.contains("agent:ana") && message.contains("500"),
        "{message}"
    );
    assert_eq!(
        code(&rename(&mut rig, "bob", "ent_light", "Mine")),
        "ATL-PROJECT-0018",
        "a child is in the subtree"
    );
    rename(&mut rig, "ana", "ent_light", "Lamp").unwrap();
    let other = rig.run_as(
        &rig.bob.clone(),
        "scene.entity.create",
        &[("name", text("Elsewhere"))],
    );
    assert!(other.is_ok(), "disjoint work is never blocked");
}

#[test]
fn a_single_entity_claim_leaves_the_children_free() {
    let mut rig = Rig::new();
    claim(&mut rig, "ana", "ent_floor1", false, 500).unwrap();
    assert_eq!(
        code(&rename(&mut rig, "bob", "ent_floor1", "x")),
        "ATL-PROJECT-0018"
    );
    rename(&mut rig, "bob", "ent_light", "free").unwrap();
}

#[test]
fn reads_are_never_blocked_and_claims_are_not_scene_text() {
    let mut rig = Rig::new();
    let (text_before, rev) = (rig.scene_text(), rig.revision());
    claim(&mut rig, "ana", "ent_floor1", true, 500).unwrap();
    assert_eq!((rig.scene_text(), rig.revision()), (text_before, rev));
    let bob = rig.bob.clone();
    rig.run_as(&bob, "scene.get", &[("id", text("ent_floor1"))])
        .unwrap();
    rig.run_as(&bob, "scene.find", &[]).unwrap();
    let list = rig.run_as(&bob, "scene.claims", &[]).unwrap();
    let Some(Value::List(items)) = list.value.field("claims") else {
        panic!("{:?}", list.value)
    };
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].field("holder"), Some(&text("agent:ana")));
    assert_eq!(items[0].field("expires"), Some(&Value::Int(500)));
}

#[test]
fn a_claim_expires_by_the_clock_it_was_given() {
    let mut rig = Rig::new();
    rig.host.set_time(1000);
    claim(&mut rig, "ana", "ent_floor1", true, 100).unwrap();
    rig.host.set_time(1099);
    assert_eq!(
        code(&rename(&mut rig, "bob", "ent_floor1", "x")),
        "ATL-PROJECT-0018"
    );
    rig.host.set_time(1100);
    rename(&mut rig, "bob", "ent_floor1", "x").unwrap();
    let list = rig.run("scene.claims", &[]).unwrap();
    assert_eq!(
        list.value.field("claims"),
        Some(&Value::List(vec![])),
        "expired claims are gone"
    );
}

#[test]
fn release_frees_the_target_and_only_the_holder_may_release() {
    let mut rig = Rig::new();
    claim(&mut rig, "ana", "ent_floor1", true, 500).unwrap();
    let bob = rig.bob.clone();
    let foreign = rig.run_as(&bob, "scene.release", &[("id", text("ent_floor1"))]);
    assert_eq!(code(&foreign), "ATL-PROJECT-0019");
    rig.run("scene.release", &[("id", text("ent_floor1"))])
        .unwrap();
    rename(&mut rig, "bob", "ent_floor1", "x").unwrap();
    assert_eq!(
        code(&rig.run("scene.release", &[("id", text("ent_floor1"))])),
        "ATL-PROJECT-0019"
    );
}

#[test]
fn overlapping_claims_are_refused_and_the_holder_can_renew() {
    let mut rig = Rig::new();
    claim(&mut rig, "ana", "ent_floor1", true, 500).unwrap();
    assert_eq!(
        code(&claim(&mut rig, "bob", "ent_light", false, 50)),
        "ATL-PROJECT-0018"
    );
    let renewed = claim(&mut rig, "ana", "ent_floor1", true, 900).unwrap();
    assert_eq!(renewed.value.field("expires"), Some(&Value::Int(900)));
    assert_eq!(
        code(&claim(&mut rig, "ana", "ent_nope", true, 10)),
        "ATL-PROJECT-0012"
    );
    assert_eq!(
        code(&claim(&mut rig, "ana", "ent_floor1", true, 0)),
        "ATL-PROJECT-0014"
    );
}

#[test]
fn every_kind_of_mutation_respects_a_foreign_claim() {
    let mut rig = Rig::new();
    let door = rig.create("Door");
    claim(&mut rig, "ana", "ent_floor1", true, 500).unwrap();
    let bob = rig.bob.clone();
    for (command, args) in [
        ("scene.entity.delete", vec![("id", text("ent_floor1"))]),
        (
            "scene.entity.create",
            vec![("name", text("x")), ("parent", text("ent_floor1"))],
        ),
        (
            "scene.entity.reparent",
            vec![("id", text(&door)), ("parent", text("ent_light"))],
        ),
        ("scene.entity.reparent", vec![("id", text("ent_light"))]),
        (
            "scene.entity.set",
            vec![
                ("id", text("ent_light")),
                ("path", text("hp")),
                ("value", Value::Int(1)),
            ],
        ),
        ("scene.entity.duplicate", vec![("id", text("ent_floor1"))]),
        (
            "scene.entity.move",
            vec![("id", text("ent_light")), ("index", Value::Int(0))],
        ),
        (
            "scene.component.add",
            vec![("id", text("ent_light")), ("component", text("Tag"))],
        ),
    ] {
        let before = rig.scene_text();
        assert_eq!(
            code(&rig.run_as(&bob, command, &args)),
            "ATL-PROJECT-0018",
            "{command}"
        );
        assert_eq!(rig.scene_text(), before, "{command} changed nothing");
    }
    // Deleting a parent of a claimed child is refused too.
    let mut rig = Rig::new();
    claim(&mut rig, "ana", "ent_light", false, 500).unwrap();
    let bob = rig.bob.clone();
    let refused = rig.run_as(&bob, "scene.entity.delete", &[("id", text("ent_floor1"))]);
    assert_eq!(code(&refused), "ATL-PROJECT-0018");
}

#[test]
fn an_undo_is_refused_while_another_actor_claims_what_it_would_change() {
    let mut rig = Rig::new();
    let ana = rig.ana.clone();
    let done = rename(&mut rig, "ana", "ent_floor1", "Ground").unwrap();
    claim(&mut rig, "bob", "ent_floor1", true, 500).unwrap();
    let before = rig.scene_text();
    assert_eq!(
        code(&rig.undo(&ana, done.undo.as_deref().unwrap())),
        "ATL-PROJECT-0018"
    );
    assert_eq!(rig.scene_text(), before);
}

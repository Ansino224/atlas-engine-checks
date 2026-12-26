//! Co-editing rules of CO3 (design co-editing-with-agents section 7): `expect_rev` on every scene
//! write, the agents' default of their last read, the person-wins rule, and the two claim scopes.

use atlas_command::Schema;
use atlas_reflect::Value;

use crate::scene_rig::{code, text, Rig};

/// Every scene write command with arguments that would succeed on the rig's scene, all about
/// `ent_floor1`.
fn floor_writes() -> Vec<(&'static str, Vec<(&'static str, Value)>)> {
    vec![
        (
            "scene.entity.rename",
            vec![("id", text("ent_floor1")), ("name", text("X"))],
        ),
        (
            "scene.entity.set",
            vec![
                ("id", text("ent_floor1")),
                ("path", text("hp")),
                ("value", Value::Int(3)),
            ],
        ),
        ("scene.entity.delete", vec![("id", text("ent_floor1"))]),
        ("scene.entity.duplicate", vec![("id", text("ent_floor1"))]),
        (
            "scene.entity.move",
            vec![("id", text("ent_floor1")), ("index", Value::Int(0))],
        ),
        (
            "scene.entity.create",
            vec![("name", text("Child")), ("parent", text("ent_floor1"))],
        ),
        (
            "scene.entity.reparent",
            vec![("id", text("ent_light")), ("parent", text("ent_floor1"))],
        ),
        (
            "scene.component.add",
            vec![("id", text("ent_floor1")), ("component", text("Tag"))],
        ),
    ]
}

fn with_rev(args: &[(&'static str, Value)], rev: i64) -> Vec<(&'static str, Value)> {
    let mut out = args.to_vec();
    out.push(("expect_rev", Value::Int(rev)));
    out
}

#[test]
fn stale_expect_rev_is_refused_with_collab_code() {
    let mut rig = Rig::new();
    let (ana, bob) = (rig.ana.clone(), rig.bob.clone());
    rig.run_as(
        &bob,
        "scene.entity.rename",
        &[("id", text("ent_floor1")), ("name", text("Bob"))],
    )
    .unwrap();
    for (command, args) in floor_writes() {
        let before = rig.scene_text();
        let refused = rig.run_as(&ana, command, &with_rev(&args, 0));
        assert_eq!(code(&refused), "ATL-COLLAB-0002", "{command}");
        let message = refused.unwrap_err().to_string();
        assert!(
            message.contains("ent_floor1")
                && message.contains("revision 1")
                && message.contains("expect_rev"),
            "{command}: {message}"
        );
        assert_eq!(
            rig.scene_text(),
            before,
            "{command}: a refusal changes nothing"
        );
    }
    // A revision the scene never had is a bad argument.
    let future = rig.run_as(
        &ana,
        "scene.entity.rename",
        &[
            ("id", text("ent_light")),
            ("name", text("L")),
            ("expect_rev", Value::Int(9)),
        ],
    );
    assert_eq!(code(&future), "ATL-PROJECT-0014");
    // The person's explicit expect_rev is honoured as well: it is the caller's own request.
    let studio = rig.studio.clone();
    let person = rig.run_as(
        &studio,
        "scene.entity.rename",
        &[
            ("id", text("ent_floor1")),
            ("name", text("S")),
            ("expect_rev", Value::Int(0)),
        ],
    );
    assert_eq!(code(&person), "ATL-COLLAB-0002");
    // Every scene write declares the argument; the reads and redo do not.
    for spec in rig.d.specs() {
        let Schema::Object(fields) = &spec.args else {
            continue;
        };
        let has = fields.iter().any(|f| f.name == "expect_rev" && !f.required);
        let write = spec.undoable && spec.id.starts_with("scene.") && spec.id != "scene.redo";
        assert_eq!(has, write, "{}", spec.id);
    }
}

#[test]
fn current_expect_rev_is_accepted() {
    let mut rig = Rig::new();
    let (ana, bob) = (rig.ana.clone(), rig.bob.clone());
    rig.run_as(
        &bob,
        "scene.entity.rename",
        &[("id", text("ent_floor1")), ("name", text("Bob"))],
    )
    .unwrap();
    let done = rig
        .run_as(
            &ana,
            "scene.entity.set",
            &[
                ("id", text("ent_floor1")),
                ("path", text("hp")),
                ("value", Value::Int(4)),
                ("expect_rev", Value::Int(1)),
            ],
        )
        .unwrap();
    assert_eq!(done.value.field("revision"), Some(&Value::Int(2)));
    // The check is per target: a revision older than the scene is fine for an untouched entity.
    rig.run_as(
        &ana,
        "scene.entity.rename",
        &[
            ("id", text("ent_light")),
            ("name", text("Lamp")),
            ("expect_rev", Value::Int(0)),
        ],
    )
    .unwrap();
    // The exact boundary: the target changed in revision 3; expect_rev 3 is current, 2 is stale.
    let at_two = rig.run_as(
        &bob,
        "scene.entity.rename",
        &[
            ("id", text("ent_light")),
            ("name", text("B")),
            ("expect_rev", Value::Int(2)),
        ],
    );
    assert_eq!(code(&at_two), "ATL-COLLAB-0002");
    rig.run_as(
        &bob,
        "scene.entity.rename",
        &[
            ("id", text("ent_light")),
            ("name", text("B")),
            ("expect_rev", Value::Int(3)),
        ],
    )
    .unwrap();
    assert_eq!(rig.revision(), 4);
}

#[test]
fn write_without_expect_rev_follows_design_default() {
    let mut rig = Rig::new();
    let (ana, bob, studio) = (rig.ana.clone(), rig.bob.clone(), rig.studio.clone());
    let rename = |id: &str, name: &str| vec![("id", text(id)), ("name", text(name))];
    // Off (the default of a host, such as the Studio): a write without expect_rev is not checked.
    rig.run_as(&bob, "scene.entity.rename", &rename("ent_floor1", "B1"))
        .unwrap();
    rig.run_as(&ana, "scene.entity.rename", &rename("ent_floor1", "A1"))
        .unwrap();
    // On (an MCP agent session): an agent is held to its last read of the scene.
    rig.host.set_expect_rev_default(true);
    rig.run_as(&ana, "scene.get", &[("id", text("ent_floor1"))])
        .unwrap();
    rig.run_as(&bob, "scene.entity.rename", &rename("ent_floor1", "B2"))
        .unwrap();
    let stale = rig.run_as(&ana, "scene.entity.rename", &rename("ent_floor1", "A2"));
    assert_eq!(
        code(&stale),
        "ATL-COLLAB-0002",
        "Bob changed it after Ana read it"
    );
    // Her own edits never make her stale, and disjoint targets never conflict.
    rig.run_as(&ana, "scene.entity.rename", &rename("ent_light", "A3"))
        .unwrap();
    rig.run_as(&ana, "scene.entity.rename", &rename("ent_light", "A4"))
        .unwrap();
    // A new read takes the change in; the write goes through.
    rig.run_as(&ana, "scene.find", &[]).unwrap();
    rig.run_as(&ana, "scene.entity.rename", &rename("ent_floor1", "A5"))
        .unwrap();
    // An explicit expect_rev replaces the default.
    rig.run_as(&bob, "scene.entity.rename", &rename("ent_floor1", "B3"))
        .unwrap();
    let rev = i64::try_from(rig.revision()).unwrap();
    let mut args = rename("ent_floor1", "A6");
    args.push(("expect_rev", Value::Int(rev)));
    rig.run_as(&ana, "scene.entity.rename", &args).unwrap();
    // The person never uses the default: the person wins.
    rig.run_as(&studio, "scene.find", &[]).unwrap();
    rig.run_as(&ana, "scene.entity.rename", &rename("ent_floor1", "A7"))
        .unwrap();
    rig.run_as(&studio, "scene.entity.rename", &rename("ent_floor1", "S1"))
        .unwrap();
    // A closed and reopened scene starts again: an old read no longer counts.
    rig.run_as(&ana, "project.save", &[]).unwrap();
    rig.run_as(&ana, "scene.close", &[]).unwrap();
    rig.run_as(&bob, "scene.open", &[]).unwrap();
    rig.run_as(&bob, "scene.entity.rename", &rename("ent_floor1", "B4"))
        .unwrap();
    rig.run_as(&ana, "scene.entity.rename", &rename("ent_light", "A8"))
        .unwrap();
}

#[test]
fn person_wins_rule_holds_where_designed() {
    let mut rig = Rig::new();
    let (ana, bob, studio) = (rig.ana.clone(), rig.bob.clone(), rig.studio.clone());
    rig.run_as(
        &studio,
        "scene.claim",
        &[("id", text("ent_floor1")), ("ms", Value::Int(1000))],
    )
    .unwrap();
    rig.host.set_time(400);
    let refused = rig.run_as(
        &ana,
        "scene.entity.rename",
        &[("id", text("ent_light")), ("name", text("Sun"))],
    );
    assert_eq!(
        code(&refused),
        "ATL-COLLAB-0001",
        "a person's claim covers the subtree"
    );
    let message = refused.unwrap_err().to_string();
    assert!(
        message.contains("person:studio") && message.contains("600"),
        "the holder and the retry_after of 600 ms: {message}"
    );
    // An agent's undo and claim meet the same rule; reads never do.
    assert_eq!(
        code(&rig.run_as(
            &ana,
            "scene.claim",
            &[("id", text("ent_light")), ("ms", Value::Int(10))]
        )),
        "ATL-COLLAB-0001"
    );
    rig.run_as(&ana, "scene.get", &[("id", text("ent_floor1"))])
        .unwrap();
    // The person edits what the person holds.
    rig.run_as(
        &studio,
        "scene.entity.rename",
        &[("id", text("ent_light")), ("name", text("Lamp"))],
    )
    .unwrap();
    // At the expiry the agent goes through.
    rig.host.set_time(1000);
    rig.run_as(
        &ana,
        "scene.entity.rename",
        &[("id", text("ent_light")), ("name", text("Sun"))],
    )
    .unwrap();
    // Between two agents a claim is the plain refusal, not the person's.
    rig.run_as(
        &bob,
        "scene.claim",
        &[("id", text("ent_floor1")), ("ms", Value::Int(1000))],
    )
    .unwrap();
    assert_eq!(
        code(&rig.run_as(
            &ana,
            "scene.entity.rename",
            &[("id", text("ent_floor1")), ("name", text("x"))]
        )),
        "ATL-PROJECT-0018"
    );
}

#[test]
fn claim_scope_subtree_blocks_other_actor() {
    let mut rig = Rig::new();
    let (ana, bob) = (rig.ana.clone(), rig.bob.clone());
    rig.run_as(
        &ana,
        "scene.claim",
        &[
            ("id", text("ent_floor1")),
            ("subtree", Value::Bool(true)),
            ("ms", Value::Int(500)),
        ],
    )
    .unwrap();
    for (command, args) in [
        (
            "scene.entity.rename",
            vec![("id", text("ent_light")), ("name", text("x"))],
        ),
        (
            "scene.entity.create",
            vec![("name", text("Kid")), ("parent", text("ent_light"))],
        ),
        ("scene.entity.delete", vec![("id", text("ent_light"))]),
        (
            "scene.claim",
            vec![("id", text("ent_light")), ("ms", Value::Int(5))],
        ),
    ] {
        assert_eq!(
            code(&rig.run_as(&bob, command, &args)),
            "ATL-PROJECT-0018",
            "{command} under the claimed root"
        );
    }
    rig.run_as(&bob, "scene.entity.create", &[("name", text("Away"))])
        .unwrap();
}

#[test]
fn claim_scope_entity_allows_sibling_edit() {
    let mut rig = Rig::new();
    let (ana, bob) = (rig.ana.clone(), rig.bob.clone());
    let sibling = rig
        .run_as(
            &ana,
            "scene.entity.create",
            &[("name", text("Lamp2")), ("parent", text("ent_floor1"))],
        )
        .unwrap();
    let sibling = match sibling.value.field("id") {
        Some(Value::Str(id)) => id.clone(),
        other => panic!("{other:?}"),
    };
    rig.run_as(
        &ana,
        "scene.claim",
        &[
            ("id", text("ent_light")),
            ("subtree", Value::Bool(false)),
            ("ms", Value::Int(500)),
        ],
    )
    .unwrap();
    rig.run_as(
        &bob,
        "scene.entity.rename",
        &[("id", text(&sibling)), ("name", text("Free"))],
    )
    .unwrap();
    rig.run_as(
        &bob,
        "scene.entity.rename",
        &[("id", text("ent_floor1")), ("name", text("Parent"))],
    )
    .unwrap();
    assert_eq!(
        code(&rig.run_as(
            &bob,
            "scene.entity.rename",
            &[("id", text("ent_light")), ("name", text("x"))]
        )),
        "ATL-PROJECT-0018",
        "the claimed entity itself"
    );
}

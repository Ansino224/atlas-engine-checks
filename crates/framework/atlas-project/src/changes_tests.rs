//! The change stream: records, `scene.changes since`, the listener trait, undo and redo records.

use std::sync::{Arc, Mutex};

use atlas_reflect::Value;

use crate::scene_rig::{code, obj, text, texts, Rig, SCENE_PATH};
use crate::{Change, ChangeKind, ChangeListener};

fn changes(rig: &mut Rig, since: i64) -> crate::scene_rig::Res {
    rig.run("scene.changes", &[("since", Value::Int(since))])
}

fn field_texts(value: &Value, name: &str) -> Vec<String> {
    match value.field("changes") {
        Some(Value::List(items)) => items
            .iter()
            .map(|c| match c.field(name) {
                Some(Value::Str(s)) => s.clone(),
                other => panic!("no {name}: {other:?}"),
            })
            .collect(),
        other => panic!("no changes: {other:?}"),
    }
}

fn five_edits(rig: &mut Rig) {
    let door = rig.create("Door");
    rig.run(
        "scene.entity.rename",
        &[("id", text(&door)), ("name", text("Gate"))],
    )
    .unwrap();
    rig.run(
        "scene.entity.reparent",
        &[("id", text(&door)), ("parent", text("ent_floor1"))],
    )
    .unwrap();
    rig.run(
        "scene.entity.set",
        &[
            ("id", text(&door)),
            ("path", text("hp")),
            ("value", Value::Int(3)),
        ],
    )
    .unwrap();
    rig.run("scene.entity.delete", &[("id", text(&door))])
        .unwrap();
}

#[test]
fn every_applied_command_adds_one_record_with_actor_command_and_kind() {
    let mut rig = Rig::new();
    five_edits(&mut rig);
    let done = changes(&mut rig, 0).unwrap();
    assert_eq!(
        field_texts(&done.value, "kind"),
        [
            "created",
            "renamed",
            "reparented",
            "component-changed",
            "deleted"
        ]
    );
    assert_eq!(
        field_texts(&done.value, "command"),
        [
            "scene.entity.create",
            "scene.entity.rename",
            "scene.entity.reparent",
            "scene.entity.set",
            "scene.entity.delete"
        ]
    );
    assert!(field_texts(&done.value, "actor")
        .iter()
        .all(|a| a == "agent:ana"));
    let revs: Vec<i64> = match done.value.field("changes") {
        Some(Value::List(items)) => items
            .iter()
            .map(|c| match c.field("rev") {
                Some(Value::Int(n)) => *n,
                other => panic!("{other:?}"),
            })
            .collect(),
        other => panic!("{other:?}"),
    };
    assert_eq!(revs, [1, 2, 3, 4, 5], "gapless and increasing");
    assert_eq!(done.value.field("revision"), Some(&Value::Int(5)));
}

#[test]
fn since_returns_only_later_records_and_nothing_at_the_head() {
    let mut rig = Rig::new();
    five_edits(&mut rig);
    let later = changes(&mut rig, 3).unwrap();
    assert_eq!(
        field_texts(&later.value, "kind"),
        ["component-changed", "deleted"]
    );
    let head = changes(&mut rig, 5).unwrap();
    assert_eq!(field_texts(&head.value, "kind"), Vec::<String>::new());
    assert_eq!(
        code(&changes(&mut rig, 6)),
        "ATL-PROJECT-0014",
        "the future is refused"
    );
    let limited = rig
        .run(
            "scene.changes",
            &[("since", Value::Int(0)), ("limit", Value::Int(2))],
        )
        .unwrap();
    assert_eq!(field_texts(&limited.value, "kind").len(), 2);
    assert_eq!(limited.value.field("truncated"), Some(&Value::Bool(true)));
}

#[test]
fn a_revision_older_than_the_log_is_refused_with_the_oldest_available() {
    let mut rig = Rig::new();
    rig.host.session.as_mut().unwrap().set_log_limit(3);
    five_edits(&mut rig);
    let refused = changes(&mut rig, 1);
    assert_eq!(code(&refused), "ATL-PROJECT-0017");
    let message = refused.unwrap_err().to_string();
    assert!(message.contains('3'), "names the oldest record: {message}");
    let ok = changes(&mut rig, 2).unwrap();
    assert_eq!(field_texts(&ok.value, "kind").len(), 3);
}

#[test]
fn created_and_deleted_records_name_the_entities() {
    let mut rig = Rig::new();
    rig.run("scene.entity.delete", &[("id", text("ent_floor1"))])
        .unwrap();
    let done = changes(&mut rig, 0).unwrap();
    let Some(Value::List(items)) = done.value.field("changes") else {
        panic!()
    };
    assert_eq!(texts(&items[0], "removed"), ["ent_floor1", "ent_light"]);
}

#[test]
fn undo_and_redo_are_records_and_redo_restores_the_text() {
    let mut rig = Rig::new();
    let ana = rig.ana.clone();
    let start = rig.scene_text();
    let done = rig
        .run(
            "scene.entity.rename",
            &[("id", text("ent_floor1")), ("name", text("Ground"))],
        )
        .unwrap();
    let edited = rig.scene_text();
    rig.undo(&ana, done.undo.as_deref().unwrap()).unwrap();
    assert_eq!(rig.scene_text(), start);
    let log = changes(&mut rig, 0).unwrap();
    assert_eq!(field_texts(&log.value, "kind"), ["renamed", "undone"]);
    let redo = rig.run("scene.redo", &[]).unwrap();
    assert_eq!(rig.scene_text(), edited);
    let log = changes(&mut rig, 0).unwrap();
    assert_eq!(
        field_texts(&log.value, "kind"),
        ["renamed", "undone", "redone"]
    );
    assert_eq!(
        code(&rig.run("scene.redo", &[])),
        "ATL-PROJECT-0020",
        "nothing more to redo"
    );
    rig.undo(&ana, redo.undo.as_deref().unwrap()).unwrap();
    assert_eq!(rig.scene_text(), start, "a redo is undoable");
    rig.run("scene.redo", &[]).unwrap();
    rig.undo(&ana, "u3").unwrap();
    rig.run("scene.entity.create", &[("name", text("New"))])
        .unwrap();
    assert_eq!(
        code(&rig.run("scene.redo", &[])),
        "ATL-PROJECT-0020",
        "a new edit clears redo"
    );
}

#[test]
fn redo_replays_a_whole_batch_undo_and_belongs_to_the_actor() {
    let mut rig = Rig::new();
    let (ana, bob) = (rig.ana.clone(), rig.bob.clone());
    let start = rig.scene_text();
    let steps = vec![
        atlas_command::Step::new(
            "scene.entity.create",
            obj(&[("name", text("A")), ("id", text("ent_aaaaa"))]),
        ),
        atlas_command::Step::new(
            "scene.entity.create",
            obj(&[("name", text("B")), ("id", text("ent_bbbbb"))]),
        ),
    ];
    let report = rig
        .d
        .batch(
            &mut rig.host,
            &ana,
            &steps,
            atlas_command::BatchMode::Atomic,
            false,
        )
        .unwrap();
    let edited = rig.scene_text();
    rig.undo(&ana, report.undo.as_deref().unwrap()).unwrap();
    assert_eq!(rig.scene_text(), start);
    assert_eq!(
        code(&rig.run_as(&bob, "scene.redo", &[])),
        "ATL-PROJECT-0020",
        "bob has nothing to redo"
    );
    rig.run_as(&ana, "scene.redo", &[]).unwrap();
    assert_eq!(rig.scene_text(), edited);
}

#[test]
fn an_actor_that_left_has_nothing_to_redo_and_the_others_keep_theirs() {
    let mut rig = Rig::new();
    let (ana, bob) = (rig.ana.clone(), rig.bob.clone());
    for (actor, id) in [(&ana, "ent_aaaaa"), (&bob, "ent_bbbbb")] {
        let new = [("name", text("A")), ("id", text(id))];
        rig.run_as(actor, "scene.entity.create", &new).unwrap();
    }
    rig.undo(&bob, "u1").unwrap();
    rig.undo(&ana, "u1").unwrap();
    rig.host.forget_actor(&ana);
    let none = rig.run_as(&ana, "scene.redo", &[]);
    assert_eq!(code(&none), "ATL-PROJECT-0020");
    rig.run_as(&bob, "scene.redo", &[]).unwrap();
}

#[test]
fn a_failed_command_adds_no_record_and_records_are_deterministic() {
    let run = || {
        let mut rig = Rig::new();
        five_edits(&mut rig);
        let _ = rig.run(
            "scene.entity.rename",
            &[("id", text("ent_nope")), ("name", text("x"))],
        );
        let doc = rig.session().scene(SCENE_PATH).unwrap();
        doc.changes_since(0)
            .unwrap()
            .into_iter()
            .cloned()
            .collect::<Vec<Change>>()
    };
    let (one, two) = (run(), run());
    assert_eq!(one.len(), 5);
    assert_eq!(one, two);
    assert_eq!(one[0].kind, ChangeKind::Created);
}

struct Sink(Arc<Mutex<Vec<Change>>>);

impl ChangeListener for Sink {
    fn on_change(&mut self, change: Change) {
        self.0.lock().unwrap().push(change);
    }
}

#[test]
fn a_listener_receives_every_record_in_order_until_it_is_removed() {
    let mut rig = Rig::new();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let id = rig.host.subscribe(Box::new(Sink(seen.clone())));
    five_edits(&mut rig);
    let logged: Vec<Change> = rig
        .session()
        .scene(SCENE_PATH)
        .unwrap()
        .changes_since(0)
        .unwrap()
        .into_iter()
        .cloned()
        .collect();
    assert_eq!(*seen.lock().unwrap(), logged);
    assert!(rig.host.unsubscribe(id));
    rig.create("Late");
    assert_eq!(seen.lock().unwrap().len(), 5, "no record after unsubscribe");
}

#[test]
fn project_pushes_a_revision_notice_on_change() {
    let mut rig = Rig::new();
    let notice = crate::RevisionNotice::new();
    let id = rig.host.subscribe(Box::new(notice.clone()));
    assert_eq!(notice.take(), 0, "nothing pending at subscribe");
    changes(&mut rig, 0).unwrap();
    rig.run("scene.get", &[("id", text("ent_floor1"))]).unwrap();
    assert_eq!(notice.take(), 0, "a read pushes nothing");
    five_edits(&mut rig);
    assert_eq!(notice.take(), 5, "one notice per applied change");
    assert_eq!(notice.take(), 0, "taking empties it");
    let ana = rig.ana.clone();
    let done = rig
        .run(
            "scene.entity.rename",
            &[("id", text("ent_floor1")), ("name", text("Ground"))],
        )
        .unwrap();
    rig.undo(&ana, done.undo.as_deref().unwrap()).unwrap();
    rig.run("scene.redo", &[]).unwrap();
    assert_eq!(notice.take(), 3, "an undo and a redo are changes too");
    // A refused edit changes nothing and pushes nothing.
    let refused = rig.run(
        "scene.entity.rename",
        &[("id", text("ent_nobody")), ("name", text("X"))],
    );
    assert!(refused.is_err());
    assert_eq!(notice.take(), 0);
    assert!(rig.host.unsubscribe(id));
    rig.create("Late");
    assert_eq!(notice.take(), 0, "no notice after unsubscribe");
}

#[test]
fn content_hash_follows_every_change_of_the_text() {
    let mut rig = Rig::new();
    let of = |rig: &Rig| {
        let doc = rig.session().scene(SCENE_PATH).unwrap();
        (
            doc.content_hash(),
            atlas_history::Hash::of(doc.text().as_bytes()),
        )
    };
    let (kept, fresh) = of(&rig);
    assert_eq!(kept, fresh, "at open");
    assert!(!rig.session().is_dirty());
    let ana = rig.ana.clone();
    let done = rig
        .run(
            "scene.entity.rename",
            &[("id", text("ent_floor1")), ("name", text("Ground"))],
        )
        .unwrap();
    let (edited, fresh) = of(&rig);
    assert_eq!(edited, fresh, "after an edit");
    assert_ne!(edited, kept);
    assert!(rig.session().is_dirty());
    rig.undo(&ana, done.undo.as_deref().unwrap()).unwrap();
    assert_eq!(of(&rig), (kept, kept), "an undo gives the first text back");
    assert!(!rig.session().is_dirty(), "the text is the file again");
    rig.run("scene.redo", &[]).unwrap();
    assert_eq!(of(&rig), (edited, edited), "after a redo");
    rig.run("project.save", &[]).unwrap();
    assert!(!rig.session().is_dirty(), "saved");
    assert_eq!(of(&rig), (edited, edited));
}

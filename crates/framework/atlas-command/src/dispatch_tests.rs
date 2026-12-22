//! The contract tests of the registry: T6, T7 and T10 of the MCP design, and CO1.

use atlas_core::{AtlasError, Result};
use atlas_reflect::Value;

use crate::test_support::{add, ana, bot, dispatcher, empty, name_args, registry, Doc};
use crate::{
    Actor, AuditOutcome, BatchMode, CommandSpec, Detail, Dispatcher, Done, Field, Grants, Host,
    HostKind, Registry, Request, Schema, Step, Tier,
};

fn code<T: std::fmt::Debug>(r: Result<T>) -> String {
    r.unwrap_err().code().to_string()
}

fn edit() -> Grants {
    Grants::read_only().with(Tier::Edit)
}

fn spec(id: &str) -> CommandSpec {
    CommandSpec::new(
        id,
        "A command",
        Tier::Read,
        Schema::Object(vec![]),
        Schema::Any,
        empty(),
    )
}

#[test]
fn duplicate_ids_are_refused() {
    let mut r = Registry::<Doc>::new();
    r.register(spec("a.b"), |_, _| Ok(Done::new(Value::Null)))
        .unwrap();
    let again = r.register(spec("a.b"), |_, _| Ok(Done::new(Value::Null)));
    assert_eq!(code(again), "ATL-CMD-0002");
}

#[test]
fn every_command_has_schema_tier_and_example() {
    // A declaration without a valid example, summary or id never enters the registry.
    let mut r = Registry::<Doc>::new();
    let h = |_: &mut Doc, _: &Value| Ok(Done::new(Value::Null));
    let args = Schema::Object(vec![Field::required("n", Schema::Int)]);
    let bad_example = CommandSpec::new("a.b", "x", Tier::Edit, args, Schema::Any, empty());
    assert_eq!(code(r.register(bad_example, h)), "ATL-CMD-0003");
    let mut no_summary = spec("a.c");
    no_summary.summary = "  ".into();
    assert_eq!(code(r.register(no_summary, h)), "ATL-CMD-0003");
    for id in ["nodot", "A.b", "a..b", "a.1b", ""] {
        assert_eq!(code(r.register(spec(id), h)), "ATL-CMD-0003", "{id}");
    }
    let twice = Schema::Object(vec![
        Field::required("n", Schema::Int),
        Field::required("n", Schema::Int),
    ]);
    let bad_schema = CommandSpec::new("a.d", "x", Tier::Read, twice, Schema::Any, empty());
    assert_eq!(code(r.register(bad_schema, h)), "ATL-CMD-0003");
    assert_eq!(code(r.register(spec("a.e").undoable(), h)), "ATL-CMD-0003");
    // A valid id with digits and underscores is fine.
    r.register(spec("a_1.b_2"), h).unwrap();
    // Everything in the fake registry is complete and its example validates.
    let good = registry();
    assert!(good.specs().count() >= 6);
    for s in good.specs() {
        assert!(!s.summary.is_empty());
        s.args.validate(&s.example).unwrap();
        s.args.check().unwrap();
        s.result.check().unwrap();
    }
}

#[test]
fn run_records_the_actor_in_result_and_audit() {
    let mut d = dispatcher(edit());
    let mut doc = Doc::default();
    let out = d.run(&mut doc, &bot(), &add("x")).unwrap();
    assert_eq!(out.actor, bot());
    assert_eq!(out.value, Value::Int(1));
    assert_eq!(out.undo.as_deref(), Some("u1"));
    let line = d.audit().back().unwrap();
    assert_eq!(line.actor, bot());
    assert_eq!(line.command, "doc.add");
    assert_eq!(line.outcome, AuditOutcome::Done);
    assert_eq!(line.undo.as_deref(), Some("u1"));
    assert_eq!(line.seq, 1);
    // A failure is audited with its code, under the same actor.
    let _ = d.run(&mut doc, &ana(), &add("boom"));
    let line = d.audit().back().unwrap();
    assert_eq!(line.actor, ana());
    assert!(matches!(line.outcome, AuditOutcome::Failed(_)));
    assert_eq!(line.seq, 2);
}

#[test]
fn dry_run_checks_but_changes_nothing() {
    let mut d = dispatcher(edit());
    let mut doc = Doc::default();
    let mut req = add("x");
    req.dry_run = true;
    let out = d.run(&mut doc, &ana(), &req).unwrap();
    assert!(out.dry_run && out.undo.is_none() && out.value == Value::Null);
    assert!(doc.items.is_empty());
    assert_eq!(d.audit().back().unwrap().outcome, AuditOutcome::DryRun);
    req.args = empty();
    assert_eq!(code(d.run(&mut doc, &ana(), &req)), "ATL-CMD-0004");
}

/// MF-2 (MCP audit 2026-12-04): a dry run asks the registry's check, after the schema, with the
/// state, the declaration and the arguments; its refusal is the dry run's, audited as a failure,
/// and a real call never asks it.
#[test]
fn dry_run_asks_the_registry_check() {
    fn full(doc: &Doc, spec: &CommandSpec, args: &Value) -> Result<()> {
        let named = matches!(args.field("name"), Some(Value::Str(n)) if n == "x");
        if doc.items.len() >= 2 && spec.id == "doc.add" && named {
            return Err(AtlasError::InvalidArgument("the document is full".into()));
        }
        Ok(())
    }
    let mut r = registry();
    r.on_dry_run(full);
    let mut d = Dispatcher::new(r, HostKind::Headless);
    d.set_default_grants(edit());
    let mut doc = Doc::default();
    let mut req = add("x");
    req.dry_run = true;
    assert!(d.run(&mut doc, &ana(), &req).unwrap().dry_run, "room left");
    doc.items = vec!["a".into(), "b".into()];
    let refused = d.run(&mut doc, &ana(), &req).unwrap_err();
    assert!(refused.to_string().contains("full"), "{refused}");
    assert!(matches!(
        d.audit().back().unwrap().outcome,
        AuditOutcome::Failed(_)
    ));
    assert_eq!(doc.items.len(), 2, "a refused dry run changes nothing");
    // The schema is checked first; another command or name passes the check.
    req.args = empty();
    assert_eq!(code(d.run(&mut doc, &ana(), &req)), "ATL-CMD-0004");
    let mut other = add("y");
    other.dry_run = true;
    assert!(d.run(&mut doc, &ana(), &other).is_ok());
    // A real call does not ask the dry-run check.
    d.run(&mut doc, &ana(), &add("x")).unwrap();
    assert_eq!(doc.items.len(), 3);
}

#[test]
fn batch_atomic_applies_all_or_nothing() {
    let mut d = dispatcher(edit());
    let mut doc = Doc::default();
    let steps = [
        Step::new("doc.add", name_args("a")),
        Step::new("doc.add", name_args("b")),
    ];
    let report = d
        .batch(&mut doc, &ana(), &steps, BatchMode::Atomic, false)
        .unwrap();
    assert_eq!(doc.items, ["a", "b"]);
    assert_eq!(report.undo.as_deref(), Some("u1"));
    assert_eq!(report.steps.len(), 2);
    // A step that fails while running undoes the earlier ones.
    let steps = [
        Step::new("doc.add", name_args("c")),
        Step::new("doc.add", name_args("boom")),
    ];
    let failed = d.batch(&mut doc, &ana(), &steps, BatchMode::Atomic, false);
    assert_eq!(code(failed), "ATL-CMD-0010");
    assert_eq!(doc.items, ["a", "b"]);
    assert!(d.audit().iter().any(|l| l.command == "batch.rollback"));
    // A step refused before anything runs changes nothing either.
    let steps = [
        Step::new("doc.add", name_args("d")),
        Step::new("nope.nope", empty()),
    ];
    assert_eq!(
        code(d.batch(&mut doc, &ana(), &steps, BatchMode::Atomic, false)),
        "ATL-CMD-0010"
    );
    assert_eq!(doc.items, ["a", "b"]);
    // The whole batch is one undo step, restoring the exact state.
    d.undo(&mut doc, &ana(), "u1").unwrap();
    assert_eq!(doc, Doc::default());
}

#[test]
fn atomic_batch_refuses_steps_that_cannot_be_undone() {
    let mut d = dispatcher(Grants::all());
    let mut doc = Doc::default();
    let steps = [
        Step::new("doc.add", name_args("a")),
        Step::new("build.run", empty()),
    ];
    let err = d
        .batch(&mut doc, &ana(), &steps, BatchMode::Atomic, false)
        .unwrap_err();
    assert_eq!(err.code().to_string(), "ATL-CMD-0010");
    assert!(
        err.to_string()
            .contains("cannot be part of an atomic batch"),
        "{err}"
    );
    assert!(doc.items.is_empty());
}

#[test]
fn batch_best_effort_reports_each_failure() {
    let mut d = dispatcher(edit());
    let mut doc = Doc::default();
    let steps = [
        Step::new("doc.add", name_args("a")),
        Step::new("doc.add", name_args("boom")),
        Step::new("nope.nope", empty()),
        Step::new("doc.add", empty()),
        Step::new("build.run", empty()),
        Step::new("doc.add", name_args("b")),
    ];
    let report = d
        .batch(&mut doc, &ana(), &steps, BatchMode::BestEffort, false)
        .unwrap();
    let codes: Vec<Option<String>> = report
        .steps
        .iter()
        .map(|s| s.as_ref().err().map(|e| e.code().to_string()))
        .collect();
    assert_eq!(codes[0], None);
    assert_eq!(codes[1].as_deref(), Some("ATL-CORE-0001"));
    assert_eq!(codes[2].as_deref(), Some("ATL-CMD-0001"));
    assert_eq!(codes[3].as_deref(), Some("ATL-CMD-0004"));
    assert_eq!(codes[4].as_deref(), Some("ATL-CMD-0005"));
    assert_eq!(codes[5], None);
    assert_eq!(doc.items, ["a", "b"]);
    // One undo step for the steps that worked.
    d.undo(&mut doc, &ana(), report.undo.as_deref().unwrap())
        .unwrap();
    assert!(doc.items.is_empty());
}

#[test]
fn tier_denies_without_its_grant() {
    let mut wipe = Request::new("doc.wipe", empty());
    wipe.approved = true;
    let cases = [
        (Tier::Edit, add("x")),
        (Tier::Run, Request::new("build.run", empty())),
        (Tier::Dangerous, wipe),
    ];
    for (tier, request) in cases {
        let mut doc = Doc::default();
        let mut d = dispatcher(Grants::read_only());
        assert_eq!(
            code(d.run(&mut doc, &ana(), &request)),
            "ATL-CMD-0005",
            "{tier:?}"
        );
        // Only the matching grant lets it through.
        for other in [Tier::Edit, Tier::Run, Tier::Dangerous] {
            let mut d = dispatcher(Grants::read_only().with(other));
            let result = d.run(&mut doc, &ana(), &request);
            assert_eq!(result.is_ok(), other == tier, "{tier:?} with {other:?}");
        }
    }
    // Reads need nothing; grants are per actor and apply to the next call.
    let mut doc = Doc::default();
    let mut d = dispatcher(Grants::read_only());
    d.run(&mut doc, &ana(), &Request::new("doc.count", empty()))
        .unwrap();
    d.set_grants(&bot(), edit());
    d.run(&mut doc, &bot(), &add("x")).unwrap();
    assert_eq!(code(d.run(&mut doc, &ana(), &add("y"))), "ATL-CMD-0005");
    // Undo is an edit: it needs the edit grant too.
    d.set_grants(&bot(), Grants::read_only());
    assert_eq!(code(d.undo(&mut doc, &bot(), "u1")), "ATL-CMD-0005");
    assert_eq!(doc.items, ["x"]);
}

#[test]
fn dangerous_commands_need_an_approval_for_each_use() {
    let mut d = dispatcher(Grants::all());
    let mut doc = Doc::default();
    d.run(&mut doc, &ana(), &add("x")).unwrap();
    let mut wipe = Request::new("doc.wipe", empty());
    assert_eq!(code(d.run(&mut doc, &ana(), &wipe)), "ATL-CMD-0006");
    assert_eq!(doc.items, ["x"]);
    wipe.approved = true;
    d.run(&mut doc, &ana(), &wipe).unwrap();
    assert!(doc.items.is_empty());
}

#[test]
fn grants_only_reduce_when_intersected() {
    let g = Grants::all().intersect(edit());
    assert!(g.allows(Tier::Read) && g.allows(Tier::Edit));
    assert!(!g.allows(Tier::Run) && !g.allows(Tier::Dangerous));
    assert!(Grants::read_only().allows(Tier::Read));
    assert!(!Grants::read_only().allows(Tier::Edit));
}

#[test]
fn undo_ids_are_per_actor() {
    let mut d = dispatcher(edit());
    let mut doc = Doc::default();
    let a1 = d.run(&mut doc, &ana(), &add("a1")).unwrap();
    let b1 = d.run(&mut doc, &bot(), &add("b1")).unwrap();
    let a2 = d.run(&mut doc, &ana(), &add("a2")).unwrap();
    assert_eq!(
        (a1.undo.as_deref(), b1.undo.as_deref(), a2.undo.as_deref()),
        (Some("u1"), Some("u1"), Some("u2"))
    );
    // Only the actor's latest step can be undone, and by its own id.
    assert_eq!(code(d.undo(&mut doc, &ana(), "u1")), "ATL-CMD-0011");
    assert_eq!(code(d.undo(&mut doc, &bot(), "u2")), "ATL-CMD-0011");
    d.undo(&mut doc, &ana(), "u2").unwrap();
    assert_eq!(doc.items, ["a1", "b1"]);
    d.undo(&mut doc, &bot(), "u1").unwrap();
    assert_eq!(doc.items, ["a1"]);
    // Ids are never reused after an undo.
    let a3 = d.run(&mut doc, &ana(), &add("a3")).unwrap();
    assert_eq!(a3.undo.as_deref(), Some("u3"));
    // An actor with no steps has nothing to undo; the attempt is audited under that actor.
    let nobody = Actor::agent("nobody").unwrap();
    d.set_grants(&nobody, edit());
    assert_eq!(code(d.undo(&mut doc, &nobody, "u1")), "ATL-CMD-0011");
    assert_eq!(d.audit().back().unwrap().actor, nobody);
    // A person and an agent with the same id are different actors.
    let twin = Actor::person("bot-1").unwrap();
    d.set_grants(&twin, edit());
    assert_eq!(code(d.undo(&mut doc, &twin, "u1")), "ATL-CMD-0011");
}

#[test]
fn find_ranks_by_name_and_summary() {
    let mut r = Registry::<Doc>::new();
    let h = |_: &mut Doc, _: &Value| Ok(Done::new(Value::Null));
    for (id, summary) in [
        ("asset.import", "Import a scene file"),
        ("scene.create", "Create a scene"),
        ("x.scene", "Never mind"),
        ("mesh.rescene", "Rebuild"),
    ] {
        let mut s = spec(id);
        s.summary = summary.into();
        r.register(s, h).unwrap();
    }
    let d = Dispatcher::new(r, HostKind::Headless);
    let ids: Vec<String> = d
        .find("scene", Detail::Names, 10)
        .into_iter()
        .map(|h| h.id)
        .collect();
    // Whole segment (50, by id), then substring of the id (30), then summary only (10).
    assert_eq!(
        ids,
        ["scene.create", "x.scene", "mesh.rescene", "asset.import"]
    );
    assert_eq!(d.find("scene", Detail::Names, 2).len(), 2);
    // Every word must match; an unknown word matches nothing.
    assert_eq!(d.find("create scene", Detail::Names, 10).len(), 1);
    assert!(d.find("scene zzz", Detail::Names, 10).is_empty());
    // Case is ignored; an exact id comes first; an empty query lists all by id.
    assert_eq!(
        d.find("SCENE.CREATE", Detail::Names, 10)[0].id,
        "scene.create"
    );
    let all: Vec<String> = d
        .find("", Detail::Names, 10)
        .into_iter()
        .map(|h| h.id)
        .collect();
    assert_eq!(
        all,
        ["asset.import", "mesh.rescene", "scene.create", "x.scene"]
    );
}

#[test]
fn find_detail_levels_and_availability() {
    let d = dispatcher(Grants::read_only());
    let names = d.find("doc.add", Detail::Names, 1).remove(0);
    assert!(names.summary.is_none() && names.args.is_none() && names.result.is_none());
    assert!(names.remote && names.tier == Tier::Edit && names.available && names.reason.is_none());
    let summary = d.find("doc.add", Detail::Summary, 1).remove(0);
    assert_eq!(
        summary.summary.as_deref(),
        Some("Add an item to the document")
    );
    assert!(summary.args.is_none());
    let schema = d.find("doc.add", Detail::Schema, 1).remove(0);
    assert_eq!(schema.args.as_deref(), Some("{name: text}"));
    assert_eq!(schema.result.as_deref(), Some("int"));
    let focus = d.find("view.focus", Detail::Names, 1).remove(0);
    assert!(!focus.available && focus.host == Host::Editor && !focus.remote);
    assert_eq!(focus.reason, Some("needs editor host"));
    let editor = Dispatcher::new(registry(), HostKind::Editor);
    assert!(editor.find("view.focus", Detail::Names, 1)[0].available);
}

#[test]
fn unknown_command_and_bad_arguments_give_coded_errors() {
    let mut d = dispatcher(Grants::all());
    let mut doc = Doc::default();
    assert_eq!(
        code(d.run(&mut doc, &ana(), &Request::new("no.such", empty()))),
        "ATL-CMD-0001"
    );
    assert_eq!(
        code(d.run(&mut doc, &ana(), &Request::new("doc.add", empty()))),
        "ATL-CMD-0004"
    );
    assert_eq!(
        code(d.run(&mut doc, &ana(), &Request::new("doc.add", Value::Int(3)))),
        "ATL-CMD-0004"
    );
    let wrong = Value::Struct(vec![("name".into(), Value::Int(3))]);
    let e = d
        .run(&mut doc, &ana(), &Request::new("doc.add", wrong))
        .unwrap_err();
    assert!(
        e.to_string()
            .contains("name: expected text, found an integer"),
        "{e}"
    );
    // The editor-only command is refused headless, with its own code.
    assert_eq!(
        code(d.run(&mut doc, &ana(), &Request::new("view.focus", empty()))),
        "ATL-CMD-0007"
    );
    // A command that lies about its result is caught.
    assert_eq!(
        code(d.run(&mut doc, &ana(), &Request::new("doc.liar", empty()))),
        "ATL-CMD-0008"
    );
    assert!(doc.items.is_empty());
    assert!(d
        .audit()
        .iter()
        .all(|l| matches!(l.outcome, AuditOutcome::Failed(_))));
}

#[test]
fn an_undoable_command_without_inverse_is_a_defect() {
    let mut r = Registry::<Doc>::new();
    let declared = CommandSpec::new(
        "x.y",
        "Says it can undo",
        Tier::Edit,
        Schema::Object(vec![]),
        Schema::Any,
        empty(),
    );
    r.register(declared.undoable(), |_, _| Ok(Done::new(Value::Null)))
        .unwrap();
    let mut d = Dispatcher::new(r, HostKind::Headless);
    d.set_default_grants(edit());
    let result = d.run(&mut Doc::default(), &ana(), &Request::new("x.y", empty()));
    assert_eq!(code(result), "ATL-CMD-0009");
}

#[test]
fn a_failing_inverse_during_rollback_is_reported() {
    let mut r = Registry::<Doc>::new();
    let stuck = CommandSpec::new(
        "x.ok",
        "Cannot be reverted",
        Tier::Edit,
        Schema::Object(vec![]),
        Schema::Any,
        empty(),
    );
    r.register(stuck.undoable(), |_, _| {
        Ok(Done::with_inverse(Value::Null, |_: &mut Doc| {
            Err(AtlasError::Internal("stuck".into()))
        }))
    })
    .unwrap();
    let fails = CommandSpec::new(
        "x.bad",
        "Fails",
        Tier::Edit,
        Schema::Object(vec![]),
        Schema::Any,
        empty(),
    );
    r.register(fails.undoable(), |_, _| {
        Err(AtlasError::Internal("no".into()))
    })
    .unwrap();
    let mut d = Dispatcher::new(r, HostKind::Headless);
    d.set_default_grants(edit());
    let steps = [Step::new("x.ok", empty()), Step::new("x.bad", empty())];
    let e = d.batch(
        &mut Doc::default(),
        &ana(),
        &steps,
        BatchMode::Atomic,
        false,
    );
    assert_eq!(code(e), "ATL-CMD-0014");
}

#[test]
fn actors_are_validated() {
    assert!(Actor::agent("").is_err());
    assert!(Actor::agent("has space").is_err());
    assert!(Actor::agent("tilde~ok").is_ok());
    assert!(Actor::agent(&"x".repeat(64)).is_ok());
    assert_eq!(code(Actor::agent(&"x".repeat(65))), "ATL-CMD-0012");
    assert_eq!(code(Actor::agent("caf\u{e9}")), "ATL-CMD-0012"); // lang-ignore
    assert_eq!(ana().to_string(), "person:ana");
    assert_eq!(bot().to_string(), "agent:bot-1");
    assert_ne!(Actor::person("a").unwrap(), Actor::agent("a").unwrap());
}

#[test]
fn summary_length_and_undo_depth_have_limits() {
    let mut r = Registry::<Doc>::new();
    let h = |_: &mut Doc, _: &Value| Ok(Done::new(Value::Null));
    let mut long = spec("a.long");
    long.summary = "x".repeat(200);
    r.register(long, h).unwrap();
    let mut too_long = spec("a.longer");
    too_long.summary = "x".repeat(201);
    assert_eq!(code(r.register(too_long, h)), "ATL-CMD-0003");
    // Only the last 1000 steps of an actor are kept.
    let mut d = dispatcher(edit());
    let mut doc = Doc::default();
    for _ in 0..1001 {
        d.run(&mut doc, &ana(), &add("x")).unwrap();
    }
    for n in (2..=1001).rev() {
        d.undo(&mut doc, &ana(), &format!("u{n}")).unwrap();
    }
    assert_eq!(code(d.undo(&mut doc, &ana(), "u1")), "ATL-CMD-0011");
    assert_eq!(doc.items.len(), 1);
}

#[test]
fn a_batch_is_undone_in_reverse_order() {
    // `set` remembers the old value, so the order of the inverses matters.
    let mut r = Registry::<i64>::new();
    let args = Schema::Object(vec![Field::required("v", Schema::Int)]);
    let example = Value::Struct(vec![("v".into(), Value::Int(1))]);
    let set = CommandSpec::new(
        "n.set",
        "Set the number",
        Tier::Edit,
        args,
        Schema::Any,
        example,
    );
    r.register(set.undoable(), |n, a| {
        let Some(&Value::Int(v)) = a.field("v") else {
            return Err(AtlasError::Internal("v".into()));
        };
        let old = std::mem::replace(n, v);
        Ok(Done::with_inverse(Value::Null, move |n: &mut i64| {
            *n = old;
            Ok(())
        }))
    })
    .unwrap();
    let mut d = Dispatcher::new(r, HostKind::Headless);
    d.set_default_grants(edit());
    let step = |v| Step::new("n.set", Value::Struct(vec![("v".into(), Value::Int(v))]));
    let mut n = 0;
    let report = d
        .batch(
            &mut n,
            &ana(),
            &[step(1), step(2), step(3)],
            BatchMode::Atomic,
            false,
        )
        .unwrap();
    assert_eq!(n, 3);
    d.undo(&mut n, &ana(), report.undo.as_deref().unwrap())
        .unwrap();
    assert_eq!(n, 0);
}

#[test]
fn actor_reports_its_id_and_kind() {
    assert_eq!(ana().id(), "ana");
    assert_eq!(bot().id(), "bot-1");
    assert_eq!(ana().kind(), crate::ActorKind::Person);
    assert_eq!(bot().kind(), crate::ActorKind::Agent);
}

#[test]
fn tier_names_and_repeated_grants() {
    let names = [Tier::Read, Tier::Edit, Tier::Run, Tier::Dangerous].map(Tier::name);
    assert_eq!(names, ["read", "edit", "build and run", "dangerous"]);
    let twice = Grants::read_only().with(Tier::Edit).with(Tier::Edit);
    assert!(twice.allows(Tier::Edit));
    assert_eq!(twice, Grants::read_only().with(Tier::Edit));
}

#[test]
fn registry_returns_the_declaration_of_a_registered_command() {
    let r = registry();
    let found = r.spec("doc.add").unwrap();
    assert_eq!(found.id, "doc.add");
    assert_eq!(found.tier, Tier::Edit);
    assert!(r.spec("doc.nothing").is_none());
}

#[test]
fn a_batch_is_tied_to_the_first_audit_line_it_wrote() {
    for mode in [BatchMode::Atomic, BatchMode::BestEffort] {
        let mut d = dispatcher(edit());
        let mut doc = Doc::default();
        // On an empty log the first line of the batch is line 1.
        let steps = [
            Step::new("doc.add", name_args("a")),
            Step::new("doc.add", name_args("b")),
        ];
        d.batch(&mut doc, &ana(), &steps, mode, false).unwrap();
        assert!(d.audit().iter().all(|l| l.batch == Some(1)), "{mode:?}");
        // After other lines, it is the next sequence number.
        d.run(&mut doc, &ana(), &add("c")).unwrap();
        d.batch(&mut doc, &ana(), &steps, mode, false).unwrap();
        let later: Vec<_> = d.audit().iter().filter(|l| l.seq > 3).collect();
        assert_eq!(later.len(), 2);
        assert!(later.iter().all(|l| l.batch == Some(4)), "{mode:?}");
    }
}

#[test]
fn the_audit_log_keeps_exactly_the_last_ten_thousand_lines() {
    let mut d = dispatcher(Grants::read_only());
    let mut doc = Doc::default();
    let count = Request::new("doc.count", empty());
    for _ in 0..10_000 {
        d.run(&mut doc, &ana(), &count).unwrap();
    }
    assert_eq!(d.audit().len(), 10_000);
    assert_eq!(d.audit().front().unwrap().seq, 1);
    d.run(&mut doc, &ana(), &count).unwrap();
    assert_eq!(d.audit().len(), 10_000);
    assert_eq!(d.audit().front().unwrap().seq, 2);
    assert_eq!(d.audit().back().unwrap().seq, 10_001);
}

#[test]
fn spec_gives_the_declaration_of_a_registered_command_only() {
    let d = dispatcher(Grants::read_only());
    let found = d.spec("doc.count").expect("registered");
    assert_eq!(found.id, "doc.count");
    assert!(found.remote);
    assert!(d.spec("doc.nothing").is_none());
}

#[test]
fn the_registry_hook_tells_the_state_who_calls_before_run_batch_and_undo() {
    let mut r = registry();
    r.on_actor(|doc: &mut Doc, actor: &Actor| doc.items.push(format!("hook:{actor}")));
    let mut d = Dispatcher::new(r, HostKind::Headless);
    d.set_default_grants(edit());
    let mut doc = Doc::default();
    let who = ana();
    let done = d
        .run(&mut doc, &who, &Request::new("doc.add", name_args("x")))
        .unwrap();
    assert_eq!(doc.items, ["hook:person:ana", "x"]);
    let steps = [Step::new("doc.add", name_args("y"))];
    d.batch(&mut doc, &who, &steps, BatchMode::Atomic, false)
        .unwrap();
    assert_eq!(
        doc.items.iter().filter(|i| i.starts_with("hook:")).count(),
        2
    );
    d.undo(&mut doc, &who, "u2").unwrap();
    assert_eq!(
        doc.items.len(),
        4,
        "the hook ran for the undo too: it pushed one, the inverse popped one"
    );
    assert!(done.undo.is_some());
}

#[test]
fn undo_needs_the_edit_grant() {
    let mut d = dispatcher(edit());
    let mut doc = Doc::default();
    let done = d
        .run(&mut doc, &bot(), &Request::new("doc.add", name_args("x")))
        .unwrap();
    d.set_grants(&bot(), Grants::read_only());
    assert_eq!(
        code(d.undo(&mut doc, &bot(), done.undo.as_deref().unwrap())),
        "ATL-CMD-0005"
    );
    assert_eq!(doc.items, ["x"], "nothing was undone");
}

#[test]
fn a_shorter_past_keeps_the_newest_lines_and_steps() {
    let mut d = dispatcher(edit());
    let mut doc = Doc::default();
    for name in ["a", "b", "c"] {
        d.run(&mut doc, &ana(), &add(name)).unwrap();
    }
    d.set_kept(2, 1);
    assert_eq!(d.audit().front().unwrap().seq, 2);
    d.run(&mut doc, &ana(), &add("d")).unwrap();
    assert_eq!(d.audit().len(), 2);
    d.undo(&mut doc, &ana(), "u4").unwrap();
    assert_eq!(code(d.undo(&mut doc, &ana(), "u3")), "ATL-CMD-0011");
}

#[test]
fn an_actor_that_left_has_no_grant_and_no_step() {
    let mut d = dispatcher(Grants::read_only());
    let mut doc = Doc::default();
    for actor in [ana(), bot()] {
        d.set_grants(&actor, edit());
        d.run(&mut doc, &actor, &add("a")).unwrap();
    }
    d.forget(&bot());
    assert!(!d.grants_of(&bot()).allows(Tier::Edit));
    assert_eq!(d.latest_undo(&bot()), None);
    assert_eq!(d.latest_undo(&ana()).as_deref(), Some("u1"));
    assert_eq!(d.audit().len(), 2, "what it did stays in the log");
}

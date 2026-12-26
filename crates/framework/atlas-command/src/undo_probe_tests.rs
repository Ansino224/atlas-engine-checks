//! A refused undo keeps its step: the probe of an inverse runs before the step leaves the stack.

use atlas_core::AtlasError;
use atlas_reflect::Value;

use crate::{
    Actor, BatchMode, CommandSpec, Dispatcher, Done, Field, Grants, HostKind, Registry, Request,
    Schema, Step, Tier,
};

/// A list that can be locked: a locked list refuses the undo of the names in `stuck`.
#[derive(Default)]
struct Gate {
    items: Vec<String>,
    locked: bool,
    probed: Vec<String>,
}

fn name(n: &str) -> Value {
    Value::Struct(vec![("name".into(), Value::Str(n.into()))])
}

fn gate() -> Dispatcher<Gate> {
    let mut r = Registry::<Gate>::new();
    let args = || Schema::Object(vec![Field::required("name", Schema::Str)]);
    let add = CommandSpec::new(
        "g.add",
        "Add a name",
        Tier::Edit,
        args(),
        Schema::Bool,
        name("a"),
    )
    .undoable();
    r.register(add, |gate, args| {
        let Some(Value::Str(n)) = args.field("name").cloned() else {
            return Err(AtlasError::InvalidArgument("name".into()));
        };
        if n == "boom" {
            return Err(AtlasError::InvalidArgument("boom".into()));
        }
        gate.items.push(n.clone());
        Ok(Done::with_checked_inverse(
            Value::Bool(true),
            move |gate: &mut Gate| {
                gate.probed.push(n.clone());
                if gate.locked && n.starts_with('b') {
                    return Err(AtlasError::InvalidArgument("locked".into()));
                }
                Ok(())
            },
            |gate: &mut Gate| {
                gate.items.pop();
                Ok(())
            },
        ))
    })
    .unwrap();
    let plain = CommandSpec::new(
        "g.plain",
        "Add a name with an inverse that has no probe and fails while locked",
        Tier::Edit,
        args(),
        Schema::Bool,
        name("a"),
    )
    .undoable();
    r.register(plain, |gate, _| {
        gate.items.push("plain".into());
        Ok(Done::with_inverse(Value::Bool(true), |gate: &mut Gate| {
            if gate.locked {
                return Err(AtlasError::InvalidArgument("locked".into()));
            }
            gate.items.pop();
            Ok(())
        }))
    })
    .unwrap();
    let mut d = Dispatcher::new(r, HostKind::Headless);
    d.set_default_grants(Grants::read_only().with(Tier::Edit));
    d
}

fn ana() -> Actor {
    Actor::person("ana").unwrap()
}

#[test]
fn a_refused_undo_keeps_the_step_and_succeeds_once_the_cause_is_gone() {
    let (mut d, mut g, ana) = (gate(), Gate::default(), ana());
    let done = d
        .run(&mut g, &ana, &Request::new("g.add", name("b1")))
        .unwrap();
    assert_eq!(done.undo.as_deref(), Some("u1"));
    assert_eq!(d.latest_undo(&ana).as_deref(), Some("u1"));
    g.locked = true;
    for _ in 0..3 {
        let refused = d.undo(&mut g, &ana, "u1").unwrap_err();
        assert!(refused.to_string().contains("locked"), "{refused}");
        assert_eq!(g.items, ["b1"]);
        assert_eq!(d.latest_undo(&ana).as_deref(), Some("u1"), "the step stays");
    }
    g.locked = false;
    d.undo(&mut g, &ana, "u1").unwrap();
    assert!(g.items.is_empty());
    assert_eq!(d.latest_undo(&ana), None);
    assert_eq!(
        d.undo(&mut g, &ana, "u1").unwrap_err().code().to_string(),
        "ATL-CMD-0011"
    );
}

#[test]
fn a_refused_batch_undo_changes_nothing_and_probes_in_undo_order() {
    let (mut d, mut g, ana) = (gate(), Gate::default(), ana());
    let steps = ["a", "b", "c"].map(|n| Step::new("g.add", name(n)));
    for mode in [BatchMode::Atomic, BatchMode::BestEffort] {
        let report = d.batch(&mut g, &ana, &steps, mode, false).unwrap();
        let id = report.undo.unwrap();
        g.locked = true;
        g.probed.clear();
        d.undo(&mut g, &ana, &id).unwrap_err();
        assert_eq!(g.items, ["a", "b", "c"], "no part of the batch was undone");
        assert_eq!(
            g.probed,
            ["c", "b"],
            "probed last step first, up to the refusal"
        );
        assert_eq!(d.latest_undo(&ana), Some(id.clone()));
        g.locked = false;
        g.probed.clear();
        d.undo(&mut g, &ana, &id).unwrap();
        assert_eq!(g.probed, ["c", "b", "a"]);
        assert!(g.items.is_empty());
    }
}

#[test]
fn a_rollback_does_not_ask_the_probe() {
    let (mut d, mut g, ana) = (gate(), Gate::default(), ana());
    g.locked = true;
    let steps = [
        Step::new("g.add", name("b")),
        Step::new("g.add", name("boom")),
    ];
    let failed = d
        .batch(&mut g, &ana, &steps, BatchMode::Atomic, false)
        .unwrap_err();
    assert_eq!(failed.code().to_string(), "ATL-CMD-0010");
    assert!(g.items.is_empty(), "the first step was rolled back");
    assert!(g.probed.is_empty());
    assert_eq!(d.latest_undo(&ana), None);
}

#[test]
fn an_inverse_without_a_probe_that_fails_is_consumed() {
    let (mut d, mut g, ana) = (gate(), Gate::default(), ana());
    d.run(&mut g, &ana, &Request::new("g.plain", name("x")))
        .unwrap();
    g.locked = true;
    d.undo(&mut g, &ana, "u1").unwrap_err();
    assert_eq!(d.latest_undo(&ana), None);
    assert_eq!(g.items, ["plain"]);
}

#[test]
fn the_latest_undo_is_per_actor() {
    let (mut d, mut g, ana) = (gate(), Gate::default(), ana());
    let bot = Actor::agent("bot").unwrap();
    assert_eq!(d.latest_undo(&ana), None);
    d.run(&mut g, &ana, &Request::new("g.add", name("a")))
        .unwrap();
    d.run(&mut g, &ana, &Request::new("g.add", name("c")))
        .unwrap();
    d.run(&mut g, &bot, &Request::new("g.add", name("d")))
        .unwrap();
    assert_eq!(d.latest_undo(&ana).as_deref(), Some("u2"));
    assert_eq!(d.latest_undo(&bot).as_deref(), Some("u1"));
}

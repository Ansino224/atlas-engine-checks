//! Components (ATS-3): each entity has its own fields, exported and private; `on start` runs once
//! for each; `uses` says who else must be there; a new version of the file keeps the values.

#![expect(clippy::float_cmp, reason = "the bits are the claim")]

use std::sync::Arc;

use atlas_ecs::{Entity, World};
use atlas_math::Vec3;
use atlas_reflect::{FieldRange, FieldSchema, Reflect, Value};
use atlas_script::{Behaviours, Exports, ScriptHost, ScriptValue};
use atlas_script_ats::{component_names, ScriptSystem};

use super::world::{
    load, message, shared, tick, tick_on, LocalTransform, Mover, Stunned, DT, HEADER,
};

/// An entity that carries `component` with these values set, and has a mover.
fn carrier(world: &mut World, component: &str, fields: &[(&str, Value)]) -> Entity {
    let mut carried = Behaviours::default();
    let fields = fields.iter().map(|(n, v)| ((*n).to_owned(), v.clone()));
    carried.carry(component, fields.collect());
    world
        .spawn((carried, Mover::default(), LocalTransform::default()))
        .unwrap()
}

fn value(world: &World, entity: Entity, component: &str, field: &str) -> Option<Value> {
    world
        .get::<Behaviours>(entity)
        .unwrap()
        .value(component, field)
}

fn mover(world: &World, entity: Entity) -> Mover {
    world.get::<Mover>(entity).unwrap().clone()
}

/// The next version of a script, with the state of the old one.
fn next(old: &ScriptSystem, lines: &str) -> atlas_core::Result<ScriptSystem> {
    let mut new = load(lines);
    new.take_over(old)?;
    Ok(new)
}

const COUNTER: &str = "
component Counter:
    uses var m: Mover
    export var step = 2
    var total = 10

    on tick:
        add(step)
        m.count = total

    func add(n: int):
        total += n
";

#[test]
fn each_entity_keeps_its_own_fields() {
    let mut script = load(COUNTER);
    let mut world = World::new();
    let first = carrier(&mut world, "Counter", &[]);
    let second = carrier(&mut world, "Counter", &[("step", Value::Int(5))]);
    let plain = world.spawn((Mover::default(),)).unwrap();
    for _ in 0..3 {
        assert_eq!(tick(&mut script, &mut world), []);
    }
    assert_eq!(mover(&world, first).count, 16);
    assert_eq!(mover(&world, second).count, 25);
    assert_eq!(mover(&world, plain), Mover::default(), "it carries nothing");
    let total = |e| value(&world, e, "Counter", "total");
    assert_eq!(total(first), Some(Value::Int(16)));
    assert_eq!(total(second), Some(Value::Int(25)));
    // Nothing of an entity is state of the script.
    assert_eq!(shared(&script), []);
}

#[test]
fn a_private_field_is_no_field_of_the_scene_or_the_inspector() {
    let script = load(COUNTER);
    let exports = script.behaviours()[0];
    let names: Vec<&str> = exports.fields().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["step"]);
    let given = [
        ("step".to_owned(), Value::Int(1)),
        ("total".to_owned(), Value::Int(1)),
        ("Start".to_owned(), Value::Bool(true)),
    ];
    let refused: Vec<String> = exports.refused(&given).into_iter().map(|r| r.0).collect();
    assert_eq!(refused, ["total", "Start"]);
}

#[test]
fn an_exported_field_shows_its_unit_and_text() {
    let script = load(
        "
component Runner:
    ## Metres per second.
    ##
    ## The rest of the page.
    @range(0, 20) @step(0.5) @unit(\"m/s\")
    @group(\"Movement\")
    export var speed = 6.0
    @advanced
    export var jumps: i8 = 2
    @group(\"\") @was(\"title\") @was(\"label\")
    export var name = \"red\"
    @hidden
    export var short: f32 = 2.1
    export var lit: bool
    export var id: u64 = 7
",
    );
    let exports = script.behaviours()[0];
    assert_eq!(exports.component(), "Runner");
    let movement = Some("Movement".to_owned());
    let field = |name: &str, ty: &str, default: Value| FieldSchema {
        default: Some(default),
        ..FieldSchema::new(name, ty)
    };
    let expected = [
        FieldSchema {
            doc: Some("Metres per second.\n\nThe rest of the page.".to_owned()),
            range: Some(FieldRange {
                min: 0.0,
                max: 20.0,
            }),
            step: Some(0.5),
            unit: Some("m/s".to_owned()),
            group: movement.clone(),
            ..field("speed", "f64", Value::Float(6.0))
        },
        FieldSchema {
            advanced: true,
            group: movement,
            ..field("jumps", "i8", Value::Int(2))
        },
        FieldSchema {
            was: vec!["title".to_owned(), "label".to_owned()],
            ..field("name", "String", Value::Str("red".to_owned()))
        },
        FieldSchema {
            hidden: true,
            ..field("short", "f32", Value::Float(2.1))
        },
        field("lit", "bool", Value::Bool(false)),
        field("id", "u64", Value::UInt(7)),
    ];
    let found: Vec<FieldSchema> = exports.fields().cloned().collect();
    assert_eq!(found, expected);
    // A number the short type does not hold is refused, as any that does not fit.
    let refused = |n| exports.refused(&[("jumps".to_owned(), Value::Int(n))]);
    assert_eq!(refused(127), []);
    assert_eq!(refused(-128), []);
    assert_eq!(refused(128)[0].1, "128 does not fit in i8");
    assert_eq!(refused(-129).len(), 1);
}

#[test]
fn on_start_runs_once_for_each_entity() {
    let mut script = load(
        "
shared var started = 0

component Counter:
    uses var m: Mover
    export var from = 5
    var left = 0

    on tick:
        left += 1
        m.count = left

    on start:
        started += 1
        left = from
        if from == 7:
            return
        left += 100
",
    );
    let mut world = World::new();
    let first = carrier(&mut world, "Counter", &[]);
    let second = carrier(&mut world, "Counter", &[("from", Value::Int(7))]);
    for _ in 0..2 {
        assert_eq!(tick(&mut script, &mut world), []);
    }
    assert_eq!(mover(&world, first).count, 107);
    assert_eq!(mover(&world, second).count, 9, "`return` ends it for good");
    // One that comes later starts in its first step.
    let third = carrier(&mut world, "Counter", &[]);
    assert_eq!(tick(&mut script, &mut world), []);
    assert_eq!(mover(&world, third).count, 106);
    assert_eq!(mover(&world, first).count, 108);
    let started = [("started".to_owned(), ScriptValue::I64(3))];
    assert_eq!(shared(&script), started);
}

/// Beside one that is new, the ones that had their start are not called: a call without a budget
/// fails, and only the new one does.
#[test]
fn the_ones_that_started_have_no_call() {
    let mut script = load("component Lamp:\n    var a = 0\n\n    on start:\n        a = 1\n");
    let mut world = World::new();
    let old = [0; 5].map(|_| carrier(&mut world, "Lamp", &[]));
    assert_eq!(tick(&mut script, &mut world), []);
    let new = carrier(&mut world, "Lamp", &[]);
    let mut script = script.limits(atlas_vm::Limits {
        steps: 0,
        ..atlas_vm::Limits::default()
    });
    let failed: Vec<_> = tick(&mut script, &mut world)
        .into_iter()
        .map(|(entity, _)| entity)
        .collect();
    assert_eq!(failed, [Some(new)]);
    assert!(old
        .iter()
        .all(|e| value(&world, *e, "Lamp", "a") == Some(Value::Int(1))));
}

#[test]
fn a_start_that_fails_leaves_nothing_and_is_tried_again() {
    let mut script = load(
        "
component Counter:
    uses var m: Mover
    var left = 0

    on start:
        left = 3
        m.at = 1.0
        left = 6 // m.count

    on tick:
        m.speed = left * 1.0
",
    );
    let mut world = World::new();
    let one = carrier(&mut world, "Counter", &[]);
    let failed = tick(&mut script, &mut world);
    assert_eq!(failed.len(), 1);
    assert!(failed[0].1.contains("test.ats:10: "), "{failed:?}");
    assert_eq!(mover(&world, one).at, 0.0);
    world.get_mut::<Mover>(one).unwrap().count = 2;
    assert_eq!(tick(&mut script, &mut world), []);
    let after = mover(&world, one);
    assert_eq!((after.at, after.speed), (1.0, 3.0));
}

/// A first value that uses the ones before it is worked out after the values of the scene are in.
#[test]
fn first_values_follow_the_scene() {
    let lines = "
const HALF = 0.5

func twice(x: float) -> float:
    return x * 2

component Health:
    uses m: Mover
    export var maximum = 100.0
    pub var current = maximum
    var low = twice(current) * HALF * HALF
    var known = twice_two()
    var place: f32 = m.at + entity.position.x

    on tick:
        current -= 1.0
"
    .replace("twice_two()", "min(HALF, 2.0)");
    let mut script = load(&lines);
    let mut world = World::new();
    let one = carrier(&mut world, "Health", &[]);
    let two = carrier(&mut world, "Health", &[("maximum", Value::Float(40.0))]);
    world.get_mut::<Mover>(two).unwrap().at = 0.25;
    world.get_mut::<LocalTransform>(two).unwrap().translation = Vec3::new(1.0, 2.0, 3.0);
    for _ in 0..2 {
        assert_eq!(tick(&mut script, &mut world), []);
    }
    let of = |e, name| value(&world, e, "Health", name);
    assert_eq!(of(one, "current"), Some(Value::Float(98.0)));
    assert_eq!(of(two, "current"), Some(Value::Float(38.0)));
    assert_eq!(of(two, "low"), Some(Value::Float(20.0)));
    assert_eq!(of(two, "known"), Some(Value::Float(0.5)));
    assert_eq!(of(two, "place"), Some(Value::Float(1.25)));
}

#[test]
fn a_component_runs_only_beside_the_ones_it_uses() {
    let script = load(
        "
component Slow:
    uses var m: Mover
    uses s: Stunned

    on tick:
        m.at += s.left + entity.position.y
",
    );
    let uses: Vec<&str> = script.behaviours()[0].uses().collect();
    assert_eq!(uses, ["Mover", "Stunned", "LocalTransform"]);
    assert_eq!(ScriptHost::writes(&script), ["Mover"]);
    assert_eq!(ScriptHost::reads(&script), ["Stunned", "LocalTransform"]);
    assert!(script.writes_only_its_entity());
    let mut script = script;
    let mut world = World::new();
    let alone = carrier(&mut world, "Slow", &[]);
    let both = carrier(&mut world, "Slow", &[]);
    world.insert(both, Stunned { left: 2.0 });
    assert_eq!(tick(&mut script, &mut world), []);
    assert_eq!(mover(&world, alone).at, 0.0);
    assert_eq!(mover(&world, both).at, 2.0);
}

#[test]
fn entity_is_the_one_that_carries_it() {
    let mut script = load(
        "
component Lift:
    export var speed = 2.0

    on tick:
        entity.position.y += speed * dt
        entity.scale.x = entity.position.y

system sink(m: Mover, without Stunned):
    if m.on:
        entity.position.z -= 1
",
    );
    let mut world = World::new();
    let one = carrier(&mut world, "Lift", &[]);
    let two = world.spawn((Mover::default(), LocalTransform::default()));
    let two = two.unwrap();
    world.get_mut::<Mover>(two).unwrap().on = true;
    assert_eq!(tick(&mut script, &mut world), []);
    let at = |e| world.get::<LocalTransform>(e).unwrap().clone();
    assert_eq!(at(one).translation, Vec3::new(0.0, 2.0 * DT, 0.0));
    assert_eq!(at(one).scale.x, 2.0 * DT);
    assert_eq!(at(two).translation, Vec3::new(0.0, 0.0, -1.0));
}

/// Several components in a file, with fields and functions of the same names, beside a system.
#[test]
fn the_components_of_a_file_are_apart() {
    let mut script = load(
        "
component Up:
    uses var m: Mover
    export var step = 1
    var at = 0

    on tick: move()

    func move():
        at += step
        m.count += at

component Down:
    uses var m: Mover
    export var step = 10
    var at = 0

    on start:
        at = 100

    on tick:
        move()

    func move():
        at -= step
        m.count += at

system mark(var m: Mover):
    m.small += 1

component Data:
    export var name = \"x\"
",
    );
    let names: Vec<&str> = script.behaviours().iter().map(|b| b.component()).collect();
    assert_eq!(names, ["Up", "Down", "Data"]);
    let mut world = World::new();
    let up = carrier(&mut world, "Up", &[]);
    let down = carrier(&mut world, "Down", &[("step", Value::Int(1))]);
    let both = carrier(&mut world, "Up", &[]);
    world
        .get_mut::<Behaviours>(both)
        .unwrap()
        .carry("Down", Vec::new());
    let plain = world.spawn((Mover::default(),)).unwrap();
    for _ in 0..2 {
        assert_eq!(tick(&mut script, &mut world), []);
    }
    let count = |e| mover(&world, e).count;
    assert_eq!((count(up), count(down)), (1 + 2, 99 + 98));
    assert_eq!((count(both), count(plain)), (3 + 90 + 80, 0));
    assert!([up, down, both, plain]
        .iter()
        .all(|e| mover(&world, *e).small == 2));
    assert_eq!(
        component_names("a.ats", "component A:\n  pass\ncomponent B:\n"),
        ["A", "B"]
    );
}

#[test]
fn texts_are_fields_like_the_numbers() {
    let mut script = load(
        "
component Named:
    uses var m: Mover
    export var name = \"red\"
    var seen = \"\"

    on tick:
        if m.on:
            name = \"blue\"
        seen = \"{seen}{name}.\"
        for i in range(m.count):
            seen = \"{seen}{seen}\"
",
    );
    let mut world = World::new();
    let one = carrier(&mut world, "Named", &[]);
    let two = carrier(&mut world, "Named", &[("name", Value::Str("green".into()))]);
    world.get_mut::<Mover>(two).unwrap().on = true;
    for _ in 0..2 {
        assert_eq!(tick(&mut script, &mut world), []);
    }
    let of = |world: &World, e, name| value(world, e, "Named", name);
    let text = |t: &str| Some(Value::Str(t.to_owned()));
    assert_eq!(of(&world, one, "seen"), text("red.red."));
    assert_eq!(of(&world, one, "name"), text("red"));
    assert_eq!(of(&world, two, "seen"), text("blue.blue."));
    assert_eq!(of(&world, two, "name"), text("blue"));
    // An entity keeps texts up to a length; past it the call fails and nothing of it stays.
    world.get_mut::<Mover>(one).unwrap().count = 13;
    let failed = tick(&mut script, &mut world);
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert_eq!(failed[0].0, Some(one));
    assert!(failed[0].1.contains("does not fit in `seen`"), "{failed:?}");
    assert_eq!(of(&world, one, "seen"), text("red.red."));
}

/// The two roads (columns on every worker, and one entity after the other when a shared value is
/// written) give the same world on any number of threads.
#[test]
fn components_give_one_world_on_any_number_of_threads() {
    let own = "
component Grow:
    uses var m: Mover
    export var at = 1.0
    pub var top = at * 3.0
    var name = \"\"

    on start:
        at += 0.5

    on tick:
        at = at * 1.5 + top
        name = \"{name}{at} \"
        m.at = at
";
    let one_by_one = format!(
        "{}\nshared var seen = 0\n",
        own.replace(
            "        m.at = at\n",
            "        m.at = at\n        seen += 1\n"
        )
    );
    let mut all = Vec::new();
    for lines in [own, &one_by_one] {
        assert_eq!(load(lines).writes_only_its_entity(), lines == own);
        for threads in [1, 2, 4, 8] {
            let mut script = load(lines);
            let mut world = World::new();
            let entities: Vec<Entity> = (0..3000)
                .map(|i| carrier(&mut world, "Grow", &[("at", Value::Float(f64::from(i)))]))
                .collect();
            for _ in 0..3 {
                assert_eq!(tick_on(&mut script, &mut world, threads), []);
            }
            let of = |e: &Entity| {
                let carried = world.get::<Behaviours>(*e).unwrap().to_value();
                (mover(&world, *e).at.to_bits(), carried)
            };
            all.push(entities.iter().map(of).collect::<Vec<_>>());
        }
    }
    assert!(all.windows(2).all(|w| w[0] == w[1]));
}

#[test]
fn a_live_edit_keeps_field_values() {
    let old = "
component Health:
    export var maximum = 50.0
    var current = maximum
    var hits = 0
    var gone = 1

    on start:
        hits = 5

    on tick:
        current -= 1.0
        hits += 1
";
    let mut script = load(old);
    let mut world = World::new();
    let one = carrier(&mut world, "Health", &[("maximum", Value::Float(8.0))]);
    assert_eq!(tick(&mut script, &mut world), []);
    // `current` has another name, `half` is new, and `on start` does not run again.
    let new = "
component Health:
    export var half = 1.0
    export var maximum = 60.0
    @was(\"current\")
    var life = maximum
    var top = maximum * 2.0
    var hits = 0

    on start:
        hits = 5

    on tick:
        life -= half
        hits += 1
";
    let mut next_one = load(new);
    let carry = next_one.take_over(&script).unwrap();
    assert_eq!(carry.kept, ["maximum", "life", "hits"]);
    assert_eq!(carry.added, ["half", "top"]);
    assert_eq!(carry.dropped, ["gone"]);
    assert_eq!(tick(&mut next_one, &mut world), []);
    let of = |name| value(&world, one, "Health", name);
    assert_eq!(of("maximum"), Some(Value::Float(8.0)));
    assert_eq!(of("life"), Some(Value::Float(6.0)));
    assert_eq!(of("top"), Some(Value::Float(16.0)), "its first value");
    assert_eq!(of("hits"), Some(Value::Int(7)));
    assert_eq!(of("gone"), None);
}

#[test]
fn a_live_edit_does_not_change_which_components_there_are() {
    let one = "component A:\n    var a = 0\n";
    let two = "component A:\n    var a = 0\n\ncomponent B:\n    var a = 0\n";
    let system = "system f(var m: Mover):\n    m.at = 1\n";
    let error = |old: &str, new: &str| next(&load(old), new).unwrap_err().to_string();
    assert!(error(one, two).contains("`B`"), "{}", error(one, two));
    assert!(error(two, one).contains("`B`"), "{}", error(two, one));
    assert!(error(one, system).contains("no longer a behaviour"));
    assert!(error(system, one).contains("now a behaviour"));
    let (old, mut new) = (load(two), load(two));
    let carry = new.take_over(&old).unwrap();
    assert_eq!(carry.kept, ["A.a", "B.a"]);
}

/// What a save writes comes back whole: private values and what already happened once.
#[test]
fn a_save_keeps_every_field() {
    let lines = "
component Health:
    uses var m: Mover
    export var maximum = 50.0
    var current = maximum
    var name = \"a\"

    on start:
        m.count += 1

    on tick:
        current -= 1.0
        name = \"{name}b\"
";
    let mut script = load(lines);
    let mut world = World::new();
    let one = carrier(&mut world, "Health", &[]);
    assert_eq!(tick(&mut script, &mut world), []);
    let saved = world.get::<Behaviours>(one).unwrap().to_value();
    let mut back = Behaviours::default();
    back.apply(&saved).unwrap();
    assert_eq!(back.to_value(), saved);
    world.insert(one, back);
    let mut again = load(lines);
    assert_eq!(tick(&mut again, &mut world), []);
    let of = |name| value(&world, one, "Health", name);
    assert_eq!(of("current"), Some(Value::Float(48.0)));
    assert_eq!(of("name"), Some(Value::Str("abb".to_owned())));
    assert_eq!(mover(&world, one).count, 1, "it started once");
}

#[test]
fn a_not_a_number_is_never_a_field() {
    let mut script = load(
        "
component Root:
    uses m: Mover
    var last = 1.0

    on tick:
        last = sqrt(m.at)
",
    );
    let mut world = World::new();
    let one = carrier(&mut world, "Root", &[]);
    world.get_mut::<Mover>(one).unwrap().at = -1.0;
    let failed = tick(&mut script, &mut world);
    assert!(failed[0].1.contains("`last` would get"), "{failed:?}");
    assert_eq!(value(&world, one, "Root", "last"), Some(Value::Float(1.0)));
}

/// A version of a script is the one its entities are bound to, whatever the languages say.
#[test]
fn two_versions_are_two_exports() {
    let (a, b) = (load(COUNTER), load(COUNTER));
    let of = |s: &ScriptSystem| -> Arc<Exports> { Arc::clone(s.behaviours()[0]) };
    assert!(!Arc::ptr_eq(&of(&a), &of(&b)));
    assert_eq!(of(&a), of(&b));
    assert!(ScriptSystem::load("a.ats", HEADER, &super::world::bindings()).is_ok());
}

/// A component with these parts, and the one message about it.
fn wrong(parts: &str) -> String {
    let parts = parts.replace('\n', "\n    ");
    message(&format!("component Lamp:\n    {parts}\n"))
}

/// The lines of a component with what is said of them.
const PARTS: &[(&str, &str)] = &[
    ("var a: int", "`a` has no first value"),
    ("export var a = b\nvar b = 1", "known only while it runs"),
    (
        "var a = b\nvar b = 1",
        "The first value of `a` uses `b`, which has none yet",
    ),
    (
        "var a = f()\nfunc f() -> int:\n    return 1",
        "The first value of `a` uses `f`",
    ),
    ("var a: int = a", "The first value of `a` uses `a`"),
    ("var a = dt", "`dt` is the length of a step"),
    ("var a: i8 = 128", "`128` does not fit in `i8`"),
    (
        "export var a: Vec3",
        "A value of several numbers is not built yet: package ATS-4",
    ),
    (
        "export var a: Sound",
        "An asset in a field is not built yet: package IN-12k",
    ),
    (
        "var a: Entity",
        "An entity as a value is not built yet: package ATS-11",
    ),
    (
        "var a = 1\nvar a = 2",
        "Line 4 names `a` again, and line 3 already did",
    ),
    ("var a = 1\nfunc a():\n    pass", "Line 4 names `a` again"),
    (
        "on start: pass\non start: pass",
        "`Lamp` already has `on start` on line 3",
    ),
    (
        "on tick: pass\non tick: pass",
        "`Lamp` already has `on tick`",
    ),
    ("on stop: pass", "`on stop` is not built yet: package ATS-8"),
    (
        "on Damaged(hit): pass",
        "`on` an event is not built yet: package ATS-8",
    ),
    ("on start:\n    let a = dt", "`dt` is the length of a step"),
    ("func f():\n    let a = dt", "`dt` is the length of a step"),
    ("uses m: Mover\nuses var n: Mover", "asked for twice"),
    ("uses m: Nothing", "no component `Nothing`"),
    (
        "uses m: Mover\non tick:\n    m.at = 1",
        "To change it, write `uses var m: Mover`",
    ),
    (
        "on tick:\n    entity.postion.x = 1",
        "`entity` has no `postion`. Did you mean `position`?",
    ),
    (
        "on tick:\n    entity.position.w = 1",
        "`entity.position` has no `w`",
    ),
    (
        "on tick:\n    let a = entity.position",
        "A value of several numbers",
    ),
    (
        "on tick:\n    let a = entity",
        "`entity` as a value is not built yet: package ATS-11",
    ),
    (
        "@rnage(0, 1)\nexport var a = 1",
        "There is no `@rnage`. Did you mean `range`?",
    ),
    ("@glow\nexport var a = 1", "There is no `@glow`"),
    (
        "@replicate\nvar a = 1",
        "`@replicate` is not built yet: package NW-17",
    ),
    (
        "@range(0, 1)\nvar a = 1",
        "`@range` does nothing here: it is for a field the inspector shows",
    ),
    (
        "@range(0, 1)\nfunc f():\n    pass",
        "`@range` does nothing here: it is for a field of a component",
    ),
    (
        "@step(1) @step(2)\nexport var a = 1",
        "the field already has one",
    ),
    ("@range(1)\nexport var a = 1", "`@range` takes two numbers"),
    (
        "@range(2, 1)\nexport var a = 1",
        "`@range` takes two numbers",
    ),
    (
        "@step(0)\nexport var a = 1",
        "`@step` takes one number above zero",
    ),
    ("@unit(3)\nexport var a = 1", "`@unit` takes one text"),
    ("@unit(\"\")\nexport var a = 1", "`@unit` takes one text"),
    ("@was(\"\")\nvar a = 1", "`@was` takes an earlier name"),
    ("@hidden(1)\nexport var a = 1", "`@hidden` takes no value"),
    (
        "@range(min: 0, max: 1)\nexport var a = 1",
        "`@range` takes two numbers",
    ),
];

/// The same of a whole file.
const LINES: &[(&str, &str)] = &[
    (
        "func f() -> float:\n    return entity.position.x\n",
        "`entity.position.x` is known only in a component or a system",
    ),
    (
        "const A = 1\n\ncomponent B:\n    var a = 1\n\nfunc a():\n    pass\n",
        "Line 5 names `a` again, and line 7",
    ),
    (
        "component B:\n    var a = 1\n\nfunc f() -> int:\n    return a\n",
        "Nothing here is named `a`",
    ),
    (
        "component B:\n    pass\n\ncomponent B:\n    pass\n",
        "Line 5 names `B` again",
    ),
    (
        "component B:\n    pass\n\nfunc f():\n    let a = B\n",
        "A component as a value is not built yet: package ATS-11",
    ),
    ("@range(0, 5)\nconst A = 2\n", "`@range` does nothing here"),
    (
        "component B:\n    pass\n\nsystem f(m: Mover):\n    entity.position.x = 1\n    let a = b\n",
        "Nothing here is named `b`",
    ),
    (
        "system f(m: Mover, t: LocalTransform):\n    entity.position.x = 1\n",
        "write `var t: LocalTransform`",
    ),
];

#[test]
fn what_is_wrong_in_a_component_is_said() {
    for (parts, says) in PARTS {
        let found = wrong(parts);
        assert!(found.contains(says), "{parts}\n{found}");
    }
    for (lines, says) in LINES {
        let found = message(lines);
        assert!(found.contains(says), "{lines}\n{found}");
    }
}

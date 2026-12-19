//! The game value calls of a script (`value_set_number`, `value_set_bool`, `value_number`,
//! `value_bool`) and `ui_shown` (game script calls, GS-1a): a value belongs to the run, a call
//! reads the values as they were at its start, and its writes reach the run in call order only
//! when it ends well.

use std::cell::RefCell;
use std::collections::BTreeMap;

use super::{at_rest, get, load, load_error, mover, types};
use atlas_ecs::World;
use atlas_script_as::{
    value_name_ok, EntitySinks, Frame, GameValue, GameValues, UiScreens, MAX_VALUES, MAX_VALUE_NAME,
};

/// The values of a run: what it holds, and the writes each call that ended well sent.
#[derive(Default)]
struct Store {
    values: RefCell<BTreeMap<String, GameValue>>,
    sent: RefCell<Vec<Vec<(String, GameValue)>>>,
}

impl GameValues for Store {
    fn value(&self, name: &str) -> Option<GameValue> {
        self.values.borrow().get(name).copied()
    }

    fn count(&self) -> usize {
        self.values.borrow().len()
    }

    fn send(&self, writes: Vec<(String, GameValue)>) {
        let mut values = self.values.borrow_mut();
        for (name, value) in &writes {
            values.insert(name.clone(), *value);
        }
        self.sent.borrow_mut().push(writes);
    }
}

fn frame() -> Frame<'static> {
    Frame {
        dt: 0.5,
        actions: &at_rest,
        screens: None,
        sounds: None,
        saves: None,
    }
}

fn sinks(store: &Store) -> EntitySinks<'_> {
    EntitySinks {
        values: Some(store),
        ..EntitySinks::default()
    }
}

fn number(store: &Store, name: &str) -> Option<f64> {
    match store.value(name) {
        Some(GameValue::Number(n)) => Some(n),
        _ => None,
    }
}

#[test]
fn a_value_set_by_a_call_is_read_by_the_next_call() {
    let mut world = World::new();
    let a = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let b = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let c = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let mut system = load(
        "void tick(Mover& m) {
            m.speed = value_number(\"course.clock\");
            m.active = value_bool(\"course.on\");
            bool taken = value_set_number(\"course.clock\", value_number(\"course.clock\") + 1.5);
            if (taken) m.count += 1;
            if (value_set_bool(\"course.on\", true)) m.count += 10;
            // Inside the call the values are still the ones at its start.
            m.offset.x = value_number(\"course.clock\");
            if (value_bool(\"course.clock\")) m.count += 100;
            if (value_number(\"course.on\") != 0) m.count += 1000;
            if (value_number(\"never.set\") != 0 || value_bool(\"never.set\")) m.count += 10000;
        }",
    );
    let store = Store::default();
    let failures = system.run_with_sinks(&mut world, &types(), &frame(), sinks(&store));
    assert!(failures.is_empty(), "{failures:?}");
    let (a, b, c) = (get(&world, a), get(&world, b), get(&world, c));
    assert_eq!(
        (a.speed, a.active, a.offset.x, a.count),
        (0.0, false, 0.0, 11)
    );
    assert_eq!(
        (b.speed, b.active, b.offset.x, b.count),
        (1.5, true, 1.5, 11)
    );
    assert_eq!(
        (c.speed, c.active, c.offset.x, c.count),
        (3.0, true, 3.0, 11)
    );
    assert_eq!(number(&store, "course.clock"), Some(4.5));
    assert_eq!(store.value("course.on"), Some(GameValue::Bool(true)));
    assert_eq!(
        store.sent.borrow()[0],
        [
            ("course.clock".to_owned(), GameValue::Number(1.5)),
            ("course.on".to_owned(), GameValue::Bool(true)),
        ],
        "the writes of a call, in call order"
    );
    // Setting the other kind replaces the value.
    let mut flip = load("void tick() { value_set_bool(\"course.clock\", false); }");
    assert!(flip
        .run_with_sinks(&mut world, &types(), &frame(), sinks(&store))
        .is_empty());
    assert_eq!(store.value("course.clock"), Some(GameValue::Bool(false)));
    // Without a values sink a write is refused and a read is the default.
    let mut alone = load(
        "void tick(Mover& m) {
            m.count = 0;
            if (value_set_number(\"x\", 1)) m.count += 1;
            if (value_set_bool(\"y\", true)) m.count += 2;
            m.speed = value_number(\"course.clock\") + 7;
        }",
    );
    assert!(alone
        .run_with_sinks(&mut world, &types(), &frame(), EntitySinks::default())
        .is_empty());
    let after = world.get::<super::Mover>(world.iter_entities().next().unwrap());
    assert_eq!(after.map(|m| (m.count, m.speed)), Some((0, 7.0)));
}

#[test]
fn a_failed_call_sets_no_value() {
    let mut world = World::new();
    world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let failing = world.spawn((mover(0.0, 0.0, 7),)).unwrap();
    world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let mut system = load(
        "void tick(Mover& m) {
            value_set_number(\"seen\", value_number(\"seen\") + 1);
            value_set_bool(\"failed\", m.count == 7);
            if (m.count == 7) { int zero = 0; m.count = 1 / zero; }
        }",
    );
    let store = Store::default();
    let failures = system.run_with_sinks(&mut world, &types(), &frame(), sinks(&store));
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].entity, Some(failing));
    assert_eq!(number(&store, "seen"), Some(2.0));
    assert_eq!(store.value("failed"), Some(GameValue::Bool(false)));
    assert_eq!(store.sent.borrow().len(), 2, "the failed call sent nothing");
    assert_eq!(
        store.sent.borrow()[1],
        [
            ("seen".to_owned(), GameValue::Number(2.0)),
            ("failed".to_owned(), GameValue::Bool(false)),
        ],
        "nor do its writes reach the next call's"
    );
}

#[test]
fn a_value_name_outside_the_rule_is_refused() {
    let longest = "n".repeat(MAX_VALUE_NAME);
    let longer = "n".repeat(MAX_VALUE_NAME + 1);
    assert_eq!(MAX_VALUE_NAME, 64);
    for good in [
        "a",
        "course.clock",
        "Options_2.volume",
        ".x.",
        "_",
        longest.as_str(),
    ] {
        assert!(value_name_ok(good), "{good}");
    }
    for bad in ["", "a-b", "a/b", "a b", "a\u{f1}o", "a:b", longer.as_str()] {
        assert!(!value_name_ok(bad), "{bad}");
    }
    let mut world = World::new();
    let a = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let mut system = load(&format!(
        "void tick(Mover& m) {{
            if (value_set_number(\"a-b\", 1)) m.count += 1;
            if (value_set_bool(\"a/b\", true)) m.count += 10;
            if (value_set_number(\"{longer}\", 1)) m.count += 100;
            if (value_set_number(\"{longest}\", 2)) m.count += 1000;
            m.speed = value_number(\"a-b\");
        }}"
    ));
    let store = Store::default();
    assert!(system
        .run_with_sinks(&mut world, &types(), &frame(), sinks(&store))
        .is_empty());
    assert_eq!((get(&world, a).count, get(&world, a).speed), (1000, 0.0));
    assert_eq!(store.count(), 1);
    assert_eq!(number(&store, &longest), Some(2.0));
    // A name is a string literal, as an action's.
    let error = load_error("void tick() { value_set_number(\"a\" + \"b\", 1); }");
    assert_eq!(error.code().to_string(), "ATL-LANG-0011");
}

#[test]
fn a_non_finite_number_is_refused() {
    let mut world = World::new();
    let a = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let mut system = load(
        "void tick(Mover& m) {
            double zero = 0;
            if (value_set_number(\"x\", 1.0 / zero)) m.count += 1;
            if (value_set_number(\"x\", -1.0 / zero)) m.count += 10;
            if (value_set_number(\"x\", zero / zero)) m.count += 100;
            if (value_set_number(\"y\", 1e308)) m.count += 1000;
        }",
    );
    let store = Store::default();
    assert!(system
        .run_with_sinks(&mut world, &types(), &frame(), sinks(&store))
        .is_empty());
    assert_eq!(get(&world, a).count, 1000);
    assert_eq!(store.value("x"), None);
    assert_eq!(number(&store, "y"), Some(1e308));
}

#[test]
fn values_stop_at_the_cap() {
    assert_eq!(MAX_VALUES, 1024);
    let store = Store::default();
    for k in 0..MAX_VALUES - 1 {
        store
            .values
            .borrow_mut()
            .insert(format!("v{k}"), GameValue::Number(0.0));
    }
    let mut world = World::new();
    let a = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let b = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    // One new name fits; a second new name in the same call does not; a name already set,
    // or already taken by this call, always does.
    let mut system = load(
        "void tick(Mover& m) {
            if (value_set_number(\"new.a\", 1)) m.count += 1;
            if (value_set_number(\"new.b\", 1)) m.count += 10;
            if (value_set_bool(\"v0\", true)) m.count += 100;
            if (value_set_number(\"new.a\", 2)) m.count += 1000;
        }",
    );
    assert!(system
        .run_with_sinks(&mut world, &types(), &frame(), sinks(&store))
        .is_empty());
    assert_eq!(get(&world, a).count, 1101);
    // The run now holds the cap: the next call sets `new.a`, which the run holds, and still
    // not `new.b`.
    assert_eq!(get(&world, b).count, 1101);
    assert_eq!(store.count(), MAX_VALUES);
    assert_eq!(number(&store, "new.a"), Some(2.0));
    assert_eq!(store.value("new.b"), None);
}

/// Screens a test shows and hides; `shown` answers from what the calls that ended well set.
struct Shown {
    open: RefCell<BTreeMap<String, bool>>,
}

impl UiScreens for Shown {
    fn has(&self, name: &str) -> bool {
        matches!(name, "menu" | "hud")
    }

    fn set(&self, name: &str, visible: bool) {
        self.open.borrow_mut().insert(name.to_owned(), visible);
    }

    fn shown(&self, name: &str) -> bool {
        self.open.borrow().get(name).copied().unwrap_or(false)
    }
}

#[test]
fn ui_shown_answers_from_the_world_at_the_start_of_the_call() {
    let mut world = World::new();
    let a = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let b = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let mut system = load(
        "void tick(Mover& m) {
            m.active = ui_shown(\"menu\");
            ui_show(\"menu\");
            ui_hide(\"hud\");
            if (ui_shown(\"menu\")) m.count += 1;
            if (ui_shown(\"hud\")) m.count += 10;
            if (ui_shown(\"nowhere\")) m.count += 100;
        }",
    );
    let shown = Shown {
        open: RefCell::new(BTreeMap::from([("hud".to_owned(), true)])),
    };
    let with_screens = Frame {
        screens: Some(&shown),
        ..frame()
    };
    assert!(system.run(&mut world, &types(), &with_screens).is_empty());
    // The first call sees the hud it hides and not the menu it shows; the second call sees
    // what the first one did.
    assert_eq!((get(&world, a).active, get(&world, a).count), (false, 10));
    assert_eq!((get(&world, b).active, get(&world, b).count), (true, 1));
    // Without an interface every screen is hidden.
    let mut world = World::new();
    let c = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    assert!(system.run(&mut world, &types(), &frame()).is_empty());
    assert_eq!((get(&world, c).active, get(&world, c).count), (false, 0));
}

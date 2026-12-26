//! The game value calls of a Lua script (`value_set_number`, `value_set_bool`, `value_number`,
//! `value_bool`) and `ui_shown`, with the semantics of the `.as` ones (GS-1a): the same script
//! in both languages leaves the same values, sends the same writes and answers the same; an
//! argument of the wrong kind fails the call with `ATL-LUA-0010` and sets nothing.

use std::cell::RefCell;
use std::collections::BTreeMap;

use atlas_ecs::{Entity, World};
use atlas_script::{Bindings, EntitySinks, Frame, GameValue, GameValues, UiScreens};
use atlas_script_as::ScriptSystem;

use super::common::{self, at_rest, get, load, mover, Mover};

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

/// Screens whose `shown` answers from what the calls that ended well set.
#[derive(Default)]
struct Shown {
    open: RefCell<BTreeMap<String, bool>>,
}

impl UiScreens for Shown {
    fn has(&self, name: &str) -> bool {
        name == "menu"
    }

    fn set(&self, name: &str, visible: bool) {
        self.open.borrow_mut().insert(name.to_owned(), visible);
    }

    fn shown(&self, name: &str) -> bool {
        self.open.borrow().get(name).copied().unwrap_or(false)
    }
}

const BOTH_AS: &str = "void tick(Mover& m) {
    double zero = 0;
    m.speed = value_number(\"clock\");
    m.active = value_bool(\"on\");
    m.count = 0;
    if (value_set_number(\"clock\", value_number(\"clock\") + m.offset.x)) m.count += 1;
    if (value_set_bool(\"on\", !value_bool(\"on\"))) m.count += 2;
    if (value_set_number(\"bad-name\", 1)) m.count += 4;
    if (value_set_number(\"inf\", 1.0 / zero)) m.count += 8;
    if (value_set_number(\"nan\", zero / zero)) m.count += 16;
    if (value_number(\"clock\") != m.speed) m.count += 32;
    if (value_number(\"on\") != 0 || value_bool(\"clock\")) m.count += 64;
    if (ui_shown(\"menu\")) m.count += 128;
    if (ui_shown(\"nowhere\")) m.count += 256;
    ui_show(\"menu\");
    if (m.offset.x > 9) { int z = 0; m.count = 1 / z; }
}
";

const BOTH_LUA: &str = r#"
access = { writes = { "Mover" } }
function tick(e)
    local m = e.Mover
    m.speed = value_number("clock")
    m.active = value_bool("on")
    m.count = 0
    if value_set_number("clock", value_number("clock") + m.offset.x) then m.count = m.count + 1 end
    if value_set_bool("on", not value_bool("on")) then m.count = m.count + 2 end
    if value_set_number("bad-name", 1) then m.count = m.count + 4 end
    if value_set_number("inf", 1 / 0) then m.count = m.count + 8 end
    if value_set_number("nan", 0 / 0) then m.count = m.count + 16 end
    if value_number("clock") ~= m.speed then m.count = m.count + 32 end
    if value_number("on") ~= 0 or value_bool("clock") then m.count = m.count + 64 end
    if ui_shown("menu") then m.count = m.count + 128 end
    if ui_shown("nowhere") then m.count = m.count + 256 end
    ui_show("menu")
    if m.offset.x > 9 then error("stop") end
end
"#;

/// A world of three movers, the second of which fails its call.
fn world() -> (World, [Entity; 3]) {
    let mut world = World::new();
    let a = world.spawn((mover(0.0, 1.5, 0),)).unwrap();
    let b = world.spawn((mover(0.0, 10.0, 0),)).unwrap();
    let c = world.spawn((mover(0.0, 2.25, 0),)).unwrap();
    (world, [a, b, c])
}

fn frame(screens: &Shown) -> Frame<'_> {
    Frame {
        dt: 0.5,
        actions: &at_rest,
        screens: Some(screens),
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

/// What a run of two ticks left: the movers, the values, the writes sent, the failed entities.
type Outcome = (
    Vec<Mover>,
    BTreeMap<String, GameValue>,
    Vec<Vec<(String, GameValue)>>,
    Vec<Option<Entity>>,
);

#[test]
fn lua_values_match_the_as_values() {
    let types = common::types();
    let mut script =
        ScriptSystem::load("both.as", BOTH_AS, &Bindings::from_registry(&types)).unwrap();
    let mut lua = load(BOTH_LUA);
    let mut outcomes: Vec<Outcome> = Vec::new();
    for as_script in [true, false] {
        let (mut world, entities) = world();
        let (store, shown) = (Store::default(), Shown::default());
        let mut failed = Vec::new();
        for _ in 0..2 {
            let failures = if as_script {
                script.run_with_sinks(&mut world, &types, &frame(&shown), sinks(&store))
            } else {
                lua.run_with_sinks(&mut world, &types, &frame(&shown), sinks(&store))
            };
            failed.extend(failures.into_iter().map(|f| f.entity));
        }
        let movers = entities.iter().map(|e| get(&world, *e)).collect();
        outcomes.push((
            movers,
            store.values.into_inner(),
            store.sent.into_inner(),
            failed,
        ));
    }
    let (movers, values, sent, failed) = &outcomes[0];
    // The second tick: a starts from the clock of the first (1.5 + 2.25; b failed and set
    // nothing) and sees the menu the first tick showed.
    assert_eq!(movers[0].speed, 3.75);
    assert_eq!(movers[0].count, 1 + 2 + 128);
    assert_eq!(movers[2].speed, 5.25);
    assert_eq!(values.get("clock"), Some(&GameValue::Number(7.5)));
    assert_eq!(values.len(), 2, "{values:?}");
    assert_eq!(sent.len(), 4, "two calls a tick end well");
    assert_eq!(failed.len(), 2);
    assert_eq!(
        outcomes[1], outcomes[0],
        "the Lua script leaves what the .as script leaves"
    );
}

/// Runs `text` once over one mover with the values in `store`; returns the failures' codes.
fn run_one(text: &str, store: &Store) -> Vec<String> {
    let mut world = World::new();
    world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let mut system = load(text);
    let shown = Shown::default();
    system
        .run_with_sinks(&mut world, &common::types(), &frame(&shown), sinks(store))
        .into_iter()
        .map(|f| f.error.code().to_string())
        .collect()
}

#[test]
fn lua_value_calls_refuse_values_of_the_wrong_kind() {
    for call in [
        r#"value_set_number("x", "5")"#,
        r#"value_set_number("x", true)"#,
        r#"value_set_number("x", nil)"#,
        r#"value_set_bool("x", 1)"#,
        r#"value_set_bool("x", "true")"#,
        r#"value_set_bool("x")"#,
        "value_set_number(5, 1)",
        "value_set_bool(nil, true)",
        "value_number(5)",
        "value_bool({})",
        "ui_shown(3)",
    ] {
        let store = Store::default();
        let text = format!(
            "access = {{}}\nfunction tick(e)\n    value_set_number(\"before\", 1)\n    {call}\nend\n"
        );
        assert_eq!(run_one(&text, &store), ["ATL-LUA-0010"], "{call}");
        assert!(
            store.sent.borrow().is_empty(),
            "{call}: the failed call sent nothing"
        );
    }
    // The same calls with arguments of the right kind end well.
    let store = Store::default();
    let text = "access = {}\nfunction tick(e)\n    value_set_number(\"x\", 5)\n    \
                value_set_bool(\"y\", true)\n    value_number(\"x\")\n    value_bool(\"y\")\n    \
                ui_shown(\"menu\")\nend\n";
    assert!(run_one(text, &store).is_empty());
    assert_eq!(store.value("x"), Some(GameValue::Number(5.0)));
    assert_eq!(store.value("y"), Some(GameValue::Bool(true)));
}

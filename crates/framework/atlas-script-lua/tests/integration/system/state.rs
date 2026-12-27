//! The state of a Lua script for a saved game (SV-2): the globals it made, its random
//! generator, what has no written form and where, the limits, and the way back.

use std::fmt::Write as _;

use super::common::{load, mover, run};
use atlas_ecs::World;
use atlas_script_lua::{
    LuaCarry, LuaGlobal, LuaKey, LuaState, LuaSystem, LuaValue, STATE_BYTES, STATE_DEPTH,
    STATE_ENTRIES,
};
use proptest::prelude::*;

/// A script that does `body` each tick, after `first` at its load.
fn script(first: &str, body: &str) -> LuaSystem {
    load(&format!(
        "access = {{ writes = {{ \"Mover\" }} }}\n{first}\nfunction tick(e)\n{body}\nend\n"
    ))
}

/// The same after `ticks` ticks.
fn after(first: &str, body: &str, ticks: usize) -> LuaSystem {
    let mut script = script(first, body);
    let mut world = World::new();
    world.spawn((mover(1.0, 0.0, 0),)).unwrap();
    for _ in 0..ticks {
        assert_eq!(run(&mut script, &mut world), []);
    }
    script
}

fn name(text: &str) -> LuaKey {
    LuaKey::Text(text.as_bytes().to_vec())
}

fn global(text: &str, value: LuaValue, late: bool) -> LuaGlobal {
    LuaGlobal {
        name: name(text),
        value,
        late,
    }
}

/// Where the state of the script is refused, and why.
fn refused(first: &str, body: &str) -> (String, String) {
    let unsaved = after(first, body, 1).state().unwrap_err();
    (unsaved.path, unsaved.reason)
}

fn same(system: &LuaSystem, state: &LuaState) -> LuaSystem {
    let (again, carry) = system.restored(state).unwrap();
    assert_eq!(carry, LuaCarry::default());
    assert_eq!(&again.state().unwrap(), state);
    again
}

#[test]
fn a_script_without_globals_has_no_state() {
    let system = after("local t = {}\nfunction help() end", "t[1] = help()", 3);
    assert!(system.state().unwrap().is_empty());
    assert_eq!(system.state().unwrap(), LuaState::default());
}

#[test]
fn the_state_is_every_global_the_script_made_in_key_order() {
    let system = after(
        "n = 1\nt = { 5, b = {}, a = \"x\", f = function() end, cut = { 1 } }\nleft = 1",
        "n = n + 0.5\nt[3] = true\nt.b.c = 1\nt.cut = nil\nleft = nil\nnew = -2\n_G[3] = 1",
        1,
    );
    let state = system.state().unwrap();
    let table = LuaValue::Table(vec![
        (LuaKey::Int(1), LuaValue::Int(5)),
        (LuaKey::Int(3), LuaValue::Bool(true)),
        (name("a"), LuaValue::Text(b"x".to_vec())),
        (
            name("b"),
            LuaValue::Table(vec![(name("c"), LuaValue::Int(1))]),
        ),
        (name("cut"), LuaValue::Gone),
    ]);
    let expected = vec![
        LuaGlobal {
            name: LuaKey::Int(3),
            value: LuaValue::Int(1),
            late: true,
        },
        global("left", LuaValue::Gone, false),
        global("n", LuaValue::Float(1.5), false),
        global("new", LuaValue::Int(-2), true),
        global("t", table, false),
    ];
    assert_eq!(state.globals, expected);
    assert_eq!(state.random, None, "no random number was drawn");
    same(&system, &state);
}

#[test]
fn a_restored_script_goes_on_as_the_one_that_was_saved() {
    let first = "bag = { list = {} }\nsum = 0\nlocal alias <const> = bag";
    let body = "alias.list[#alias.list + 1] = math.random(1000)\nsum = sum + math.random()
        e.Mover.speed = sum + #bag.list";
    let mut system = after(first, body, 5);
    let state = system.state().unwrap();
    assert!(state.random.is_some());
    let mut again = same(&system, &state);
    let mut worlds = [World::new(), World::new()];
    for world in &mut worlds {
        world.spawn((mover(1.0, 0.0, 0),)).unwrap();
    }
    for _ in 0..4 {
        assert_eq!(run(&mut system, &mut worlds[0]), []);
        assert_eq!(run(&mut again, &mut worlds[1]), []);
        assert_eq!(system.state().unwrap(), again.state().unwrap());
    }
}

#[test]
fn a_changed_file_keeps_what_both_have_and_names_the_rest() {
    let old = after("a = 1\ngone = 2\nkind = 3\nhelp = 1", "made = a", 1);
    let state = old.state().unwrap();
    let new = script(
        "a = 7\nkind = \"text\"\nfresh = { 1 }\nfunction help() end",
        "",
    );
    let (again, carry) = new.restored(&state).unwrap();
    assert_eq!(carry.added, ["fresh"]);
    assert_eq!(carry.dropped, ["gone"]);
    let ints = [("a", 1), ("help", 1), ("kind", 3), ("made", 1)];
    let found = again.state().unwrap().globals;
    for (key, value) in ints {
        let held = found.iter().find(|g| g.name == name(key)).unwrap();
        assert_eq!(held.value, LuaValue::Int(value), "{key}");
    }
    // The script it was asked of did not change.
    assert_eq!(
        new.state().unwrap().globals[0],
        global("a", LuaValue::Int(7), false)
    );
}

#[test]
fn the_engine_s_names_count_only_when_the_script_changed_them() {
    let system = after(
        "m = math\ng = _G\nsafe = { m = math }",
        "local x = math.pi",
        1,
    );
    let names: Vec<LuaGlobal> = system.state().unwrap().globals;
    let safe = LuaValue::Table(vec![]);
    assert_eq!(names, [global("safe", safe, false)]);
    let system = after("math.twice = 2", "math.pi = 3", 1);
    let state = system.state().unwrap();
    let [math] = state.globals.as_slice() else {
        panic!("{state:?}");
    };
    let LuaValue::Table(entries) = &math.value else {
        panic!("{math:?}");
    };
    assert!(entries.contains(&(name("pi"), LuaValue::Int(3))));
    same(&system, &state);
    // A function of the engine it replaced has no written form.
    let (path, _) = refused("", "math.sin = function() end");
    assert_eq!(path, "math.sin");
    // The declaration of its components, changed while it ran.
    let state = after("", "access.more = 1", 1).state().unwrap();
    assert_eq!(state.globals.len(), 1);
}

#[test]
fn what_has_no_written_form_is_refused_by_its_path() {
    let (path, reason) = refused(
        "t = { { on = function() end } }",
        "t[1].on = function() end",
    );
    assert_eq!(path, "t[1].on");
    assert!(reason.contains("function"), "{reason}");
    let (path, _) = refused("function help() end", "help = function() end");
    assert_eq!(path, "help");
    // The same function at another place is not where the file put it.
    let (path, _) = refused("function help() end", "other = help");
    assert_eq!(path, "other");
    let (path, reason) = refused("", "t = { a = setmetatable({}, { __index = {} }) }");
    assert_eq!(path, "t.a");
    assert!(reason.contains("metatable"), "{reason}");
    let (path, reason) = refused("", "t = { [\"a key\"] = {} }; t[\"a key\"][4] = t");
    assert_eq!(path, "t[\"a key\"][4]");
    assert!(reason.contains("another name"), "{reason}");
    for key in ["1.5", "true", "{}"] {
        let (path, reason) = refused("", &format!("t = {{ x = {{ [{key}] = 1 }} }}"));
        assert_eq!(path, "t.x", "{key}");
        assert!(
            reason.contains("neither a string nor an integer"),
            "{reason}"
        );
    }
    let (path, _) = refused("", "_G[1.5] = 2");
    assert_eq!(path, "_G");
    // A cycle the file made refuses each save too, and does not stop the load.
    let (path, _) = refused("a = {}\na.b = { a = a }", "");
    assert_eq!(path, "a.b.a");
}

#[test]
fn the_limits_of_a_state_are_exact() {
    let nested = |depth: usize| {
        let body =
            format!("t = {{}}; local at = t; for _ = 2, {depth} do at.n = {{}}; at = at.n end");
        after("", &body, 1).state()
    };
    assert!(nested(STATE_DEPTH).is_ok());
    let reason = nested(STATE_DEPTH + 1).unwrap_err().reason;
    assert!(reason.contains(&STATE_DEPTH.to_string()), "{reason}");
    // The global itself is an entry too.
    let wide = |entries: usize| {
        let body = format!("t = {{}}; for i = 1, {entries} do t[i] = true end");
        after("", &body, 1).state()
    };
    assert_eq!(wide(STATE_ENTRIES - 1).map(|_| ()), Ok(()));
    let reason = wide(STATE_ENTRIES).unwrap_err().reason;
    assert!(reason.contains(&STATE_ENTRIES.to_string()), "{reason}");
    let long = |bytes: usize| after("", &format!("t = string.rep(\"x\", {bytes})"), 1).state();
    assert!(long(STATE_BYTES - 1).is_ok(), "its name is one byte");
    let reason = long(STATE_BYTES).unwrap_err().reason;
    assert!(reason.contains(&STATE_BYTES.to_string()), "{reason}");
}

#[test]
fn a_state_that_the_script_cannot_have_is_refused() {
    let system = script("", "");
    let even = LuaState {
        random: Some([1, 2]),
        ..LuaState::default()
    };
    assert!(system.restored(&even).is_err());
    // More than the memory of a script: its own refusal, and nothing is lost.
    let long = |n: u32| {
        global(
            &format!("g{n:02}"),
            LuaValue::Text(vec![b'x'; 8 << 20]),
            true,
        )
    };
    let much = LuaState {
        random: None,
        globals: (0..40).map(long).collect(),
    };
    let error = system.restored(&much).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-LUA-0006", "{error}");
    assert!(system.state().unwrap().is_empty());
}

fn any_value() -> impl Strategy<Value = LuaValue> {
    let key = prop_oneof![
        (-3i64..9).prop_map(LuaKey::Int),
        any::<i64>().prop_map(LuaKey::Int),
        proptest::collection::vec(any::<u8>(), 0..5).prop_map(LuaKey::Text),
    ];
    let leaf = prop_oneof![
        any::<bool>().prop_map(LuaValue::Bool),
        any::<i64>().prop_map(LuaValue::Int),
        any::<u64>().prop_map(|bits| LuaValue::Float(f64::from_bits(bits))),
        proptest::collection::vec(any::<u8>(), 0..5).prop_map(LuaValue::Text),
    ];
    leaf.prop_recursive(5, 40, 6, move |inner| {
        proptest::collection::btree_map(key.clone(), inner, 0..6)
            .prop_map(|entries| LuaValue::Table(entries.into_iter().collect()))
    })
}

/// A state as text with the bits of its numbers, since NaN is not equal to itself. Every NaN is the one of the engine: a
/// script never gives back the bits of another (L-script-lua-27).
fn bits(value: &LuaValue, out: &mut String) {
    use std::fmt::Write as _;
    match value {
        LuaValue::Float(f) => write!(out, "f{:x} ", atlas_math::one_nan_bits(*f)).unwrap(),
        LuaValue::Table(entries) => {
            for (key, value) in entries {
                write!(out, "{key:?} ").unwrap();
                bits(value, out);
            }
            out.push(';');
        }
        other => write!(out, "{other:?} ").unwrap(),
    }
}

proptest! {
    #[test]
    fn any_state_is_read_back_bit_for_bit(
        values in proptest::collection::vec(any_value(), 1..5),
        random in any::<(u64, u64)>(),
    ) {
        let system = script("", "");
        let named = values.into_iter().enumerate();
        let state = LuaState {
            random: Some([random.0, random.1 | 1]),
            globals: named.map(|(i, v)| global(&format!("g{i}"), v, true)).collect(),
        };
        let (again, _) = system.restored(&state).unwrap();
        let found = again.state().unwrap();
        prop_assert_eq!(found.random, state.random);
        let text = |state: &LuaState| {
            let mut out = String::new();
            for global in &state.globals {
                write!(out, "{:?} ", global.name).unwrap();
                bits(&global.value, &mut out);
            }
            out
        };
        prop_assert_eq!(text(&found), text(&state));
    }
}

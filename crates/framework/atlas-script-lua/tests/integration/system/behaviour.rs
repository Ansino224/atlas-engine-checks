//! A Lua script that is a behaviour (IN-4, inspector-scripts section 4.2): the fields it exports
//! with their annotations, and the values each entity has of them.

use std::sync::Arc;

use atlas_ecs::{Entity, World};
use atlas_reflect::{FieldRange, FieldSchema, Value};
use atlas_script::{Behaviours, Bindings, ScriptHost, ScriptState};
use atlas_script_as::ScriptSystem;
use atlas_script_lua::LuaSystem;
use proptest::prelude::*;

use super::common::{self, get, load, load_code, mover, run, run_text, try_load};

/// The script of the design.
const SAMPLE: &str = r"access = { writes = { 'Mover' } }

--- Metres per second.
---@range 0 20
---@step 0.1
---@unit m/s
---@group Movement
export.speed = 2.0

--- How many jumps before landing.
--- One is no double jump.
---@range 1 3
export.jumps = 2

---@advanced
---@group
export.debug_draw = false

---@behaviour
function tick(e)
    e.Mover.speed = e.Mover.speed + export.speed
end
";

/// The same fields in `AngelScript`.
const TWIN: &str = r#"/// Metres per second.
[export, range(0, 20), step(0.1), unit("m/s"), group("Movement")]
double speed = 2.0;

/// How many jumps before landing.
/// One is no double jump.
[export, range(1, 3)]
int64 jumps = 2;

[export, advanced, group("")]
bool debug_draw = false;

[behaviour]
void tick(Mover& m) { m.speed += speed; }
"#;

fn fields(script: &LuaSystem) -> Vec<FieldSchema> {
    let exports = script.behaviour().unwrap();
    exports.fields().cloned().collect()
}

/// A behaviour of these fields whose tick is `body`.
fn behaviour(fields: &str, body: &str) -> String {
    format!(
        "access = {{ writes = {{ 'Mover' }} }}\n{fields}\n---@behaviour\nfunction tick(e)\n{body}\nend\n"
    )
}

/// An entity that carries the script `test` with these values.
fn carrier(world: &mut World, values: &[(&str, Value)]) -> Entity {
    let mut carried = Behaviours::default();
    let values = values.iter().map(|(n, v)| ((*n).to_owned(), v.clone()));
    carried.carry("test", values.collect());
    world.spawn((mover(0.0, 0.0, 0), carried)).unwrap()
}

fn value(world: &World, entity: Entity, field: &str) -> Option<Value> {
    world
        .get::<Behaviours>(entity)
        .unwrap()
        .value("test", field)
}

#[test]
fn lua_export_lists_fields_in_source_order() {
    let script = load(SAMPLE);
    assert_eq!(script.behaviour().unwrap().component(), "test");
    let names: Vec<String> = fields(&script).into_iter().map(|f| f.name).collect();
    assert_eq!(names, ["speed", "jumps", "debug_draw"]);
    let bindings = Bindings::from_registry(&common::types());
    let twin = ScriptSystem::load("test.as", TWIN, &bindings).unwrap();
    assert_eq!(
        fields(&script),
        twin.exported(),
        "one list in both languages"
    );
}

#[test]
fn lua_annotations_give_range_and_unit() {
    let script = load(&behaviour(
        "---@range -1.5 1e3\n---@was pace\n---@was rate\n---@unit  km per h \nexport.speed = 1.0\n---@hidden\nexport.secret = 1",
        "",
    ));
    let [speed, secret] = &fields(&script)[..] else {
        panic!("two fields");
    };
    let (min, max) = (-1.5, 1000.0);
    assert_eq!(speed.range, Some(FieldRange { min, max }));
    assert_eq!(speed.unit.as_deref(), Some("km per h"));
    assert_eq!(speed.was, ["pace", "rate"]);
    assert_eq!((speed.doc.as_deref(), speed.hidden), (None, false));
    assert!(secret.hidden && !secret.advanced);
    assert_eq!(secret.unit, None);
}

#[test]
fn a_comment_that_is_not_right_above_is_not_of_the_field() {
    let script = load(&behaviour(
        "--- Far.\n\nexport.one = 1\nlocal a = 1 --- Beside.\nexport.two = 2\n--- Cut.\n-- plain\nexport.three = 3\n---- Four dashes.\nexport.four = 4\n\t--- Near. \r\n  export . five\n= 5\n--- Old.\n\n--- New.\nexport.six = 6",
        "",
    ));
    let doc = |text: &str| Some(text.to_owned());
    let docs: Vec<_> = fields(&script).into_iter().map(|f| f.doc).collect();
    assert_eq!(docs, [None, None, None, None, doc("Near."), doc("New.")]);
}

#[test]
fn a_group_goes_on_until_the_next() {
    let script = load(&behaviour(
        "export.a = 1\n---@group Two words\nexport.b = 1\nexport.c = 1\n---@group\nexport.d = 1",
        "",
    ));
    let groups: Vec<_> = fields(&script).into_iter().map(|f| f.group).collect();
    let two = || Some("Two words".to_owned());
    assert_eq!(groups, [None, two(), two(), None]);
}

#[test]
fn lua_integer_and_float_keep_their_kind() {
    let script = load(&behaviour(
        "export.whole = 3\nexport.half = 3.0\nexport.on = true\nexport.name = 'a'\nexport.made = 2 * 21",
        "",
    ));
    let kinds: Vec<_> = fields(&script)
        .into_iter()
        .map(|f| (f.type_name, f.default.unwrap()))
        .collect();
    let kind = |name: &str, value| (name.to_owned(), value);
    assert_eq!(
        kinds,
        [
            kind("i64", Value::Int(3)),
            kind("f64", Value::Float(3.0)),
            kind("bool", Value::Bool(true)),
            kind("String", Value::Str("a".to_owned())),
            kind("i64", Value::Int(42)),
        ]
    );
    // A whole float goes in an integer field, an integer in a float one; a part is never lost.
    let mut script = load(&behaviour(
        "export.whole = 3\nexport.half = 3.0",
        "if e.Mover.count == 0 then export.whole = 4.0 export.half = 7 else export.whole = 4.5 end e.Mover.count = 1",
    ));
    let mut world = World::new();
    let one = carrier(&mut world, &[]);
    assert!(run(&mut script, &mut world).is_empty());
    assert_eq!(value(&world, one, "whole"), Some(Value::Int(4)));
    assert_eq!(value(&world, one, "half"), Some(Value::Float(7.0)));
    assert_eq!(
        run(&mut script, &mut world),
        [(Some(one), "ATL-LUA-0010".to_owned())]
    );
    assert_eq!(value(&world, one, "whole"), Some(Value::Int(4)));
}

#[test]
fn lua_string_field_round_trips() {
    let mut script = load(&behaviour(
        "export.name = 'none'\nexport.calls = 0",
        "export.calls = export.calls + 1 export.name = export.name .. '\u{e9}' .. export.calls", // lang-ignore
    ));
    let mut world = World::new();
    let set = carrier(&mut world, &[("name", Value::Str("door".to_owned()))]);
    let unset = carrier(&mut world, &[]);
    for _ in 0..2 {
        assert!(run(&mut script, &mut world).is_empty());
    }
    let text = |t: &str| Some(Value::Str(t.to_owned()));
    assert_eq!(value(&world, set, "name"), text("door\u{e9}1\u{e9}2"));
    assert_eq!(value(&world, unset, "name"), text("none\u{e9}1\u{e9}2"));
}

#[test]
fn a_text_that_no_entity_can_keep_fails_the_call() {
    for (body, end) in [
        ("export.name = '\\xff'", "text"),
        ("export.name = string.rep('x', 65537)", "65536"),
        ("export.name = nil", "nil"),
        ("export.name = 3", "3"),
    ] {
        let mut script = load(&behaviour(
            "export.name = 'none'",
            &format!("e.Mover.count = 5 {body}"),
        ));
        let mut world = World::new();
        let one = carrier(&mut world, &[]);
        let failures = run_text(&mut script, &mut world);
        assert!(failures[0].contains("export.name"), "{failures:?}");
        assert!(failures[0].contains(end), "{failures:?}");
        assert_eq!(get(&world, one).count, 0, "the call wrote nothing");
    }
    let mut script = load(&behaviour(
        "export.name = 'none'",
        "export.name = string.rep('x', 65536)",
    ));
    let mut world = World::new();
    carrier(&mut world, &[]);
    assert!(run(&mut script, &mut world).is_empty());
}

#[test]
fn a_nan_in_a_field_is_the_one_nan() {
    let odd = f64::from_bits(0xFFF8_0000_0000_1234);
    let mut script = load(&behaviour(
        "export.given = 1.0\nexport.made = 1.0",
        "assert(export.given ~= export.given) export.made = -(0 / 0)",
    ));
    let mut world = World::new();
    let one = carrier(&mut world, &[("given", Value::Float(odd))]);
    assert!(run(&mut script, &mut world).is_empty());
    for field in ["given", "made"] {
        let Some(Value::Float(x)) = value(&world, one, field) else {
            panic!("{field}");
        };
        assert_eq!(x.to_bits(), atlas_math::one_nan_bits(odd), "{field}");
    }
}

#[test]
fn a_behaviour_without_components_runs_for_each_carrier() {
    let mut script = load(
        "access = {}\nexport.calls = 0\n---@behaviour\nfunction tick() export.calls = export.calls + 1 end\n",
    );
    let mut world = World::new();
    let (a, b) = (carrier(&mut world, &[]), carrier(&mut world, &[]));
    world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    assert!(run(&mut script, &mut world).is_empty());
    for entity in [a, b] {
        assert_eq!(value(&world, entity, "calls"), Some(Value::Int(1)));
    }
}

#[test]
fn a_tick_written_as_a_value_is_a_behaviour_too() {
    let script = load(
        "access = {}\nexport.a = 1\n---@param e table\n---@behaviour\ntick = function(e) end\n",
    );
    assert_eq!(fields(&script).len(), 1);
}

#[test]
fn a_field_is_only_what_the_file_sets_at_its_top_level() {
    // In a function, a table and a longer name: none of them is a field.
    let script = load(&behaviour(
        "local x = { export = 1 }\nexport.a = 1\nlocal function set() export.a = 2 end\nif export.a == 1 then set() end\nx.export = 3\nlocal t = function() while true do repeat until true end export.a = 5 end",
        "",
    ));
    let found = fields(&script);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].default, Some(Value::Int(2)), "as the file left it");
}

#[test]
fn lua_unknown_annotation_is_a_coded_error() {
    let refused = |fields: &str, code: &str, words: &[&str]| {
        let error = try_load(&behaviour(fields, "")).unwrap_err();
        assert_eq!(error.code().to_string(), code, "{fields}: {error}");
        for word in words {
            assert!(error.to_string().contains(word), "{fields}: {error}");
        }
        error
    };
    let error = refused(
        "--- Fast.\n---@rnage 0 20\nexport.a = 1",
        "ATL-LUA-0012",
        &["rnage"],
    );
    let d = error.to_diagnostic();
    let line = d.context.iter().find(|(k, _)| k == "line");
    assert_eq!(line.map(|(_, v)| v.as_str()), Some("3"), "{d:?}");
    for (annotation, word) in [
        ("range 1", "two numbers"),
        ("range 1 2 3", "two numbers"),
        ("range a b", "two numbers"),
        ("range 0 inf", "two numbers"),
        ("range 3 1", "3"),
        ("step 0", "above zero"),
        ("step", "above zero"),
        ("unit", "text"),
        ("was", "name"),
        ("was two words", "name"),
        ("was 2nd", "name"),
        ("hidden yes", "nothing"),
        ("behaviour", "tick"),
        ("advanced\n---@advanced", "twice"),
    ] {
        let text = format!("---@{annotation}\nexport.a = 1");
        refused(&text, "ATL-LUA-0013", &[word]);
    }
    // One that belongs to nothing.
    refused("---@range 0 1\n\nexport.a = 1", "ATL-LUA-0013", &["range"]);
    for (fields, words) in [
        ("export.a = 1\nexport.a = 2", ["`a`", "twice"]),
        ("export.a = {}", ["`a`", "table"]),
        ("export.a = print_nothing", ["`a`", "nil"]),
        ("export.a = function() end", ["`a`", "function"]),
        ("export['a b'] = 1", ["a b", "top level"]),
        ("if true then export.a = 1 end", ["`a`", "top level"]),
        ("export = { a = 1 }", ["export", "place"]),
        ("export.a = '\\xff'", ["`a`", "UTF-8"]),
    ] {
        refused(fields, "ATL-LUA-0014", &words);
    }
    refused("export[1] = 1", "ATL-LUA-0014", &["1"]);
}

#[test]
fn an_export_needs_a_behaviour() {
    let system = "access = {}\nexport.a = 1\nfunction tick(e) end\n";
    assert_eq!(load_code(system), "ATL-LUA-0015");
    // Not above `tick`: a word that is almost right must not make a system of it.
    for wrong in [
        "access = {}\n---@behaviour\nfunction tick_paused(e) end\n",
        "access = {}\n---@behaviour\n\nfunction tick(e) end\n",
        "access = {}\n---@behaviour\nlocal function tick(e) end\nfunction tick_paused() end\n",
        "access = {}\n---@range 1 2\n---@behaviour\nfunction tick(e) end\n",
    ] {
        assert_eq!(load_code(wrong), "ATL-LUA-0013", "{wrong}");
    }
    let near = "access = {}\n---@behavior\nfunction tick(e) end\n";
    assert_eq!(load_code(near), "ATL-LUA-0012");
}

#[test]
fn a_system_script_keeps_what_it_calls_export() {
    // A script that is no behaviour sees no table of ours, and its annotations are its own.
    let script = load("access = {}\nexport = { a = 1 }\nexport.b = 2\n---@group x\nlocal y <const> = 1\n---@param e table\nfunction tick(e) end\n");
    assert!(script.behaviour().is_none());
    assert_eq!(script.state().unwrap().globals.len(), 1);
    let script = load("access = {}\nfunction tick(e) assert(export == nil) end\n");
    assert!(script.state().unwrap().is_empty());
    assert!(run(&mut { script }, &mut World::new()).is_empty());
}

#[test]
fn a_name_that_is_no_field_fails_the_call() {
    for (body, code) in [
        ("export.sped = 3", "ATL-LUA-0016"),
        ("local x = export.sped", "ATL-LUA-0016"),
        ("export[1] = 3", "ATL-LUA-0016"),
        ("export = { speed = 9.0 }", "ATL-LUA-0014"),
        ("export = nil", "ATL-LUA-0014"),
        ("export.speed = nil export.speed = 4.0", "fine"),
        (
            "export.speed = nil assert(export.speed == nil) export.speed = 4.0",
            "fine",
        ),
    ] {
        let mut script = load(&behaviour("export.speed = 2.0", body));
        let mut world = World::new();
        let one = carrier(&mut world, &[]);
        // Twice: what one call broke is whole again for the next.
        for _ in 0..2 {
            let failures = run(&mut script, &mut world);
            let codes: Vec<&str> = failures.iter().map(|(_, c)| c.as_str()).collect();
            let kept = if code == "fine" {
                assert!(codes.is_empty(), "{body}: {codes:?}");
                4.0
            } else {
                assert_eq!(codes, [code], "{body}");
                2.0
            };
            assert_eq!(value(&world, one, "speed"), Some(Value::Float(kept)));
        }
    }
}

#[test]
fn a_failed_call_leaves_the_fields_and_the_next_entity_its_own() {
    let mut script = load(&behaviour(
        "export.left = 0",
        "export.left = export.left - 1 e.Mover.count = 10 // export.left",
    ));
    let mut world = World::new();
    let fails = carrier(&mut world, &[("left", Value::Int(1))]);
    let works = carrier(&mut world, &[("left", Value::Int(3))]);
    assert_eq!(
        run(&mut script, &mut world),
        [(Some(fails), "ATL-LUA-0007".to_owned())]
    );
    assert_eq!(value(&world, fails, "left"), Some(Value::Int(1)));
    assert_eq!(value(&world, works, "left"), Some(Value::Int(2)));
}

#[test]
fn lua_reload_keeps_exported_values() {
    let bindings = Bindings::from_registry(&common::types());
    let mut old = load(&behaviour(
        "export.speed = 1.0\nexport.name = 'a'\nexport.gone = 1",
        "",
    ));
    let mut world = World::new();
    let one = carrier(
        &mut world,
        &[
            ("speed", Value::Float(5.0)),
            ("name", Value::Str("door".into())),
        ],
    );
    assert!(run(&mut old, &mut world).is_empty());
    let text = behaviour(
        "export.extra = 7\n---@was name\nexport.title = 'b'\nexport.speed = 9",
        "",
    );
    let mut new = old.reload(&text, &bindings).unwrap();
    let carry = new.take_over(&old).unwrap();
    assert!(carry.afresh, "the globals start again");
    assert_eq!(carry.kept, ["title"]);
    assert_eq!(carry.reset, ["speed (where it does not fit)"]);
    assert_eq!(
        (carry.added, carry.dropped),
        (vec!["extra".to_owned()], vec!["gone".to_owned()])
    );
    assert!(run(&mut new, &mut world).is_empty());
    let text = |t: &str| Some(Value::Str(t.to_owned()));
    assert_eq!(value(&world, one, "title"), text("door"));
    assert_eq!(value(&world, one, "speed"), Some(Value::Int(5)));
    assert_eq!(value(&world, one, "extra"), Some(Value::Int(7)));
    assert_eq!(value(&world, one, "gone"), None);
    // A behaviour is not followed by a system, nor the other way round.
    let mut system = load("access = {}\nfunction tick(e) end\n");
    assert!(system.take_over(&new).is_err());
    assert!(new.take_over(&system).is_err());
}

#[test]
fn the_fields_are_no_state_of_the_script() {
    let mut script = load(&behaviour(
        "export.calls = 0\ntotal = 0",
        "export.calls = export.calls + 1 total = total + 1",
    ));
    let mut world = World::new();
    let one = carrier(&mut world, &[("calls", Value::Int(4))]);
    assert!(run(&mut script, &mut world).is_empty());
    let state = script.saved_state().unwrap();
    let ScriptState::Globals(globals) = &state else {
        panic!("a Lua state");
    };
    assert_eq!(globals.globals.len(), 1, "{globals:?}");
    let (mut again, _) = script.with_state(Some(&state)).unwrap().unwrap();
    let exports: Arc<_> = Arc::clone(again.behaviour().unwrap());
    assert_eq!(exports.fields().count(), 1);
    let again: &mut dyn std::any::Any = &mut *again;
    let again = again.downcast_mut::<LuaSystem>().unwrap();
    assert!(run(again, &mut world).is_empty());
    assert_eq!(value(&world, one, "calls"), Some(Value::Int(6)));
    assert!(!again.saved_state().unwrap().is_empty());
    // What a script hides in the table has no place in a save.
    let mut hidden = load(&behaviour("export.a = 1", "rawset(export, 'b', 2)"));
    assert!(run(&mut hidden, &mut world).is_empty());
    assert!(hidden.saved_state().is_err());
}

proptest! {
    /// Any mix of what the reader looks for loads or is refused with a code, and one that loads as
    /// a behaviour runs.
    #[test]
    fn any_text_of_annotations_and_fields_ends(
        parts in proptest::collection::vec(
            prop::sample::select(vec![
                "---@behaviour", "---@range 0 1", "---@range", "--- \u{e9}\u{e9}", "---@", "--[[", "]]", // lang-ignore
                "--", "\n", "\r\n", "\n\n", " ", "export.a = 1", "export.b = 'x'", "export.", "= 2",
                "function tick(e)", "tick = function()", "end", "do", "(", "}", "\"", "\\", ",",
            ]),
            0..24,
        ),
    ) {
        let text = format!("access = {{}}\n{}\n---@behaviour\nfunction tick(e) end\n", parts.concat());
        match try_load(&text) {
            Ok(mut script) => {
                let mut world = World::new();
                carrier(&mut world, &[]);
                prop_assert!(run(&mut script, &mut world).is_empty());
            }
            Err(error) => prop_assert!(error.code().to_string().starts_with("ATL-LUA-"), "{error}"),
        }
    }
}

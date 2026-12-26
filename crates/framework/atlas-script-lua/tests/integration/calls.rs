//! The table of engine calls (`atlas_script::CALLS`, SRT-3) in both languages: every row is a
//! call of each, a new row needs nothing of a language, and a call a script may not make is
//! refused by its name when the script loads.

use atlas_core::AtlasError;
use atlas_ecs::{JobSystem, World};
use atlas_lang::{Type, Value};
use atlas_script::{
    Arg, Bindings, Budgets, Call, Does, EntitySinks, Frame, Kind, Language, Param, Permission,
    Permissions, ScriptHost, CALLS,
};

use crate::common::{at_rest, get, mover, types};

const LANGUAGES: [&Language; 2] = [&atlas_script_as::LANGUAGE, &atlas_script_lua::LANGUAGE];

/// A script of `language` whose tick makes `call`, for each `Mover`.
fn text(language: &Language, call: &str) -> String {
    if language.extension == "as" {
        format!("void tick(Mover& m) {{ {call}; }}")
    } else {
        format!("access = {{ writes = {{ \"Mover\" }} }}\nfunction tick(e) local m = e.Mover {call} end\n")
    }
}

/// The call of `row` with one value of its type for each argument.
fn written(row: &Call) -> String {
    let value = |arg: &Arg| match arg.takes {
        Param::Name => "\"a_name\"",
        Param::Layers => "\"\"",
        Param::Value(Type::Str) => "\"some text: a, b\"",
        Param::Value(Type::Bool) => "true",
        Param::Value(Type::F64 | Type::F32) => "0.5",
        Param::Value(_) => "1",
    };
    let args: Vec<&str> = row.params.iter().map(value).collect();
    format!("{}({})", row.flat, args.join(", "))
}

fn load(
    language: &Language,
    call: &str,
    bindings: &Bindings,
) -> Result<Box<dyn ScriptHost>, AtlasError> {
    let file = format!("scripts/a.{}", language.extension);
    (language.load)(&file, &text(language, call), bindings, &Budgets::default())
}

/// Runs one tick over one `Mover`: its count after it, and the code of the call that failed.
fn tick(script: &mut dyn ScriptHost) -> (i32, Option<String>) {
    let mut world = World::new();
    let entity = world.spawn((mover(1.0, 0.0, 0),)).unwrap();
    let frame = Frame {
        dt: 0.5,
        actions: &at_rest,
        screens: None,
        sounds: None,
        saves: None,
    };
    let jobs = JobSystem::new(1).unwrap();
    let mut failed = script.run_tick(&jobs, &mut world, &types(), &frame, EntitySinks::default());
    let code = failed.pop().map(|f| f.error.code().to_string());
    (get(&world, entity).count, code)
}

#[test]
fn every_call_is_in_every_language() {
    let bindings = Bindings::from_registry(&types());
    for row in CALLS {
        let call = written(row);
        let mut outcomes = Vec::new();
        for language in LANGUAGES {
            let place = format!("{} in {}: {call}", row.name, language.name);
            let mut script =
                load(language, &call, &bindings).unwrap_or_else(|e| panic!("{place}: {e}"));
            let (_, code) = tick(&mut *script);
            // What a run without bodies or contacts refuses is a refusal of the call itself.
            let own = code.as_deref().is_none_or(|c| c.starts_with("ATL-SCR-"));
            assert!(own, "{place}: {code:?}");
            outcomes.push(code);
        }
        assert_eq!(outcomes[0], outcomes[1], "{call} does the same in each");
    }
}

/// Two calls no language has heard of: one of the tick alone and one about the world.
const NEW: &[Call] = &[
    Call {
        name: "test.half_ticks",
        flat: "half_ticks",
        params: &[Arg {
            name: "word",
            takes: Param::Name,
            unit: "",
        }],
        ret: Some(Type::I32),
        unit: "",
        doc: "The letters of a word and the length of the tick in halves of a second.",
        permission: Permission::Basic,
        does: Does::Tick(|frame, names| {
            let letters = names.first().map_or(0, String::len);
            Value::I32(i32::try_from(letters).unwrap() + (frame.dt * 2.0) as i32)
        }),
    },
    Call {
        name: "test.sum",
        flat: "sum_of",
        params: &[
            Arg {
                name: "a",
                takes: Param::Value(Type::I32),
                unit: "",
            },
            Arg {
                name: "b",
                takes: Param::Value(Type::F64),
                unit: "",
            },
            Arg {
                name: "c",
                takes: Param::Value(Type::Bool),
                unit: "",
            },
        ],
        ret: Some(Type::I32),
        unit: "",
        doc: "A sum.",
        permission: Permission::Values,
        does: Does::Single(|_, ask| match ask.values {
            [Value::I32(a), Value::F64(b), Value::Bool(true)] => {
                Ok(Some(Value::I32(a + *b as i32)))
            }
            _ => Err(AtlasError::Internal("other values".to_owned())),
        }),
    },
    Call {
        name: "test.greet",
        flat: "greeting",
        params: &[Arg {
            name: "name",
            takes: Param::Value(Type::Str),
            unit: "",
        }],
        ret: Some(Type::Str),
        unit: "",
        doc: "A greeting.",
        permission: Permission::Basic,
        does: Does::Maths(|values| match values {
            [Value::Str(name)] => Ok(Value::Str(format!("hi {name}").into())),
            _ => Err(AtlasError::Internal("other values".to_owned())),
        }),
    },
];

#[test]
fn a_new_row_needs_no_language_change() {
    let bindings = Bindings::from_registry(&types()).with_calls(NEW);
    for language in LANGUAGES {
        let mut script = load(language, "m.count = half_ticks(\"four\")", &bindings).unwrap();
        assert_eq!(tick(&mut *script), (5, None), "{}", language.name);
        let own = script.writes_only_its_entity();
        // Lua never says so: its globals are shared by every entity.
        assert_eq!(own, language.extension == "as", "a call of the tick alone");
        let mut script = load(language, "m.count = sum_of(3, 4.0, true)", &bindings).unwrap();
        assert_eq!(tick(&mut *script), (7, None), "{}", language.name);
        assert!(!script.writes_only_its_entity(), "it keeps one thread");
        // A text goes in and comes back.
        let length = match language.extension {
            "as" => "m.count = int(greeting(\"you\").length())",
            _ => "m.count = #greeting(\"you\")",
        };
        let mut script = load(language, length, &bindings).unwrap();
        assert_eq!(tick(&mut *script), (6, None), "{}", language.name);
        // The table is all there is: a call that is not in it is unknown.
        let known = load(language, "m.count = contact_count()", &bindings)
            .map(|mut script| tick(&mut *script).1);
        assert!(!matches!(known, Ok(None)), "{}", language.name);
    }
}

#[test]
fn a_call_without_permission_is_refused_by_name() {
    let all = Permissions::default();
    for row in CALLS {
        assert!(all.has(row.permission), "a project may call {}", row.flat);
    }
    let without = all.without(Permission::Saves);
    let bindings = Bindings::from_registry(&types()).with_permissions(without);
    for language in LANGUAGES {
        let error = load(language, "save_slot(\"one\")", &bindings).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-SCR-0078", "{error}");
        let text = error.to_string();
        for part in ["save_slot", "a.", "saves"] {
            assert!(text.contains(part), "{text}");
        }
        // A call of another permission stays.
        let mut script = load(language, "sound_play(\"a.wav\")", &bindings).unwrap();
        assert_eq!(tick(&mut *script).1, None);
    }
    // Lua finds a call by any road only when it makes it.
    let hidden = "_G[\"save\" .. \"_slot\"](\"one\")";
    let mut script = load(LANGUAGES[1], hidden, &bindings).unwrap();
    assert_eq!(tick(&mut *script).1.as_deref(), Some("ATL-SCR-0078"));
}

#[test]
fn a_row_says_what_its_function_reaches() {
    let kind = |flat: &str| CALLS.iter().find(|c| c.flat == flat).map(Call::kind);
    for pure in ["dt", "sin", "cos", "action_down", "ui_event"] {
        assert_eq!(kind(pure), Some(Kind::Pure), "{pure}");
    }
    for ordered in ["anim_trigger", "log_info"] {
        assert_eq!(kind(ordered), Some(Kind::Ordered), "{ordered}");
    }
    for single in ["log_enabled", "spawn", "value_number", "sound_play"] {
        assert_eq!(kind(single), Some(Kind::Single), "{single}");
    }
}

/// A function a call of a script is compared with.
type Of = fn(f64) -> f64;

/// The bits of `m.offset.z` after a tick of `m.offset.z = <expression>` with `x` in `m.speed`.
fn number(language: &Language, expression: &str, x: f64) -> u64 {
    let bindings = Bindings::from_registry(&types());
    let mut script = load(language, &format!("m.offset.z = {expression}"), &bindings).unwrap();
    let mut world = World::new();
    let mut m = mover(x, 0.0, 0);
    // Lua writes no number equal to the one there, and -0 is equal to 0.
    m.offset.z = 7.0;
    let entity = world.spawn((m,)).unwrap();
    let frame = Frame {
        dt: 0.5,
        actions: &at_rest,
        screens: None,
        sounds: None,
        saves: None,
    };
    let jobs = JobSystem::new(1).unwrap();
    let failed = script.run_tick(&jobs, &mut world, &types(), &frame, EntitySinks::default());
    assert!(failed.is_empty(), "{expression}: {failed:?}");
    get(&world, entity).offset.z.to_bits()
}

#[test]
fn the_maths_calls_give_the_same_bits_in_every_language() {
    use atlas_math::det;
    let bits = atlas_math::one_nan_bits;
    let rows: [(&str, Of); 21] = [
        ("sin(m.speed)", det::sin),
        ("cos(m.speed)", det::cos),
        ("tan(m.speed)", det::tan),
        ("asin(m.speed)", det::asin),
        ("acos(m.speed)", det::acos),
        ("atan(m.speed)", det::atan),
        ("atan2(m.speed, 0.7)", |x| det::atan2(x, 0.7)),
        ("exp(m.speed)", det::exp),
        ("log(m.speed)", det::ln),
        ("pow(m.speed, 0.7)", |x| det::powf(x, 0.7)),
        ("powi(m.speed, -5)", |x| det::powi(x, -5)),
        ("sqrt(m.speed)", f64::sqrt),
        ("abs(m.speed)", f64::abs),
        ("floor(m.speed)", f64::floor),
        ("ceil(m.speed)", f64::ceil),
        (
            "min(m.speed, 0.5)",
            |x| if x.is_nan() { x } else { x.min(0.5) },
        ),
        (
            "max(m.speed, 1)",
            |x| if x.is_nan() { x } else { x.max(1.0) },
        ),
        (
            "clamp(m.speed, 1, 0.5)",
            |x| if x.is_nan() { x } else { 0.5 },
        ),
        ("clamp(m.speed, 3, 2)", |x| if x.is_nan() { x } else { 2.0 }),
        ("min(-0.0, 0.0)", |_| -0.0),
        ("max(-0.0, 0.0)", |_| 0.0),
    ];
    for x in [
        0.0,
        -0.0,
        0.4,
        -0.9,
        2.5,
        -7.25,
        1.0e9,
        f64::INFINITY,
        f64::NAN,
        -f64::NAN,
    ] {
        for (expression, of) in rows {
            for language in LANGUAGES {
                let found = number(language, expression, x);
                assert_eq!(found, bits(of(x)), "{} {expression} of {x}", language.name);
            }
        }
        // The table `math` of Lua gives them too, with the one `NaN`.
        for (expression, of) in [
            ("math.sqrt(m.speed)", f64::sqrt as Of),
            ("math.exp(m.speed)", det::exp),
            ("math.atan(m.speed)", det::atan),
            ("math.log(m.speed)", det::ln),
            ("math.pow(m.speed, 0.7)", |x| det::powf(x, 0.7)),
        ] {
            let found = number(LANGUAGES[1], expression, x);
            assert_eq!(found, bits(of(x)), "{expression} of {x}");
        }
    }
}

/// What a game reads of a component: the sign and the payload of a `NaN` that the processor makes, or
/// that the field had, are not in what a script writes.
#[test]
fn a_nan_a_script_writes_has_the_same_bits_in_every_language() {
    let payload = f64::from_bits(0xfff8_0000_0000_0007);
    for (expression, x) in [
        ("m.speed - m.speed", f64::INFINITY),
        ("-(m.speed - m.speed)", f64::INFINITY),
        ("m.speed / m.speed", 0.0),
        ("-(m.speed / m.speed)", 0.0),
        ("m.speed * 0.0", f64::NEG_INFINITY),
        ("m.speed", payload),
        ("-m.speed", payload),
        ("m.speed + 1.0", payload),
    ] {
        for language in LANGUAGES {
            let found = number(language, expression, x);
            let name = language.name;
            assert_eq!(
                found, 0x7ff8_0000_0000_0000,
                "{name} {expression}: {found:x}"
            );
        }
    }
}

#[test]
fn a_lua_integer_stays_one_in_abs_min_max_and_clamp() {
    let bindings = Bindings::from_registry(&types());
    let lua = LANGUAGES[1];
    for holds in [
        "math.type(min(3, 5)) == \"integer\" and min(3, 5) == 3",
        "max(9007199254740993, 1) == 9007199254740993",
        "clamp(7, 9, 2) == 2",
        "abs(-3000000000) == 3000000000",
        "abs(math.mininteger) == math.mininteger",
        "math.type(abs(-2.0)) == \"float\"",
        "math.type(min(3, 5.0)) == \"float\"",
        "math.type(floor(2)) == \"float\"",
    ] {
        let body = format!("if {holds} then m.count = 1 end");
        let mut script = load(lua, &body, &bindings).unwrap();
        assert_eq!(tick(&mut *script), (1, None), "{holds}");
    }
    // Exactly the arguments of the row, each of its kind.
    for wrong in [
        "sqrt()",
        "sqrt(1, 2)",
        "log(8, 2)",
        "sqrt(\"4\")",
        "min(1)",
        "min(1, true)",
    ] {
        let mut script = load(lua, wrong, &bindings).unwrap();
        let (_, code) = tick(&mut *script);
        assert_eq!(code.as_deref(), Some("ATL-LUA-0010"), "{wrong}");
    }
    let mut script = load(lua, "powi(2, 3000000000)", &bindings).unwrap();
    assert_eq!(tick(&mut *script).1.as_deref(), Some("ATL-SCR-0014"));
}

#[test]
fn a_lua_name_the_script_declares_is_its_own() {
    let text = "access = { writes = { \"Mover\" } }
max = 4
log = { lines = 1 }
function min(a) return a + 10 end
function tick(e)
    local exp = 3
    log.lines = log.lines + 1
    e.Mover.count = min(max) + exp + log.lines
end
";
    let bindings = Bindings::from_registry(&types());
    let mut script =
        (LANGUAGES[1].load)("scripts/a.lua", text, &bindings, &Budgets::default()).unwrap();
    assert_eq!(tick(&mut *script), (19, None));
    // It is state of the script like any other, in a saved game too.
    let state = script.saved_state().unwrap();
    let (mut again, _) = script.with_state(Some(&state)).unwrap().unwrap();
    assert_eq!(tick(&mut *again), (20, None));
}

#[test]
fn a_deterministic_module_refuses_the_same_calls_in_every_language() {
    let strict = Permissions::PROJECT.deterministic();
    let bindings = Bindings::from_registry(&types()).with_permissions(strict);
    for language in LANGUAGES {
        for row in CALLS {
            let loaded = load(language, &written(row), &bindings);
            let code = loaded.err().map(|e| e.code().to_string());
            let refused = (!row.deterministic()).then_some("ATL-SCR-0031");
            assert_eq!(code.as_deref(), refused, "{} {}", language.name, row.flat);
        }
        // A permission it lacks is said first: a module without it may never make the call.
        let less = strict.without(Permission::Settings);
        let bindings = Bindings::from_registry(&types()).with_permissions(less);
        let error = load(language, "setting_number(\"a\")", &bindings).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-SCR-0078", "{error}");
    }
    let hidden = "_G[\"pointer\" .. \"_held\"]()";
    let mut script = load(LANGUAGES[1], hidden, &bindings).unwrap();
    assert_eq!(tick(&mut *script).1.as_deref(), Some("ATL-SCR-0031"));
}

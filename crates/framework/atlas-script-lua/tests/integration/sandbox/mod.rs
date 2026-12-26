//! The Lua sandbox (ADR 0047, amendment of 2026-11-28, decision 3): the facilities that are not
//! deterministic or reach outside the script are refused at load, the `math` table is the
//! engine's deterministic one, iteration runs in key order, and no text makes the host panic.

#![expect(clippy::float_cmp, reason = "the values are exact")]

use crate::common;

mod alike;
mod keys;
mod nan;
mod places;
mod steps;
mod work;

use atlas_math::{det, fnv1a64, Pcg32};
use atlas_script_lua::{check, LuaLimits};
use common::{load, load_code, probe_world, run, run_text, Probe};
use proptest::prelude::*;

#[test]
fn sandbox_refuses_os_io_debug_require_and_bytecode() {
    for (use_, name) in [
        ("os.time()", "os"),
        ("io.open(\"save.txt\")", "io"),
        ("debug.traceback()", "debug"),
        ("require(\"mod\")", "require"),
        ("local p = package.path", "package"),
        ("dofile(\"a.lua\")", "dofile"),
        ("loadfile(\"a.lua\")", "loadfile"),
        ("collectgarbage()", "collectgarbage"),
        ("local c = coroutine.create(tick)", "coroutine"),
        ("pcall(tick)", "pcall"),
        ("xpcall(tick, tick)", "xpcall"),
        ("print(1)", "print"),
        ("warn(\"@on\")", "warn"),
        ("local d = string.dump(tick)", "string.dump"),
        ("local x = 2 ^ 0.5", "^"),
        ("local x = 2^0.5", "^"),
    ] {
        let text = format!("access = {{}}\nfunction tick(e)\n    {use_}\nend\n");
        let error = common::try_load(&text).err().unwrap();
        assert_eq!(error.code().to_string(), "ATL-LUA-0002", "{use_}");
        let message = error.to_string();
        assert!(message.contains(&format!("`{name}`")), "{use_}: {message}");
        assert!(message.contains("test.lua"), "{use_}: {message}");
        assert_eq!(check("test.lua", &text).unwrap_err().code(), error.code());
    }
    let bytecode = "\u{1b}LuaT\0\u{19}\u{93}\r\n\u{1a}\n";
    assert_eq!(load_code(bytecode), "ATL-LUA-0003");
}

#[test]
fn check_reads_text_like_the_lua_lexer() {
    for (text, refused) in [
        ("local x = 1e-5 + os.time()", Some(("os", 1))),
        ("local x = 0x1p+4\nlocal y = os", Some(("os", 2))),
        ("local x = 1+os.clock()", Some(("os", 1))),
        ("local x = .5 ^ 2", Some(("^", 1))),
        ("local x = 2.5e3\nlocal y = 7 ^ x", Some(("^", 2))),
        ("local s = \"a\\\"os\"", None),
        ("local s = 'a\\'io' .. 'b'", None),
        ("local s = \"open\nos.exit()", Some(("os", 2))),
        ("local s = [=[ ]] os ]=] .. io", Some(("io", 1))),
        ("--[==[ ]=] os ]==]\nlocal a = debug", Some(("debug", 2))),
        ("--[ os\nlocal b = require", Some(("require", 2))),
        ("-- os\nprint", Some(("print", 2))),
        ("local t = a.b.os + c:io()", None),
        ("local t = a .. os", Some(("os", 1))),
        ("local f = t.string.dump", None),
        ("local f = string . dump", Some(("string.dump", 1))),
        ("local f = string:dump()", Some(("string.dump", 1))),
        ("local g = string.format", None),
        (
            "os = 1\nlocal t = { io = 2 }\nif os == 1 then end",
            Some(("os", 3)),
        ),
        ("local s = \"x^2\" -- y^2\nlocal z = 3 ^ 2", Some(("^", 2))),
        ("local a = [[\nos\n]]\n\nlocal b = os", Some(("os", 5))),
        ("x = 1\n\n\n  ^ 2", Some(("^", 4))),
        ("local t = x[ os ]", Some(("os", 1))),
        ("local v = t[ [[os]] ]", None),
        ("local v = t[ [==[os]=]]==] ]", None),
        ("local s = [[ unclosed os", None),
        ("local s = 'unclosed os", None),
        ("--[[ unclosed os", None),
        ("x\u{1b}Lua os", Some(("os", 1))),
    ] {
        assert_check(text, refused);
    }
}

/// Comments and long strings that do not start the text, a single `-`, names that start or end
/// with `_`, and a refused name that ends the text (L-script-lua-10).
#[test]
fn check_reads_comments_and_long_strings_at_any_offset() {
    for (text, refused) in [
        ("local a = 1 -- c\nlocal b = os", Some(("os", 2))),
        ("local a = 1 --[[ ]] local b = os", Some(("os", 1))),
        ("local a = 1 --[[\nos\n]] local b = io", Some(("io", 3))),
        ("local a = 1 --[=[ ]] os ]=] local b = io", Some(("io", 1))),
        ("local a = 1 --[=[]=] local b = os", Some(("os", 1))),
        ("local a = 1 --[==[]==] local b = os", Some(("os", 1))),
        ("local s = [===[]===] .. os", Some(("os", 1))),
        ("local s = [===[ ]===]..os", Some(("os", 1))),
        ("local s = [====[ os]====]", None),
        ("local s = [[ t[1] os ]] .. io", Some(("io", 1))),
        ("local s = 'a\\n' .. os", Some(("os", 1))),
        ("local x = 1.\nos.exit()", Some(("os", 2))),
        ("local x = .5\nos.exit()", Some(("os", 2))),
        (
            "local a = 1 --[==[\n]=] os\n]==]\nlocal b = debug",
            Some(("debug", 4)),
        ),
        ("local a = 1 - os.time()", Some(("os", 1))),
        ("local a = 1 -os", Some(("os", 1))),
        ("local s = 'x' .. [[ ]] .. os", Some(("os", 1))),
        ("local s = 'x' .. [==[\n]] os\n]==] .. io", Some(("io", 3))),
        ("local s = 'x' .. [=[ os ]=]", None),
        ("local a = 1 --[[ os ]]", None),
        ("local a = 1 -- os", None),
        ("local y = _os + os_ + _", None),
        ("local y = __os", None),
        ("os", Some(("os", 1))),
        ("local a = 1\nlocal b = io", Some(("io", 2))),
        ("local a = b .. print", Some(("print", 1))),
    ] {
        assert_check(text, refused);
    }
}

/// Asserts that `check` refuses `text` naming `refused` (the name and its line), or accepts it.
fn assert_check(text: &str, refused: Option<(&str, usize)>) {
    let got = check("t.lua", text).err().map(|e| e.to_string());
    let want = refused.map(|(name, line)| {
        format!(
            "The Lua script t.lua uses `{name}` at line {line}, which the sandbox does not have"
        )
    });
    match (&got, &want) {
        (Some(g), Some(w)) => assert!(g.contains(w.as_str()), "{text:?}: {g}"),
        _ => assert_eq!(got, want, "{text:?}"),
    }
}

#[test]
fn random_ranges_hold_their_bounds() {
    let mut system = load(
        r#"
access = {}
function tick(e)
    if math.random(4, 4) ~= 4 or math.random(-3, -3) ~= -3 or math.random(1) ~= 1 then
        error("a one-value interval")
    end
    for i = 1, 300 do
        local v = math.random(1, 3)
        if v < 1 or v > 3 or math.type(v) ~= "integer" then error("out of 1..3: " .. v) end
        local w = math.random(-2, 2)
        if w < -2 or w > 2 then error("out of -2..2: " .. w) end
    end
    if math.type(math.random(0)) ~= "integer" then error("random(0)") end
    local all = math.random(math.mininteger, math.maxinteger)
    if math.type(all) ~= "integer" then error("the whole range") end
end
"#,
    );
    let (mut world, _) = probe_world();
    assert_eq!(run_text(&mut system, &mut world), Vec::<String>::new());
}

#[test]
fn names_in_strings_comments_and_fields_are_not_refused() {
    let text = r#"
access = { writes = { "Probe" } }
-- os.time() in a comment
--[[ io.open() in a block comment ]]
--[==[ require ]] still a comment ]==]
local t = { os = 1, io = 2, print = 3 }
local s = "os.time() " .. 'io' .. [[debug ^ 2]] .. [==[ ]] require ]==]
function tick(e)
    e.Probe.a = t.os + t.io + t.print + #s
    e.Probe.b = t["os"]
end
"#;
    check("test.lua", text).unwrap();
    let mut system = load(text);
    let (mut world, entity) = probe_world();
    assert!(run(&mut system, &mut world).is_empty());
    assert_eq!(world.get::<Probe>(entity).unwrap().a, 6.0 + 33.0);
    assert_eq!(world.get::<Probe>(entity).unwrap().b, 1.0);
}

#[test]
fn removed_facilities_are_absent_at_run_and_load_takes_text_only() {
    let mut system = load(
        r#"
access = { writes = { "Probe" } }
function tick(e)
    local p = e.Probe
    p.a = (_G["o" .. "s"] == nil and rawget(_G, "io") == nil) and 1 or 0
    p.b = string["du" .. "mp"] == nil and 1 or 0
    local f, err = load("\27LuaT\0")
    p.c = (f == nil and err ~= nil) and 1 or 0
    local g = load("return 40 + 2")
    p.d = g()
    p.e = (_G["co" .. "routine"] == nil and _G["pc" .. "all"] == nil) and 1 or 0
end
"#,
    );
    let (mut world, entity) = probe_world();
    assert_eq!(run_text(&mut system, &mut world), Vec::<String>::new());
    let p = world.get::<Probe>(entity).unwrap();
    assert_eq!([p.a, p.b, p.c, p.d, p.e], [1.0, 1.0, 1.0, 42.0, 1.0]);
}

#[test]
fn addresses_never_reach_a_script() {
    let mut system = load(
        r#"
access = { writes = { "Probe" } }
function tick(e)
    local p = e.Probe
    p.a = tostring({}) == "table" and 1 or 0
    p.b = tostring(tick) == "function" and 1 or 0
    p.c = string.format("%s|%d", {}, 3) == "table|3" and 1 or 0
    local named = setmetatable({}, { __tostring = function() return "named" end })
    p.d = tostring(named) == "named" and 1 or 0
    p.e = string.format("%%p %s", 1) == "%p 1" and 1 or 0
end
"#,
    );
    let (mut world, entity) = probe_world();
    assert_eq!(run_text(&mut system, &mut world), Vec::<String>::new());
    let p = world.get::<Probe>(entity).unwrap();
    assert_eq!([p.a, p.b, p.c, p.d, p.e], [1.0; 5]);
    let mut pointer =
        load("access = {}\nfunction tick(e)\n    local s = string.format(\"%p\", {})\nend\n");
    let text = run_text(&mut pointer, &mut world).join("\n");
    assert!(text.contains("ATL-LUA-0007"), "{text}");
    assert!(text.contains("%p"), "{text}");
}

#[test]
fn lua_math_is_the_engine_deterministic_table() {
    let mut system = load(
        r#"
access = { writes = { "Probe" } }
function tick(e)
    local p = e.Probe
    p.a = math.sin(0.5)
    p.b = math.cos(0.5)
    p.c = math.tan(0.5)
    p.d = math.asin(0.3)
    p.e = math.acos(0.3)
    p.f = math.atan(0.3)
    p.g = math.atan(1, 2)
    p.h = math.exp(1.5)
end
"#,
    );
    let (mut world, entity) = probe_world();
    assert_eq!(run_text(&mut system, &mut world), Vec::<String>::new());
    let p = world.get::<Probe>(entity).unwrap().clone();
    let bits = |v: [f64; 8]| v.map(f64::to_bits);
    assert_eq!(
        bits([p.a, p.b, p.c, p.d, p.e, p.f, p.g, p.h]),
        bits([
            det::sin(0.5),
            det::cos(0.5),
            det::tan(0.5),
            det::asin(0.3),
            det::acos(0.3),
            det::atan(0.3),
            det::atan2(1.0, 2.0),
            det::exp(1.5),
        ])
    );
    let mut more = load(
        r#"
access = { writes = { "Probe" } }
function tick(e)
    local p = e.Probe
    p.a = math.log(2)
    p.b = math.log(8, 2)
    p.c = math.pow(2, 0.5)
    p.d = math.sqrt(2)
    math.randomseed(7)
    p.e = math.random()
    p.f = math.random(10)
    p.g = math.random(3, 5)
    p.h = math.pi
end
"#,
    );
    assert_eq!(run_text(&mut more, &mut world), Vec::<String>::new());
    let p = world.get::<Probe>(entity).unwrap().clone();
    let mut rng = Pcg32::new(7, 0);
    let first = rng.next_f64();
    let ten = 1 + rng.next_u64() % 10;
    let three = 3 + rng.next_u64() % 3;
    assert_eq!(
        bits([p.a, p.b, p.c, p.d, p.e, p.f, p.g, p.h]),
        bits([
            det::ln(2.0),
            det::ln(8.0) / det::ln(2.0),
            det::powf(2.0, 0.5),
            2.0_f64.sqrt(),
            first,
            ten as f64,
            three as f64,
            std::f64::consts::PI,
        ])
    );
}

#[test]
fn math_has_only_deterministic_functions() {
    let mut system = load(
        r#"
access = {}
function tick(e)
    local keys = {}
    for k in pairs(math) do keys[#keys + 1] = k end
    local got = table.concat(keys, ",")
    local want = "abs,acos,asin,atan,ceil,cos,exp,floor,fmod,huge,log,max,maxinteger,min,"
        .. "mininteger,modf,pi,pow,random,randomseed,sin,sqrt,tan,tointeger,type,ult"
    if got ~= want then error(got) end
end
"#,
    );
    let (mut world, _) = probe_world();
    assert_eq!(run_text(&mut system, &mut world), Vec::<String>::new());
}

#[test]
fn random_starts_from_the_script_name_and_bad_ranges_fail() {
    let text = r#"
access = { writes = { "Probe" } }
function tick(e)
    e.Probe.a = math.random()
    if e.Probe.b == 1 then math.random(5, 4) end
end
"#;
    let mut system = load(text);
    let (mut world, entity) = probe_world();
    assert!(run(&mut system, &mut world).is_empty());
    let first = world.get::<Probe>(entity).unwrap().a;
    assert_eq!(
        first.to_bits(),
        Pcg32::new(fnv1a64(b"test.lua"), 0).next_f64().to_bits()
    );
    let mut again = load(text);
    let (mut other, probe) = probe_world();
    assert!(run(&mut again, &mut other).is_empty());
    assert_eq!(
        other.get::<Probe>(probe).unwrap().a.to_bits(),
        first.to_bits()
    );
    world.get_mut::<Probe>(entity).unwrap().b = 1.0;
    let text = run_text(&mut system, &mut world).join("\n");
    assert!(text.contains("ATL-LUA-0007"), "{text}");
    assert!(text.contains("interval is empty"), "{text}");
}

#[test]
fn pairs_and_next_run_in_key_order() {
    let mut system = load(
        r#"
access = {}
function tick(e)
    local t = {}
    t.zeta = 1; t.alpha = 2; t[3] = "c"; t[1] = "a"; t.mid = 3; t[2.5] = "x"; t[true] = 1
    t[false] = 0; t[-4] = "n"
    local s = ""
    for k in pairs(t) do s = s .. tostring(k) .. "," end
    if s ~= "-4,1,2.5,3,alpha,mid,zeta,false,true," then error("pairs: " .. s) end
    if next({}) ~= nil then error("next of an empty table") end
    local k = next(t)
    if k ~= -4 then error("first key " .. tostring(k)) end
    k = next(t, 2.5)
    if k ~= 3 then error("after 2.5 " .. tostring(k)) end
    if next(t, true) ~= nil then error("after the last key") end
end
"#,
    );
    let (mut world, _) = probe_world();
    assert_eq!(run_text(&mut system, &mut world), Vec::<String>::new());
    let mut tables =
        load("access = {}\nfunction tick(e)\n    for k in pairs({ [{}] = 1 }) do end\nend\n");
    let text = run_text(&mut tables, &mut world).join("\n");
    assert!(text.contains("ATL-LUA-0007"), "{text}");
    assert!(text.contains("not deterministic"), "{text}");
}

#[test]
fn finalizers_are_refused_and_table_move_runs_under_the_budget() {
    let mut system = load(
        r#"
access = {}
function tick(e)
    local t = table.move({ 1, 2, 3, 4 }, 1, 3, 2)
    if table.concat(t, ",") ~= "1,1,2,3" then error("overlap up " .. table.concat(t, ",")) end
    t = table.move({ 1, 2, 3, 4 }, 2, 4, 1)
    if table.concat(t, ",") ~= "2,3,4,4" then error("overlap down " .. table.concat(t, ",")) end
    local other = table.move({ 5, 6 }, 1, 2, 3, { 1, 2 })
    if table.concat(other, ",") ~= "1,2,5,6" then error("to another " .. table.concat(other, ",")) end
    setmetatable({}, { __index = {} })
end
"#,
    );
    let (mut world, _) = probe_world();
    assert_eq!(run_text(&mut system, &mut world), Vec::<String>::new());
    let mut finalizer = load(
        "access = {}\nfunction tick(e)\n    setmetatable({}, { __gc = function() end })\nend\n",
    );
    let text = run_text(&mut finalizer, &mut world).join("\n");
    assert!(text.contains("ATL-LUA-0007"), "{text}");
    assert!(text.contains("__gc"), "{text}");
}

/// Pieces of Lua that random scripts are made of.
const PIECES: [&str; 48] = [
    "access",
    "=",
    "{",
    "}",
    "reads",
    "writes",
    "\"Mover\"",
    "\"Tag\"",
    "function",
    "tick",
    "(",
    ")",
    "e",
    "end",
    "while",
    "true",
    "do",
    "e.Mover.speed",
    "e.Tag.level",
    "1",
    "0.5",
    "..",
    "local",
    "x",
    "[[",
    "]]",
    "--",
    "\"",
    "'",
    "#",
    "\\",
    "\n",
    "nil",
    "error",
    "math.sin",
    "load",
    "setmetatable",
    "string.rep",
    "repeat",
    "until",
    "return",
    ",",
    ";",
    "for i = 1, 1e9 do",
    "if",
    "then",
    "pairs",
    "%",
];

fn script() -> impl Strategy<Value = String> {
    prop_oneof![
        prop::collection::vec(prop::sample::select(PIECES.to_vec()), 0..40)
            .prop_map(|parts| parts.join(" ")),
        any::<String>(),
        prop::collection::vec(prop::sample::select(PIECES.to_vec()), 0..40).prop_map(|parts| {
            format!(
                "access = {{ writes = {{ \"Mover\" }} }}\nfunction tick(e)\n{}\nend",
                parts.join(" ")
            )
        }),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn random_lua_text_never_panics_the_host(text in script()) {
        let limits = LuaLimits { instructions: 20_000, memory: 1 << 20 };
        let _ = check("fuzz.lua", &text);
        if let Ok(mut system) = common::load_with(&text, limits) {
            let mut world = atlas_ecs::World::new();
            world.spawn((common::mover(1.0, 0.0, 1), common::Tag { level: 1 })).unwrap();
            let _ = run(&mut system, &mut world);
            let _ = run(&mut system, &mut world);
        }
    }
}

#[test]
fn hostile_texts_never_panic_the_host() {
    let deep = "(".repeat(100_000);
    let long_string = format!("access = {{}}\nlocal s = \"{}\"", "x".repeat(2_000_000));
    for text in [
        "",
        "\0",
        deep.as_str(),
        long_string.as_str(),
        "access = {} function tick(e) return tick(e) end",
        "access = setmetatable({}, { __index = function() error('no') end }) function tick(e) end",
        "access = { reads = setmetatable({}, { __len = function() return 1e9 end }) } function tick(e) end",
        "access = {} function tick(e) local t = setmetatable({}, { __gc = function() while true do end end }) end",
        "access = {} function tick(e) table.move({}, 1, 1e15, 2) end",
    ] {
        let limits = LuaLimits {
            instructions: 50_000,
            memory: 4 << 20,
        };
        if let Ok(mut system) = common::load_with(text, limits) {
            let (mut world, _) = probe_world();
            let _ = run(&mut system, &mut world);
        }
    }
}

#[test]
fn every_unsafe_block_has_a_safety_note_and_a_test() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let manifest = std::fs::read_to_string(root.join("Cargo.toml")).unwrap();
    let mut tests = String::new();
    for dir in ["tests/integration/system", "tests/integration/sandbox"] {
        for entry in std::fs::read_dir(root.join(dir)).unwrap() {
            tests.push_str(&std::fs::read_to_string(entry.unwrap().path()).unwrap());
        }
    }
    let mut sources = Vec::new();
    let mut folders = vec![root.join("src")];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                sources.push(path);
            }
        }
    }
    assert!(sources.len() >= 5, "{sources:?}");
    let mut blocks = 0;
    for path in sources {
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            !text.contains("allow(unsafe_code)") && !text.contains("expect(unsafe_code)"),
            "{} opts out of the workspace lint",
            path.display()
        );
        let lines: Vec<&str> = text.lines().collect();
        for (i, line) in lines.iter().enumerate() {
            let code = line.trim_start();
            if code.starts_with("//")
                || !code
                    .split(|c: char| !c.is_alphanumeric() && c != '_')
                    .any(|w| w == "unsafe")
            {
                continue;
            }
            blocks += 1;
            let note = lines[i.saturating_sub(4)..i].join("\n");
            assert!(
                note.contains("SAFETY:"),
                "{}:{}: no SAFETY note",
                path.display(),
                i + 1
            );
            let named = note
                .split("test: ")
                .nth(1)
                .and_then(|r| r.split(|c: char| !c.is_alphanumeric() && c != '_').next())
                .unwrap_or_default();
            assert!(
                !named.is_empty() && tests.contains(&format!("fn {named}(")),
                "{}:{}: the SAFETY note names no existing test",
                path.display(),
                i + 1
            );
        }
    }
    // The shell writes no `unsafe` of its own (the FFI is inside `mlua`), so the workspace's
    // `forbid(unsafe_code)` holds here; a block added later must name its test.
    assert_eq!(
        blocks, 0,
        "update the ADR 0040 ledger entry when this changes"
    );
    assert!(manifest.contains("[lints]\nworkspace = true"));
}

#[test]
fn a_catastrophic_string_pattern_ends_at_the_budget() {
    // Each would backtrack for about n^4 / 24 steps (10^13 here) in the stock C matcher.
    for call in [
        "string.find(s, '.-.-.-.-b')",
        "string.match(s, '.-.-.-.-b')",
        "for _ in string.gmatch(s, '.-.-.-.-b') do end",
        "string.gsub(s, '.-.-.-.-b', '')",
        "s:find('a*a*a*a*b')",
    ] {
        let text = format!(
            "access = {{}}\nlocal s = string.rep('a', 5000)\nfunction tick(e)\n    {call}\nend\n"
        );
        let (done, wait) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut system = load(&text);
            let (mut world, _) = probe_world();
            let _ = done.send(run(&mut system, &mut world));
        });
        let failures = wait
            // A hang guard only, never a speed claim: the budget ends the call long before.
            .recv_timeout(std::time::Duration::from_mins(5))
            .unwrap_or_else(|_| panic!("{call} did not end"));
        assert_eq!(failures.len(), 1, "{call}");
        assert_eq!(failures[0].1, "ATL-LUA-0005", "{call}");
    }
}

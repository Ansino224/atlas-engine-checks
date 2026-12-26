//! The budget of a call (LUA-2): every kind of endless loop ends at it, at the same turn on every
//! run, and what one instruction of Lua does by the length of its values is paid from it
//! (L-script-lua-20). A test counts the turns a call made, never the time it took.

#![expect(clippy::float_cmp, reason = "the values are exact")]

use atlas_script_lua::LuaLimits;

use crate::common::{load, load_with, probe_world, run, run_text, Probe};

pub(super) const BUDGET: u64 = 1_000_000;

/// How many turns of an endless loop with `body` a call with this budget makes, after `before`.
pub(super) fn turns(before: &str, body: &str, instructions: u64) -> f64 {
    let text = format!(
        "access = {{ writes = {{ 'Probe' }} }}
        turns = 0
        {before}
        function tick(e)
            if turns > 0 then e.Probe.a = turns return end
            while true do turns = turns + 1 {body} end
        end"
    );
    let limits = LuaLimits {
        instructions,
        memory: 64 << 20,
    };
    let mut system = load_with(&text, limits).unwrap();
    let (mut world, entity) = probe_world();
    let failed = run_text(&mut system, &mut world).join("\n");
    assert!(failed.contains("ATL-LUA-0005"), "{body}: {failed}");
    assert!(run(&mut system, &mut world).is_empty(), "{body}");
    world.get::<Probe>(entity).unwrap().a
}

/// Asserts that each of `bodies` pays at least `price` steps a turn.
pub(super) fn assert_paid(before: &str, bodies: &[&str], price: u64) {
    let most = (BUDGET / price + 2) as f64;
    let free: Vec<String> = bodies
        .iter()
        .map(|body| (body, turns(before, body, BUDGET)))
        .filter(|(_, turns)| *turns > most)
        .map(|(body, turns)| format!("{body}: {turns} turns, at most {most}"))
        .collect();
    assert!(free.is_empty(), "{}", free.join("\n"));
}

#[test]
fn comparing_two_long_texts_in_a_loop_ends_within_the_budget() {
    // The texts differ in their last byte; `c` is `a` made again.
    let before = "local half = string.rep('a', 1 << 17)
        local a, b, c = half .. half .. '1', half .. half .. '2', half .. half .. '1'
        local t = { of = { a = a, b = b } }
        local list = { a, b }";
    let bodies = [
        "local x = a == b",
        "local x = a ~= b",
        "local x = a < b",
        "local x = a <= b",
        "local x = a > b",
        "local x = a >= b",
        "local x = a == c",
        "local x = a <= a",
        "if a == b then break end",
        "repeat until not (a == b)",
        "local x = t.of.a == t.of['b'] and 1 or 2",
        "local x = (a) == (function() return b end)()",
        "local x = rawequal(a, c)",
        "local x = load('local a, b = ... return a == b')(a, b)",
        "table.sort(list)",
        "local x = getmetatable('').__index == nil, a < b",
    ];
    assert_paid(before, &bodies, (1 << 18) / 16);
}

#[test]
fn a_call_with_very_many_values_ends_within_the_budget() {
    let before = "local list = {}
        for i = 1, 20000 do list[i] = i end
        local function none() end
        local function pass(...) return ... end
        local function deep(n, ...) if n == 0 then return ... end return deep(n - 1, ...) end
        local function beside(n, ...) if n == 0 then return ... end return n, beside(n - 1, ...) end
        local function closing(n, ...)
            local x <close> = nil
            if n == 0 then return ... end
            return closing(n - 1, ...)
        end
        local function many(...)
            local first = turns
            while true do BODY end
        end";
    let bodies = [
        "none(...)",
        "pass(...)",
        "local x = { ... }",
        "local x = select('#', ...)",
        "local x = select(-1, ...)",
        "local x = math.max(...)",
        "local x = table.pack(...)",
        "local x = (string.char(select(2, ...)))",
        "for _ = 1, 1 do none(...) end",
        "local x = (deep(3, ...))",
        "local x = (beside(3, ...))",
        "local x = (closing(3, ...))",
        "goto on ::on:: none(...)",
    ];
    let list: Vec<String> = bodies
        .iter()
        .map(|body| before.replace("BODY", &format!("turns = turns + 1 {body}")))
        .collect();
    let mut free = Vec::new();
    for (body, before) in bodies.iter().zip(&list) {
        // `string.char` wants bytes, `closing` and the rest any values.
        let before = before.replace("list[i] = i", "list[i] = i % 200");
        let turns = turns(&before, "many(table.unpack(list))", BUDGET);
        if turns > 52.0 {
            free.push(format!("{body}: {turns} turns"));
        }
    }
    assert!(free.is_empty(), "{}", free.join("\n"));
}

#[test]
fn values_passed_down_a_recursion_are_paid_at_each_level() {
    // Each level hands on the values of the one below, without a `...` of its own.
    let before = "local list = {}
        for i = 1, 20000 do list[i] = i end
        local function beside(n)
            turns = turns + 1
            if n == 0 then return table.unpack(list) end
            return n, beside(n - 1)
        end";
    let most = turns(before, "beside(1000)", BUDGET);
    // The way down is cheap: one descent of 1 000, and what the way up pays ends the call.
    assert!(most <= 1_002.0, "{most}");
}

#[test]
fn a_long_text_coerced_to_a_number_ends_within_the_budget() {
    let before = "local digits = string.rep('0', 100000) .. '1'";
    let bodies = [
        "local x = math.abs(digits)",
        "local x = math.ceil(digits)",
        "local x = math.floor(digits)",
        "local x = math.fmod(1, digits)",
        "local x = math.max(digits)",
        "local x = math.min(digits)",
        "local x = math.modf(digits)",
        "local x = math.tointeger(digits)",
        "local x = math.ult(digits, 1)",
        "local x = math.sin(digits)",
        "local x = math.sqrt(digits)",
        "local x = math.atan(1, digits)",
        "local x = math.log(2, digits)",
        "local x = math.pow(digits, 1)",
        "local x = math.random(digits)",
        "local x = math.random(1, digits)",
        "math.randomseed(digits)",
        "local x = select(digits, 1)",
        "local x = tonumber(digits)",
        "local x = string.byte('a', digits)",
        "local x = string.byte('a', 1, digits)",
        "local x = string.char(digits)",
        "local x = string.char(1, digits)",
        "local x = string.find('a', 'a', digits)",
        "local x = string.match('a', 'a', digits)",
        "local x = string.gmatch('a', 'a', digits)",
        "local x = string.gsub('a', 'a', 'a', digits)",
        "local x = string.format('%d', digits)",
        "local x = string.pack('i4', digits)",
        "local x = string.rep('a', digits)",
        "local x = string.sub('a', digits)",
        "local x = string.sub('a', 1, digits)",
        "local x = string.unpack('b', 'a', digits)",
        "local x = table.concat({ 1 }, '', digits)",
        "local x = table.concat({ 1 }, '', 1, digits)",
        "table.insert({}, digits, 1)",
        "table.move({ 1 }, digits, 1, 1)",
        "table.remove({ 1 }, digits)",
        "local x = table.unpack({ 1 }, digits)",
        "local x = table.unpack({ 1 }, 1, digits)",
        "local x = utf8.char(digits)",
        "local x = utf8.codepoint('a', digits)",
        "local x = utf8.codepoint('a', 1, digits)",
        "local x = utf8.len('a', digits)",
        "local x = utf8.len('a', 1, digits)",
        "local x = utf8.offset('a', digits)",
        "local x = utf8.offset('a', 1, digits)",
        "local x = digits + 1",
        "local x = -digits",
        "for i = 1, digits do break end",
        "for i = digits, 1 do break end",
        "for i = 1, 1, digits do break end",
        "for i = 1.5, digits do break end",
    ];
    assert_paid(before, &bodies, 100_000 / 16);
}

#[test]
fn every_kind_of_endless_loop_ends_at_the_budget() {
    let before = "local on = true
        local function again() return again() end
        local function deeper() deeper() end
        local index = setmetatable({}, {})
        getmetatable(index).__index = function(t, k) return t[k], t[k] end
        local function each() return 1 end
        local add = setmetatable({}, { __add = function(a, b) return a + b end })";
    for body in [
        "while true do end",
        "while on do local x = 1 end",
        "repeat until false",
        "repeat local x = 1 until not on",
        "for i = 1, math.huge do end",
        "for i = 1, 2, 0.0000001 do end",
        "for i = 1, 1 << 62 do end",
        "for _ in each do end",
        "for _ in pairs({ 1 }) do while on do end end",
        "::top:: goto top",
        "::top:: do local x = 1 goto top end",
        "::top:: for i = 1, 3 do if i == 2 then goto top end end",
        "while true do for i = 1, 3 do goto on end ::on:: end",
        "while true do if on then goto on end local x = 1 ::on:: end",
        "do goto low end ::high:: do goto low end ::low:: goto high",
        "again()",
        "load('while true do end')()",
        "load('local function f() return f() end return f()')()",
        "load('::top:: goto top')()",
        "load(\"load('while true do end')()\")()",
        "string.gsub('a', 'a', function() while true do end end)",
        "table.sort({ 3, 2, 1 }, function() while true do end end)",
        "tostring(setmetatable({}, { __tostring = function() while true do end end }))",
        "for i = 1, 40 do local f = function() while true do end end f() end",
        "-- a comment\r while true do end",
        "local s = 'a\\z\n   b' while true do end",
        "local s = 'a\\\r\nb' while true do end",
        "local x = 0xe+1 while true do end",
        "while true do\x0bend",
    ] {
        let made = turns(before, body, 50_000);
        assert!(made <= 50_000.0, "{body}: {made}");
    }
    // These may also end at the depth of the stack, as in Lua itself.
    for body in ["deeper()", "local x = index.x", "local x = add + 1"] {
        let text = format!("access = {{}}\n{before}\nfunction tick(e) {body} end");
        let limits = LuaLimits {
            instructions: 50_000,
            ..LuaLimits::default()
        };
        let failed = run(&mut load_with(&text, limits).unwrap(), &mut probe_world().0);
        assert_eq!(failed.len(), 1, "{body}");
        let code = failed[0].1.as_str();
        assert!(["ATL-LUA-0005", "ATL-LUA-0007"].contains(&code), "{code}");
    }
}

#[test]
fn an_error_keeps_its_line() {
    for (body, line, says) in [
        (
            "local t = nil\nlocal x = t.x",
            4,
            "index a nil value (local 't')",
        ),
        ("local x = 1 < {}", 3, "compare number with table"),
        (
            "local a, b = 1, e\n\nif a < b then end",
            5,
            "compare number with table",
        ),
        (
            "local a, b = nofield, 1\nreturn a < b",
            4,
            "compare nil with number",
        ),
        (
            "while true do\nlocal x = 1\nnothing()\nend",
            5,
            "call a nil value (global 'nothing')",
        ),
        (
            "for i = 1, 3 do\nif i == 2 then error('at two') end end",
            4,
            "at two",
        ),
        ("for i = 1, nofield do end", 3, "nofield"),
        (
            "local f = function(...)\nreturn 1, (...).x end\nf()",
            4,
            "index a nil value",
        ),
        (
            "return 1,\nnothing()",
            4,
            "call a nil value (global 'nothing')",
        ),
        ("local s = 'a\\\nb'\nerror('after')", 5, "after"),
    ] {
        let mut system = load(&format!("access = {{}}\nfunction tick(e)\n{body}\nend"));
        let failed = run_text(&mut system, &mut probe_world().0).join("\n");
        assert!(
            failed.contains(&format!("test.lua:{line}: ")),
            "{body}: {failed}"
        );
        assert!(failed.contains(says), "{body}: {failed}");
    }
}

#[test]
fn a_name_of_the_count_is_refused() {
    for text in ["local __atlas_c = {}", "x.__atlas_n = 1", "goto __atlas_x"] {
        let refused = load_with(
            &format!("access = {{}}\nfunction tick(e) {text} ::__atlas_x:: end"),
            LuaLimits::default(),
        );
        let refused = refused.err().unwrap();
        assert_eq!(refused.code().to_string(), "ATL-LUA-0002", "{text}");
        assert!(refused.to_string().contains("at line 2"), "{refused}");
    }
    let mut system = load("access = {}\nfunction tick(e) load('__atlas_c = 1') end");
    let failed = run_text(&mut system, &mut probe_world().0).join("\n");
    assert!(failed.contains("ATL-LUA-0002"), "{failed}");
}

#[test]
fn the_count_is_not_in_a_save() {
    let mut system = load(
        "access = {}\nkept = 1
        function tick(e) for i = 1, 10 do kept = kept + 1 end load('later = 2')() end",
    );
    assert!(run(&mut system, &mut probe_world().0).is_empty());
    let state = format!("{:?}", system.state().unwrap());
    assert!(
        state.contains("kept") || state.contains("[107, 101, 112, 116]"),
        "{state}"
    );
    assert_eq!(system.state().unwrap().globals.len(), 2, "{state}");
    assert!(!state.contains("atlas"), "{state}");
}

#[test]
fn the_budget_ends_at_the_same_turn_on_every_run() {
    let before = "words = {}
        for i = 1, 200 do words['w' .. i] = i end";
    let body = "local sum, text = 0, ''
        for k, v in pairs(words) do sum = sum + v text = text .. k end
        table.sort({ 3, 1, 2 }, function(a, b) return a < b end)
        if text < tostring(sum) then turns = turns + 0 end";
    let first = turns(before, body, 300_000);
    assert!(first > 1.0, "{first}");
    for _ in 0..5 {
        assert_eq!(turns(before, body, 300_000), first);
    }
}

#[test]
fn a_limit_is_kept_in_the_same_turn_after_a_call_that_ended_well() {
    // What an earlier call left of its count is not in the next one.
    let text = |warm: u32| {
        format!(
            "access = {{ writes = {{ 'Probe' }} }}
            calls, turns = 0, 0
            function tick(e)
                calls = calls + 1
                if calls <= {warm} then for i = 1, 137 do end return end
                if turns > 0 then e.Probe.a = turns return end
                while true do turns = turns + 1 end
            end"
        )
    };
    let made = [0, 1, 7].map(|warm| {
        let limits = LuaLimits {
            instructions: 5_000,
            ..LuaLimits::default()
        };
        let mut system = load_with(&text(warm), limits).unwrap();
        let (mut world, entity) = probe_world();
        for _ in 0..warm + 2 {
            run(&mut system, &mut world);
        }
        world.get::<Probe>(entity).unwrap().a
    });
    assert!(made[0] > 100.0, "{made:?}");
    assert_eq!(made[1], made[0]);
    assert_eq!(made[2], made[0]);
}

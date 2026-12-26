//! Tests of `pattern`: the own matcher gives what Lua 5.4's `string.find`, `match`, `gmatch`
//! and `gsub` give (the stock functions are the oracle, in the same state), and it charges its
//! steps to the budget.

use std::sync::Arc;

use mlua::{Lua, Value};
use proptest::prelude::*;

use crate::sandbox::Budget;

/// A plain Lua state with the stock functions in `string` and the own ones in `own`, and a
/// `same(name, ...)` that calls both and returns nothing when they agree, or the two results.
fn oracle(limit: u64) -> (Lua, Arc<Budget>) {
    let lua = Lua::new();
    let budget = Budget::new(limit);
    let own = lua.create_table().unwrap();
    super::install(&lua, &own, &budget, usize::MAX).unwrap();
    lua.globals().set("own", own).unwrap();
    lua.load(COMPARE).exec().unwrap();
    (lua, budget)
}

const COMPARE: &str = r##"
local function show(ok, ...)
    if not ok then return "error" end
    local out = {}
    for i = 1, select("#", ...) do
        local v = select(i, ...)
        out[#out + 1] = math.type(v) or type(v) .. ":" .. tostring(v)
        if type(v) == "string" or type(v) == "number" then out[#out] = out[#out] .. "=" .. v end
    end
    return table.concat(out, "|")
end
local function iterate(lib, s, p, init)
    local out = {}
    local ok, err = pcall(function()
        for a, b in lib.gmatch(s, p, init) do out[#out + 1] = show(true, a, b) end
    end)
    if not ok then return "error" end
    return table.concat(out, ";")
end
function same(name, ...)
    local a, b
    if name == "gmatch" then
        a, b = iterate(string, ...), iterate(own, ...)
    else
        a, b = show(pcall(string[name], ...)), show(pcall(own[name], ...))
    end
    if a ~= b then return a .. "  <stock own>  " .. b end
end
"##;

fn check(lua: &Lua, call: &str) {
    let result: Value = lua.load(format!("return {call}")).eval().unwrap();
    if let Value::String(s) = result {
        panic!("{call}: {}", s.to_string_lossy());
    }
}

#[test]
fn the_own_matcher_gives_what_lua_gives_on_known_cases() {
    let (lua, _) = oracle(u64::MAX);
    let cases: &[(&str, &str)] = &[
        ("hello world", "o w"),
        ("hello world", "l+"),
        ("hello world", "(h)(e)"),
        ("hello world", "()ll()"),
        ("hello", "^h"),
        ("hello", "^e"),
        ("hello", "o$"),
        ("hello", "l$"),
        ("a$b", "$b"),
        ("aaab", "a-b"),
        ("aaab", "a*"),
        ("aaab", "a?a?b"),
        ("  key = value  ", "(%w+)%s*=%s*(%w+)"),
        ("THE (quick) fox", "%((%a+)%)"),
        ("f(a(b)c)d", "%b()"),
        ("f(a(b)c", "%b()"),
        ("THE (quick) fox", "%f[%a]%a+"),
        ("hello hello", "(l+)o %1"),
        ("abc", "[a-b]+"),
        ("a]c", "[]]"),
        ("a-c", "[a%-]+"),
        ("a^c", "[%^c]+"),
        ("abc", "[^a]+"),
        ("0x1F zz", "%x+"),
        ("tab\there", "%c"),
        ("x.y", "%."),
        ("x.y", "."),
        ("", ""),
        ("", "a*"),
        ("abc", ""),
        ("abc", "()"),
        ("abc", "%"),
        ("abc", "[a"),
        ("abc", "(a"),
        ("abc", "a)"),
        ("abc", "%1"),
        ("abc", "(a)%2"),
        ("abc", "%f"),
        ("abc", "%b"),
        ("abc", "%ba"),
        ("abc", "((a)"),
        ("a\0b", "%z"),
        ("a\0b", "\0"),
        ("A1 b2_", "%W"),
        ("A1 b2_", "%U+"),
        ("hello", "(()h)"),
        ("x = 1, y = 2", "(%w+) = (%w+)"),
        ("abc", "a.-c"),
        ("abcbc", "(b)(c)"),
        // Backtracking one item at a time, an escape before the last byte of a set, a `-` that
        // ends a set (found by hand mutations).
        ("aaab", "a*ab"),
        ("xaaab", "a+ab"),
        ("a]", "[%]"),
        ("x-a", "[a-]+"),
    ];
    for (s, p) in cases {
        let (s, p) = (lua_quote(s), lua_quote(p));
        for init in ["", ", 1", ", 2", ", -1", ", -10", ", 0", ", 4", ", 10"] {
            check(&lua, &format!("same('find', {s}, {p}{init})"));
            check(
                &lua,
                &format!(
                    "same('find', {s}, {p}{init}{}, true)",
                    if init.is_empty() { ", 1" } else { "" }
                ),
            );
            check(&lua, &format!("same('match', {s}, {p}{init})"));
            check(&lua, &format!("same('gmatch', {s}, {p}{init})"));
        }
        for repl in [
            "'<%0>'",
            "'%1-%1'",
            "'%%'",
            "'%'",
            "'%x'",
            "5",
            "{ a = 'A', b = false }",
            "function(x) return x and x:upper() end",
            "function() return {} end",
            "true",
        ] {
            check(&lua, &format!("same('gsub', {s}, {p}, {repl})"));
            check(&lua, &format!("same('gsub', {s}, {p}, {repl}, 1)"));
            check(&lua, &format!("same('gsub', {s}, {p}, {repl}, 0)"));
            check(&lua, &format!("same('gsub', {s}, {p}, {repl}, -1)"));
        }
    }
    // Numbers stand for strings; wrong types are errors in both.
    check(&lua, "same('find', 12345, 34)");
    check(&lua, "same('gsub', 12345, 3, 9)");
    check(&lua, "same('find', nil, 'a')");
    check(&lua, "same('find', 'a', {})");
    check(&lua, "same('find', 'abc', 'b', 1.5)");
    check(&lua, "same('find', 'abc', 'b', '2')");
    check(&lua, "same('gsub', 'abc', 'b')");
    check(&lua, "same('gsub', 'abc', 'b', 'x', 'y')");
    // The method syntax reaches the same functions through the string metatable.
    check(&lua, "same('match', 'k=v', '(%w)=(%w)')");
}

#[test]
fn a_pattern_charges_its_steps_and_stops_at_the_budget() {
    let (lua, budget) = oracle(100_000);
    let error = lua
        .load("return own.find(string.rep('a', 3000), '.-.-.-b')")
        .eval::<Value>()
        .unwrap_err();
    assert!(error.to_string().contains("instruction budget"), "{error}");
    assert!(budget.exhausted());
    // A cheap pattern under the same limit passes and is charged.
    let (lua, budget) = oracle(100_000);
    let found: i64 = lua
        .load("return own.find(string.rep('a', 100) .. 'b', 'b')")
        .eval()
        .unwrap();
    assert_eq!(found, 101);
    assert!(budget.used() >= 100, "{}", budget.used());
    assert!(!budget.exhausted());
    // The charge stops exactly at the limit.
    let budget = Budget::new(10);
    assert!(budget.charge(9).is_ok());
    assert!(!budget.exhausted());
    assert!(budget.charge(1).is_err());
    assert!(budget.exhausted());
}

/// A step each time a piece is tried, and one for 16 bytes of a set each time it is read: twice
/// (three times for `%f`) to find its end and to look in it, then once for each byte it takes.
#[test]
fn a_long_set_and_a_copy_cost_exactly_their_bytes() {
    let (lua, budget) = oracle(u64::MAX);
    let prelude = "set = '[' .. string.rep('b', 158) .. ']'
        before = string.rep('a', 32) text = before .. 'b'";
    lua.load(prelude).exec().unwrap();
    for (call, steps) in [
        ("own.find('x', set)", 10 + 2 * (1 + 20)),
        ("own.find(text, '^' .. before .. set)", 12 + 32 + 21 + 1),
        (
            "own.find(text, '^' .. before .. '%f' .. set)",
            12 + 32 + 31 + 1,
        ),
        (
            "own.find(text, '^' .. before .. set .. '*')",
            12 + 32 + 21 + 11 + 1,
        ),
        (
            "own.find(text, '^' .. before .. set .. '-$')",
            12 + 32 + 21 + 11 + 1,
        ),
        // 1600 matches of two steps, the end of the text, and 1600 bytes written.
        ("own.gsub(string.rep('a', 1600), 'a', 'b')", 3201 + 100),
    ] {
        let before = budget.used();
        lua.load(call).exec().unwrap();
        assert_eq!(budget.used() - before, steps, "{call}");
    }
}

#[test]
fn deep_patterns_are_refused_like_lua_does() {
    let (lua, _) = oracle(u64::MAX);
    check(
        &lua,
        "same('find', string.rep('a', 300), string.rep('a?', 300))",
    );
    check(
        &lua,
        "same('match', 'x', string.rep('(', 40) .. 'x' .. string.rep(')', 40))",
    );
}

#[test]
fn a_replacement_larger_than_the_memory_limit_is_refused() {
    let lua = Lua::new();
    let budget = Budget::new(u64::MAX);
    let own = lua.create_table().unwrap();
    super::install(&lua, &own, &budget, 1 << 20).unwrap();
    lua.globals().set("own", own).unwrap();
    let error = lua
        .load("return own.gsub(string.rep('a', 2000), '', string.rep('x', 2000))")
        .eval::<Value>()
        .unwrap_err();
    assert!(crate::sandbox::is_memory(&error), "{error}");
}

fn lua_quote(text: &str) -> String {
    let mut out = String::from("\"");
    for b in text.bytes() {
        if b.is_ascii_graphic() && b != b'"' && b != b'\\' || b == b' ' {
            out.push(char::from(b));
        } else {
            out.push('\\');
            out.push_str(&b.to_string());
        }
    }
    out.push('"');
    out
}

/// Pattern pieces: classes, sets, quantifiers, anchors, captures, balances, frontiers and
/// back references, well and badly formed.
const PIECES: [&str; 26] = [
    "a", "b", ".", "%a", "%d", "%s", "[ab]", "[^a]", "[a-c]", "*", "+", "-", "?", "^", "$", "(",
    ")", "()", "%1", "%2", "%b()", "%f[%w]", "%", "[", "]", "x",
];

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    #[test]
    fn random_patterns_give_what_lua_gives(
        subject in proptest::collection::vec(prop::sample::select(b"ab()x1 ^$%-".to_vec()), 0..12),
        pieces in proptest::collection::vec(prop::sample::select(PIECES.to_vec()), 0..7),
        init in -4_i64..14,
    ) {
        let (lua, _) = oracle(u64::MAX);
        let s = lua_quote(&String::from_utf8(subject).unwrap());
        let p = lua_quote(&pieces.concat());
        for call in [
            format!("same('find', {s}, {p}, {init})"),
            format!("same('find', {s}, {p}, {init}, true)"),
            format!("same('match', {s}, {p}, {init})"),
            format!("same('gmatch', {s}, {p}, {init})"),
            format!("same('gsub', {s}, {p}, '[%0]')"),
            format!("same('gsub', {s}, {p}, function(a, b) return b end, 2)"),
        ] {
            let result: Value = lua.load(format!("return {call}")).eval().unwrap();
            if let Value::String(text) = result {
                prop_assert!(false, "{}: {}", call, text.to_string_lossy());
            }
        }
    }
}

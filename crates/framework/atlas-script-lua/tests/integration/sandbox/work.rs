//! The work a script asks of the functions of the sandbox is paid from its instruction budget,
//! and the bytes they hold are inside its memory limit. The C functions of Lua count no
//! steps, so each function a script can reach is in one reviewed table here, with why it
//! is cheap or with a call that must end at the budget.

use std::collections::BTreeSet;
use std::sync::mpsc::channel;
use std::time::Duration;

use atlas_script::CALLS;
use atlas_script_lua::LuaLimits;

use crate::common::{load_with, probe_world, run, run_text, Probe};

/// A guard against a hang only, never a speed claim.
const HANG: Duration = Duration::from_mins(5);

/// Runs `script` once under `limits` on its own thread; the texts of the failures, of the load
/// too, one a line.
pub(super) fn failure(script: &str, limits: LuaLimits) -> String {
    let (done, wait) = channel();
    let text = script.to_owned();
    std::thread::spawn(move || {
        let _ = done.send(match load_with(&text, limits) {
            Err(error) => error.to_string(),
            Ok(mut system) => run_text(&mut system, &mut probe_world().0).join("\n"),
        });
    });
    let failed = wait.recv_timeout(HANG);
    failed.unwrap_or_else(|_| "it did not end".to_owned())
}

pub(super) fn tick(before: &str, body: &str) -> String {
    format!("access = {{}}\n{before}\nfunction tick(e)\n{body}\nend\n")
}

fn assert_code(script: &str, limits: LuaLimits, code: &str) {
    let failed = failure(script, limits);
    assert!(failed.contains(code), "{script}\n{code} expected: {failed}");
}

const BUDGET: &str = "ATL-LUA-0005";
const MEMORY: &str = "ATL-LUA-0006";

fn limits(instructions: u64, memory: usize) -> LuaLimits {
    LuaLimits {
        instructions,
        memory,
    }
}

#[test]
fn gsub_with_a_huge_replacement_is_refused_within_the_memory_limit() {
    // The replacement ends in an error, so the answer says whether the 40 MB before it were
    // built outside the limit of 1 MiB.
    let text = tick(
        "local s, r = string.rep('a', 4000), string.rep('%0', 10000) .. '%'",
        "string.gsub(s, '.*', r)",
    );
    assert_code(&text, limits(1 << 40, 1 << 20), MEMORY);
    // The bytes of the results are paid too.
    let text = tick(
        "local s, r = string.rep('a', 4000), string.rep('%0', 100)",
        "for i = 1, 100 do string.gsub(s, '.*', r, 1) end",
    );
    assert_code(&text, limits(1_000_000, 64 << 20), BUDGET);
}

#[test]
fn garbage_does_not_make_a_gsub_fail() {
    let text = tick(
        "local s = string.rep('a', 100000)",
        "for i = 1, 200 do local t = string.gsub(s, '^a', 'b') end",
    );
    assert_eq!(failure(&text, limits(1 << 40, 1 << 20)), "");
}

#[test]
fn table_insert_and_remove_with_a_lying_length_stop_at_the_budget() {
    for length in ["1 << 22", "1 << 62"] {
        let lying =
            format!("local t = setmetatable({{}}, {{ __len = function() return {length} end }})");
        for call in ["table.insert(t, 1, 0)", "table.remove(t, 1)"] {
            assert_code(&tick(&lying, call), limits(100_000, 16 << 20), BUDGET);
        }
    }
}

#[test]
fn string_rep_of_nothing_stops_at_the_budget() {
    for count in ["1 << 24", "math.maxinteger"] {
        let text = tick("", &format!("string.rep('', {count})"));
        assert_code(&text, limits(100_000, 16 << 20), BUDGET);
    }
}

#[test]
fn gmatch_iterators_are_charged_to_the_memory_limit() {
    // Each iterator is over a text of its own that only it holds: 100 of 32 KB.
    let text = tick(
        "",
        "local kept = {}
        for i = 1, 100 do kept[i] = string.gmatch(string.rep('a', 32000) .. i, 'b') end",
    );
    assert_code(&text, limits(1 << 40, 1 << 20), MEMORY);
}

#[test]
fn a_plain_find_is_charged_by_the_work_it_does() {
    // 10^8 comparisons of a byte.
    let before = "local s, p = string.rep('a', 20000), string.rep('a', 10000) .. 'b'";
    for call in ["string.find(s, p, 1, true)", "string.find(s, p)"] {
        assert_code(&tick(before, call), limits(100_000, 16 << 20), BUDGET);
    }
    // A text that differs early costs its length.
    let text = tick(before, "for i = 1, 4 do string.find(s, 'ba', 1, true) end");
    assert_eq!(failure(&text, limits(100_000, 16 << 20)), "");
}

#[test]
fn a_long_set_is_charged_by_its_length() {
    let before = "local s, p = string.rep('a', 200), '[' .. string.rep('b', 100000) .. ']'";
    for call in [
        "string.find(s, p)",
        "string.find(s, '%f' .. p)",
        "string.find(s, p .. '-c')",
        "string.find(string.rep('b', 200), p .. '*')",
        "string.find(string.rep('b', 200), p .. '-c')",
    ] {
        assert_code(&tick(before, call), limits(200_000, 16 << 20), BUDGET);
    }
}

#[test]
fn joining_long_texts_is_charged() {
    let text = tick(
        "local s = string.rep('a', 1 << 20)",
        "for i = 1, 3000 do local t = s .. i end",
    );
    assert_code(&text, limits(500_000, 16 << 20), BUDGET);
}

#[test]
fn some_joins_of_a_text_fit_in_the_budget() {
    let text = tick(
        "local s = string.rep('a', 100000)",
        "for i = 1, 2000 do local t = s .. i end",
    );
    assert_eq!(failure(&text, limits(1_000_000, 16 << 20)), "");
}

#[test]
fn many_small_tables_cost_only_their_instructions() {
    // About 100 bytes an instruction, with 3 MB kept: what an ordinary script does at most.
    let text = tick(
        "local kept = {} for i = 1, 20000 do kept[i] = { x = i, y = i } end",
        "for i = 1, 100000 do local t = { x = i, y = i, z = i } end",
    );
    assert_eq!(failure(&text, limits(1_000_000, 16 << 20)), "");
}

#[test]
fn a_close_handler_cannot_run_past_the_budget() {
    // Each handler leaves a new one behind before it loops: without a stop, one budget each.
    // Which step the budget ends at decides whether Lua gets to the handler at all.
    let text = "access = { writes = { 'Probe' } }
        runs = 0
        local meta = {}
        local function nothing() end
        meta.__close = function()
            runs = runs + 1
            if runs < 20 then
                local again <close> = setmetatable({}, meta)
                while true do nothing() end
            end
        end
        function tick(e)
            if runs > 0 then e.Probe.a = runs return end
            local first <close> = setmetatable({}, meta)
            runs = 0.5
            while true do nothing() end
        end";
    for instructions in 900..920 {
        let mut system = load_with(text, limits(instructions, 1 << 20)).unwrap();
        let (mut world, entity) = probe_world();
        assert_eq!(run(&mut system, &mut world)[0].1, BUDGET);
        assert!(run(&mut system, &mut world).is_empty());
        let runs = world.get::<Probe>(entity).unwrap().a;
        assert_eq!(runs.to_bits(), 0.5_f64.to_bits(), "{runs} handlers ran");
    }
}

/// Lua's sort asks the clock for its pivots when a list divides badly (the first, the middle and
/// the last value are the smallest here), and ties then come out in another order each time.
#[test]
fn a_sort_with_ties_is_the_same_on_every_run() {
    let text = tick(
        "",
        "local n, t = 2000, {}
        for i = 1, n do t[i] = { k = (i * 7919 % n) // 10 + 10, i = i } end
        t[1].k, t[n].k, t[(1 + n) // 2].k = 1, 2, 3
        local turns = 0
        table.sort(t, function(a, b) turns = turns + 1 return a.k < b.k end)
        local hash = 0
        for i = 1, n do
            if i > 1 and t[i].k < t[i - 1].k then error('not sorted at ' .. i) end
            hash = (hash * 31 + t[i].i) % 1000000007
        end
        error('hash ' .. hash .. ' in ' .. turns)",
    );
    let first = failure(&text, LuaLimits::default());
    assert!(first.contains("hash "), "{first}");
    for _ in 0..10 {
        assert_eq!(failure(&text, LuaLimits::default()), first);
    }
}

#[test]
fn a_sort_of_any_length_sorts() {
    let text = tick(
        "",
        "for _, n in ipairs({ 0, 1, 2, 127, 128, 129, 256, 257, 700 }) do
            local t, sum = {}, 0
            for i = 1, n do t[i] = i * 31 % 97 sum = sum + t[i] end
            table.sort(t)
            for i = 1, n do
                if i > 1 and t[i] < t[i - 1] then error(n .. ' not sorted at ' .. i) end
                sum = sum - t[i]
            end
            if sum ~= 0 or #t ~= n then error(n .. ' lost values') end
            table.sort(t, function(a, b) return a > b end)
            for i = 2, n do
                if t[i] > t[i - 1] then error(n .. ' not turned at ' .. i) end
            end
        end",
    );
    assert_eq!(failure(&text, LuaLimits::default()), "");
}

#[test]
fn an_error_of_a_wrapped_function_names_the_line_of_the_script() {
    for (call, name) in [
        ("table.concat({ {} })", "concat"),
        ("string.upper()", "upper"),
        ("string.rep('a', 'b')", "rep"),
        ("table.insert({}, 9, 1)", "insert"),
        ("string.sub()", "sub"),
    ] {
        let failed = failure(&tick("", call), limits(100_000, 1 << 20));
        assert!(failed.contains("test.lua:4: "), "{call}: {failed}");
        assert!(failed.contains(name), "{call}: {failed}");
        assert!(!failed.contains("sandbox:"), "{call}: {failed}");
    }
}

#[test]
fn long_names_given_to_engine_calls_are_charged() {
    for call in ["sound_play(s)", "log_info(s)", "value_set_number(s, 1)"] {
        let text = tick(
            "local s = string.rep('a', 1 << 20)",
            &format!("for i = 1, 40 do {call} end"),
        );
        assert_code(&text, limits(1_000_000, 16 << 20), BUDGET);
    }
}

/// Why a function of the sandbox cannot work long for one instruction.
enum Review {
    /// Its work is constant, or goes with the arguments the instruction already copied, or it
    /// runs in Lua, where the turns of a loop count.
    Cheap,
    /// It pays by its work: this call, a hundred times over big values, ends at the budget.
    Paid(&'static str),
}
use Review::{Cheap, Paid};

/// Every function a script can reach, but for the engine calls (they are the rows of `CALLS`,
/// and pay for their names above). `text` is 1 MiB, `list` has 100 000 numbers.
const REVIEWED: &[(&str, Review)] = &[
    ("_G.assert", Cheap),
    ("_G.error", Cheap),
    ("_G.getmetatable", Cheap),
    ("_G.ipairs", Cheap),
    ("_G.load", Paid("load(text)")),
    ("_G.next", Paid("next(list)")),
    ("_G.pairs", Paid("pairs(list)")),
    ("_G.rawequal", Paid("rawequal(text, twin)")),
    ("_G.rawget", Cheap),
    ("_G.rawlen", Cheap),
    ("_G.rawset", Cheap),
    ("_G.select", Paid("select(digits, 1)")),
    ("_G.setmetatable", Cheap),
    ("_G.tonumber", Paid("tonumber(text)")),
    ("_G.tostring", Cheap),
    ("_G.type", Cheap),
    ("math.abs", Paid("math.abs(digits)")),
    ("math.acos", Paid("math.acos(digits)")),
    ("math.asin", Paid("math.asin(digits)")),
    ("math.atan", Paid("math.atan(digits)")),
    ("math.ceil", Paid("math.ceil(digits)")),
    ("math.cos", Paid("math.cos(digits)")),
    ("math.exp", Paid("math.exp(digits)")),
    ("math.floor", Paid("math.floor(digits)")),
    ("math.fmod", Paid("math.fmod(1, digits)")),
    ("math.log", Paid("math.log(digits)")),
    ("math.max", Paid("math.max(digits)")),
    ("math.min", Paid("math.min(digits)")),
    ("math.modf", Paid("math.modf(digits)")),
    ("math.pow", Paid("math.pow(1, digits)")),
    ("math.random", Paid("math.random(digits)")),
    ("math.randomseed", Paid("math.randomseed(digits)")),
    ("math.sin", Paid("math.sin(digits)")),
    ("math.sqrt", Paid("math.sqrt(digits)")),
    ("math.tan", Paid("math.tan(digits)")),
    ("math.tointeger", Paid("math.tointeger(digits)")),
    ("math.type", Cheap),
    ("math.ult", Paid("math.ult(1, digits)")),
    ("string.byte", Paid("string.byte(text, 1, 100000)")),
    ("string.char", Paid("string.char(digits)")),
    ("string.find", Paid("string.find('', text)")),
    ("string.format", Paid("string.format('%s', text)")),
    ("string.gmatch", Paid("string.gmatch(text, 'b')()")),
    ("string.gsub", Paid("string.gsub('', 'b', text)")),
    ("string.len", Cheap),
    ("string.lower", Paid("text:lower()")),
    ("string.match", Paid("string.match(text, 'b')")),
    ("string.pack", Paid("string.pack('c1000000', '')")),
    (
        "string.packsize",
        Paid("string.packsize((' '):rep(1000000))"),
    ),
    ("string.rep", Paid("text:rep(2)")),
    ("string.reverse", Paid("text:reverse()")),
    ("string.sub", Paid("text:sub(2)")),
    ("string.unpack", Paid("string.unpack('c1000000', text)")),
    ("string.upper", Paid("text:upper()")),
    ("strings.__add", Paid("out = digits + 1")),
    ("strings.__div", Paid("out = digits / 1")),
    ("strings.__idiv", Paid("out = digits // 1")),
    ("strings.__mod", Paid("out = 1 % digits")),
    ("strings.__mul", Paid("out = digits * 1")),
    ("strings.__pow", Paid("getmetatable('').__pow(digits, 1)")),
    ("strings.__sub", Paid("out = 1 - digits")),
    ("strings.__unm", Paid("out = -digits")),
    ("table.concat", Paid("table.concat(list)")),
    (
        "table.insert",
        Paid("table.insert(list, 1, 0) list[#list] = nil"),
    ),
    (
        "table.move",
        Paid("table.move(list, 1, 100000, 2) list[#list] = nil"),
    ),
    ("table.pack", Cheap),
    (
        "table.remove",
        Paid("table.insert(list, table.remove(list, 1))"),
    ),
    ("table.sort", Paid("table.sort(list)")),
    ("table.unpack", Paid("table.unpack(list)")),
    ("utf8.char", Paid("utf8.char(digits)")),
    ("utf8.codepoint", Paid("utf8.codepoint(text, 1, 100000)")),
    ("utf8.codes", Paid("utf8.codes('a')(tails, 1)")),
    ("utf8.len", Paid("utf8.len(text)")),
    ("utf8.offset", Paid("utf8.offset(text, 1000000)")),
];

/// The names of the functions in the globals, in their tables and in the metatable of the
/// strings, one a line, through the error of the call.
const WALK: &str = "
    local names = {}
    local function walk(place, t)
        for name, value in pairs(t) do
            if type(value) == 'function' then names[#names + 1] = place .. '.' .. name end
        end
    end
    walk('strings', getmetatable(''))
    for name, value in pairs(_G) do
        if type(value) == 'table' then walk(name, value) end
    end
    error('found:' .. table.concat(names, ' '))";

/// Would have caught what L-script-lua-01 missed: a function nobody looked at fails here by its
/// name, and one that says it pays is made to.
#[test]
fn every_function_of_the_sandbox_is_reviewed() {
    let failed = failure(&tick("", WALK), LuaLimits::default());
    let (_, found) = failed.split_once("found:").unwrap();
    let calls: BTreeSet<String> = CALLS.iter().map(|c| format!("_G.{}", c.flat)).collect();
    let found: BTreeSet<&str> = found
        .split(|c: char| c.is_whitespace() || c == '`')
        .filter(|name| name.contains('.') && *name != "_G.tick" && !calls.contains(*name))
        .collect();
    let reviewed: BTreeSet<&str> = REVIEWED.iter().map(|(name, _)| *name).collect();
    assert_eq!(found, reviewed);
}

#[test]
fn every_function_that_works_by_length_pays_for_it() {
    let before = "local text, list = string.rep('a', 1 << 20), {}
        local twin = string.rep('a', 1 << 20)
        for i = 1, 100000 do list[i] = i % 10 end
        local digits = string.rep('0', 1000000) .. '1'
        local tails = 'a' .. string.rep('\\x80', 1000000)
        local out";
    let mut free = Vec::new();
    for (name, review) in REVIEWED {
        let Paid(call) = review else { continue };
        let text = tick(before, &format!("for i = 1, 100 do {call} end"));
        let failed = failure(&text, limits(3_000_000, 64 << 20));
        if !failed.contains(BUDGET) {
            free.push(format!("{name}: {failed}"));
        }
    }
    assert!(free.is_empty(), "{}", free.join("\n"));
}

/// The calls of the next test.
const ANSWERS: &str = r##"
    local long = string.rep("ab", 300)
    local proxy = function(data)
        return setmetatable({}, {
            __len = function() return #data end,
            __index = function(_, k) return data[k] end,
            __newindex = function(_, k, v) data[k] = v end,
        }), data
    end
    local function list(...)
        local out = {}
        for i = 1, select("#", ...) do out[i] = tostring((select(i, ...))) end
        return table.concat(out, ",")
    end
    local function same(got, want)
        if got ~= want then error("got " .. tostring(got) .. " want " .. want, 2) end
    end
    same(#long, 600)
    same(string.rep("a", 3, "-"), "a-a-a")
    same(string.rep("a", 0) .. string.rep("a", -1) .. string.rep("", 5), "")
    same(string.rep(7, "2"), "77")
    same(#long:upper() .. long:upper():sub(1, 2), "600AB")
    same(#long:lower() .. long:reverse():sub(1, 2), "600ba")
    same(#long:sub(2) .. "," .. #long:sub(-3) .. "," .. #long:sub(-9999, 9999), "599,3,600")
    same(#long:sub(5, 4) .. long:sub(0, 1) .. #long:sub(math.mininteger, math.maxinteger), "0a600")
    same(list(long:byte()) .. ";" .. list(long:byte(-1)) .. ";" .. list(long:byte(2, 3)), "97;98;98,97")
    same(select("#", long:byte(1, -1)), 600)
    same(list(string.byte("")), "")
    local t = {}
    table.insert(t, "a") table.insert(t, 1, "b") table.insert(t, 3, "c")
    same(table.concat(t), "bac")
    same(list(table.remove(t, 1), table.remove(t), #t), "b,c,1")
    same(list(table.remove({}), table.remove({}, 0), table.remove({ 1 }, 2)), "nil,nil,nil")
    local big = {}
    for i = 1, 400 do big[i] = i end
    table.insert(big, 2, "x")
    same(list(big[1], big[2], big[3], big[401]), "1,x,2,400")
    same(list(table.remove(big, 2), big[2], #big), "x,2,400")
    same(select("#", table.unpack(big)), 400)
    same(list(table.unpack(big, 399)) .. ";" .. list(table.unpack(big, 3, 2)), "399,400;")
    same(table.concat(big, "-", 398) .. table.concat(big, "-", 2, 3) .. table.concat({}), "398-399-4002-3")
    table.sort(big, function(a, b) return a > b end)
    same(list(big[1], big[400]), "400,1")
    table.sort(big)
    same(list(big[1], big[400]), "1,400")
    local p, data = proxy({ 3, 1, 2 })
    table.sort(p)
    same(table.concat(data, ","), "1,2,3")
    same(table.concat(p, ","), "1,2,3")
    same(list(table.unpack(p)), "1,2,3")
    table.insert(p, 4) table.insert(p, 1, 0)
    same(table.concat(data, ","), "0,1,2,3,4")
    same(list(table.remove(p, 2), table.remove(p)), "1,4")
    same(table.concat(data, ","), "0,2,3")
    same(list(table.remove(p, 4), #data), "nil,3")
    table.insert(p, 4, 9)
    same(table.concat(data, ","), "0,2,3,9")
    same(string.format("%5.1f|%s|%q", 1.25, long, "a"), "  1.2|" .. long .. '|"a"')
    same(#string.pack("c600z", "a", long) .. "," .. string.packsize("i4i8"), "1201,12")
    same(list(string.unpack("z", "ab\0c")), "ab,4")
    same(select(2, string.unpack("c500", long, 3)), 503)
    same(tonumber("10") + tonumber("0" .. ("0"):rep(400) .. "5") + tonumber("ff", 16), 270)
    same("10" + 1 .. "," .. -"2" .. "," .. "7" // 2, "11,-2,3")
    same(list(utf8.len("a\u{e9}"), utf8.len("a\x80")), "2,nil,2")
    same(utf8.len(long, 2, 3) .. "," .. utf8.len(long), "2,600")
    same(list(utf8.codepoint("a\u{e9}", 1, -1)) .. ";" .. list(utf8.codepoint(long)), "97,233;97")
    same(list(utf8.offset("a\u{e9}b", 3), utf8.offset("a\u{e9}b", -1), utf8.offset("ab", 9)), "4,4,nil")
    same(list(utf8.offset(long, 600), utf8.offset(long, 0, 5), utf8.offset(long, -2)), "600,5,599")
    local out = ""
    for at, code in utf8.codes("a\u{e9}b") do out = out .. at .. ":" .. code .. " " end
    same(out, "1:97 2:233 4:98 ")
    local n = 0
    for _ in utf8.codes(long) do n = n + 1 end
    same(n, 600)
    same(load("return 1, ...", "x", "t", {})(2), 1)
    "##;

/// The wrapped functions give what Lua's own give: each line is a call and its answer.
#[test]
fn the_wrapped_functions_answer_as_lua_does() {
    assert_eq!(failure(&tick("", ANSWERS), LuaLimits::default()), "");
    for (call, message) in [
        ("table.insert({}, 3, 1)", "position out of bounds"),
        ("table.insert({})", "wrong number of arguments to 'insert'"),
        (
            "table.insert(setmetatable({}, {}), 0, 1)",
            "position out of bounds",
        ),
        (
            "table.insert(setmetatable({}, {}), 3, 1)",
            "position out of bounds",
        ),
        (
            "table.insert(setmetatable({}, {}))",
            "wrong number of arguments to 'insert'",
        ),
        ("table.remove({}, 3)", "position out of bounds"),
        (
            "table.remove(setmetatable({}, {}), 3)",
            "position out of bounds",
        ),
        (
            "table.concat({ 1, {} })",
            "invalid value (table) at index 2",
        ),
        ("utf8.codes(nil)", "string expected"),
        ("table.unpack({}, 1, 2000000)", "too many results to unpack"),
    ] {
        let failed = failure(&tick("", call), limits(3_000_000, 16 << 20));
        assert!(failed.contains(message), "{call}: {failed}");
        assert!(failed.contains("test.lua:4: "), "{call}: {failed}");
    }
}

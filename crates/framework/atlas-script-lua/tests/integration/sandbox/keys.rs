//! What a key and a metatable make Lua do inside one instruction is paid or refused
//! (L-script-lua-21 and 22). A test counts the turns a call made, never the time it took.

use atlas_script_lua::LuaLimits;

use super::steps::{assert_paid, turns, BUDGET};
use super::work::{failure, tick};

/// What a call with `before` and `body` failed with, under the default limits.
fn failed(before: &str, body: &str) -> String {
    failure(&tick(before, body), LuaLimits::default())
}

/// Asserts that `script` fails with a refusal that says `says`.
fn assert_refused(before: &str, body: &str, says: &str) {
    let failed = failed(before, body);
    assert!(failed.contains(says), "{before}\n{body}: {failed}");
    assert!(!failed.contains("ATL-LUA-0005"), "{body}: {failed}");
}

#[test]
fn a_table_that_calls_itself_ends() {
    let failed = failed("", "local t = {} setmetatable(t, { __call = t }) t()");
    assert!(failed.contains("__call"), "{failed}");
    assert!(failed.contains("test.lua:4: "), "{failed}");
}

#[test]
fn a_call_metamethod_must_be_a_function() {
    let says = "__call must be a function";
    for body in [
        "setmetatable({}, { __call = {} })",
        "setmetatable({}, { __call = 'text' })",
        "setmetatable({}, { __call = setmetatable({}, { __call = function() end }) })",
        "setmetatable({}, { ['__' .. 'call'] = {} })",
        "getmetatable('').__call = 'text'",
    ] {
        assert_refused("", body, says);
    }
}

/// Each writes `KEY` of the metatable `mt` once it is in use; `v` is the value.
const LATER: &[&str] = &[
    "mt.KEY = v",
    "mt['KEY'] = v",
    "local k = 'KEY' mt[k] = v",
    "local k = '__' .. ('KEY'):sub(3) mt[k] = v",
    "rawset(mt, 'KEY', v)",
    "local a a, mt.KEY = 1, v",
    "local a, k = 1, 'KEY' mt[k], a = v, 2",
    "local of = { mt = mt } of.mt.KEY = v",
    "setmetatable({}, { __newindex = mt }).KEY = v",
    "load('local mt, v = ... mt.KEY = v')(mt, v)",
    "local _ENV = mt KEY = v",
];

#[test]
fn a_metamethod_written_later_is_checked_too() {
    for write in LATER {
        let call = format!(
            "local mt = {{}} local t = setmetatable({{}}, mt) local v = t {} t()",
            write.replace("KEY", "__call")
        );
        assert_refused("", &call, "__call must be a function");
        let index = format!(
            "local v = {{}} for i = 1, 200 do local mt = {{}} local t = setmetatable({{}}, mt) \
             {} v = t end",
            write.replace("KEY", "__index")
        );
        assert_refused("", &index, "__index");
    }
}

/// The collector looks through every table with weak keys and strong values again for each key it
/// finds alive: 40 000 of them, each with the key of another, took 38 s in one call.
#[test]
fn weak_keys_need_weak_values() {
    let says = "__mode must be 'v' or 'kv'";
    for body in [
        "setmetatable({}, { __mode = 'k' })",
        "setmetatable({}, { __mode = string.rep('v', 1000) })",
        "setmetatable({}, { __mode = 1 })",
    ] {
        assert_refused("", body, says);
    }
    for write in LATER {
        let write = write.replace("KEY", "__mode");
        let body = format!("local mt, v = {{}}, 'k' setmetatable({{}}, mt) {write}");
        assert_refused("", &body, says);
    }
    let body = "for _, mode in ipairs({ 'v', 'kv', 'vk' }) do
            setmetatable({}, { __mode = mode })
        end
        local of = { __mode = 'k' }";
    assert_eq!(failed("", body), "");
}

#[test]
fn a_deep_index_chain_is_refused_or_paid() {
    // From the end, from the start, through one table that is its own metatable, and hidden.
    for chain in [
        "for i = 1, 1900 do t = setmetatable({}, { __index = t }) end",
        "local at = t for i = 1, 1900 do
            local below = {} setmetatable(at, { __index = below }) at = below end",
        "for i = 1, 1900 do local c = {} c.__index = t t = setmetatable({}, c) end",
        "local at = t for i = 1, 1900 do
            local below = { __index = 1 } below.__index = below
            setmetatable(at, { __index = below }) at = below end",
        "for i = 1, 1900 do t = setmetatable({}, { __index = t, __metatable = false }) end",
        // One metatable of a table that nothing leads to, and then of one at the end of a chain.
        "local below = {}
        for i = 1, 10 do below = setmetatable({}, { __index = below }) end
        local shared = { __index = below } setmetatable({}, shared)
        local at = t for i = 1, 10 do
            local next = {} setmetatable(at, { __index = next }) at = next end
        setmetatable(at, shared)",
        "local at = getmetatable('') for i = 1, 1900 do
            local below = {} at.__index = below at = {} setmetatable(below, at) end",
    ] {
        assert_refused("t = {}", chain, "__index");
        // What was refused once is refused again.
        let again = format!("tries = 0 function build() {chain} end");
        let system = format!("t = {{}} {again}");
        assert_refused(&system, "build()", "__index");
    }
    // A write goes down a chain of `__newindex`, and pays for each table on its way.
    let before = "z = {} t = z
        for i = 1, 1900 do t = setmetatable({}, { __newindex = t }) end";
    assert_paid(
        before,
        &["t.a = turns", "t[turns] = 1", "table.insert(t, 1)"],
        1900,
    );
    let late = "local mt = {} setmetatable({}, mt) mt.__newindex = {}";
    assert_refused("", late, "__newindex");
}

#[test]
fn a_long_text_key_pays_by_its_length() {
    let before = "local half = string.rep('a', 1 << 17)
        local a, b = half .. half, half .. half
        local t, of = { [a] = 1 }, { a = 1 }";
    let bodies = [
        "local x = t[b]",
        "local x = (t)[b]",
        "local x = { [b] = 1 }",
        "local x = t[b] == nil",
        "local x = rawget(t, b)",
        "t[b] = 2",
        "t[b], of.a = 2, 3",
        "rawset(t, b, 2)",
        "of[b] = nil",
        "local x = next(t, b)",
        "local x = ('' .. b):gsub('^a*$', t)",
    ];
    assert_paid(before, &bodies, (1 << 18) / 16);
}

/// A table with as many keys as it has room for, then turns that take one out and put another in.
#[test]
fn swapping_keys_in_a_full_table_pays() {
    let text = "t = {} for i = 1, 4096 do t['k' .. i] = i end i = 0";
    let far = "t = {} for i = 1, 4096 do t[i * 3] = i end i = 0";
    let names = "t = {} for i = 1, 4095 do t['k' .. i] = i end t.a = 1";
    let list = "t = {} for i = 1, 4096 do t[i] = i end t[-1] = 1 t[-2] = 1 i = 0";
    // `tick` is one more.
    let globals = "do local n = 0 for _ in pairs(_G) do n = n + 1 end
        for i = n + 1, 4094 do _G['k' .. i] = i end ga = 1 end";
    for (before, body) in [
        (text, "i = i + 1 t['k' .. i] = nil t['k' .. i + 4096] = 1"),
        (far, "i = i + 1 t[i * 3] = nil t[(i + 4096) * 3] = 1"),
        (
            far,
            "i = i + 1 rawset(t, i * 3, nil) rawset(t, (i + 4096) * 3, 1)",
        ),
        (
            far,
            "i = i + 1 local j = i t[i * 3], t[(j + 4096) * 3] = nil, 1",
        ),
        (
            names,
            "t.a = nil t.b = 1 t.b = nil t.c = 1 t.c = nil t.a = 1",
        ),
        (
            names,
            "t.a = nil function t.b() end t.b = nil function t:c() end t.c = nil t.a = 1",
        ),
        (
            globals,
            "ga = nil gb = 1 gb = nil gc = 1 gc = nil function ga() end",
        ),
        // The hash part is small here, but Lua counts the whole list each time.
        (list, "i = i - 1 t[i] = nil t[i - 2] = 1"),
        // The same, while the list itself goes from one key more to one less.
        (
            list,
            "i = i - 1 t[i] = nil t[i - 2] = 1 table.insert(t, #t, 1) table.remove(t)",
        ),
    ] {
        assert_paid(before, &[body], 1024);
    }
}

#[test]
fn ordinary_changes_of_a_table_stay_cheap() {
    for (before, body, least) in [
        // As the full table, with room: what a table costs over its life, not at each change.
        (
            "t = {} for i = 1, 3000 do t[i * 3] = i end i = 0",
            "i = i + 1 t[i * 3] = nil t[(i + 3000) * 3] = 1",
            10_000.0,
        ),
        // A queue (nearly as many keys as places: Lua builds it again for every 13), a stack and
        // a list cleared and filled again.
        (
            "t = {} for i = 1, 500 do t[i] = i end i = 0",
            "i = i + 1 t[i] = nil t[i + 500] = 1",
            5_000.0,
        ),
        (
            "t = {} for i = 1, 5000 do t[i] = i end",
            "t[#t] = nil t[#t + 1] = 1",
            20_000.0,
        ),
        (
            "t = {} for i = 1, 5000 do t[i] = i end",
            "table.remove(t) table.insert(t, 1)",
            20_000.0,
        ),
        (
            "t = {}",
            "for i = 1, 5000 do t[i] = i end for i = 1, 5000 do t[i] = nil end",
            5.0,
        ),
        // One of the fields of an object.
        ("t = { x = 1, y = 2 }", "t.on = nil t.on = turns", 10_000.0),
        ("", "on = nil on = turns", 1_000.0),
    ] {
        let made = turns(before, body, BUDGET);
        assert!(made >= least, "{body}: {made} turns, at least {least}");
    }
}

#[test]
fn normal_classes_and_callable_tables_work() {
    let body = "
        local function same(got, want)
            if got ~= want then error('got ' .. tostring(got) .. ' want ' .. want, 2) end
        end
        local Base = {} Base.__index = Base
        function Base.new(class, x) return setmetatable({ x = x }, class) end
        function Base:get() return self.x end
        function Base:add(n, ...) self.x = self.x + n + select('#', ...) return self end
        local Derived = setmetatable({}, { __index = Base, __call = Base.new })
        Derived.__index = Derived
        function Derived:get() return Base.get(self) * 2 end
        for i = 1, 100 do same(Derived(i):add(1, nil, nil):get(), (i + 3) * 2) end
        Derived.__add = function(a, b) return Derived(a.x + b.x) end
        Derived.__call = function(self, n) return self.x + n end
        same((Derived(1) + Derived(2)):get(), 6)
        same(Derived(1)(5), 6)
        local seen = {}
        local logged = setmetatable({}, { __newindex = function(t, k, v)
            seen[#seen + 1] = k rawset(t, k, v) end })
        logged.a, logged[2] = 1, 2 logged.a = 3
        same(#seen .. logged.a .. logged[2], '232')
        local store = {} local front = setmetatable({}, { __newindex = store, __index = store })
        front.a = 1 front['b'] = 2 front.a = nil front.c, front.d = 3
        same(tostring(rawget(front, 'b')) .. tostring(store.a) .. store.b .. store.c, 'nilnil23')
        local a = { 1, 2, 3 }
        a[1], a[3] = a[3], a[1] same(table.concat(a), '321')
        local i = 1 i, a[i] = i + 1, 20 same(i .. a[1] .. a[2], '2202')
        a[1], a[1] = 5, 6 same(a[1], 5)
        local x, y = {}, nil x.a, y, x.b = (function() return 1, 2, 3, 4 end)()
        same(x.a .. y .. x.b, '123')
        x.a, x.b = 7 same(tostring(x.a) .. tostring(x.b), '7nil')
        name, x.c = 'n', 'c' same(name .. x.c, 'nc')
        x[1.0] = 'one' same(x[1], 'one')
        local nested = { of = { list = {} } }
        nested.of.list[#nested.of.list + 1] = 'v' same(nested.of.list[1], 'v')
        ;(function() x.f = 1 end)()
        same(x.f, 1)
        do local _ENV = { same = same } z = 4 same(_ENV.z, 4) function g() return z end same(g(), 4) end
        rawset(x, 'r', 8) same(rawset(x, 's', 9) == x and x.r + x.s, 17)";
    assert_eq!(failed("", body), "");
}

#[test]
fn a_write_to_what_is_no_table_names_it() {
    for (body, says) in [
        (
            "local t t.x = 1",
            "attempt to index a nil value (local 't')",
        ),
        ("t.x = 1", "attempt to index a nil value (global 't')"),
        (
            "local t = {} t.of.x = 1",
            "attempt to index a nil value (field 'of')",
        ),
        (
            "local t, i = {}, 1 t[i].x = 1",
            "attempt to index a nil value (field '?')",
        ),
        (
            "local t (function() t[1] = 1 end)()",
            "attempt to index a nil value (upvalue 't')",
        ),
        ("local t = 5 t.x = 1", "attempt to index a number value"),
        ("local t = {} t[nil] = 1", "index is nil"),
        ("local t = {} t[0 / 0] = 1", "index is NaN"),
    ] {
        let failed = failed("", body);
        assert!(failed.contains(says), "{body}: {failed}");
        assert!(failed.contains("test.lua:4: "), "{body}: {failed}");
    }
}

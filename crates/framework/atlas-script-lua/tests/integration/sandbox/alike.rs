//! The same script gives the same in every state of Lua (L-script-lua-28): each state has its own
//! seed and its objects their own addresses, and nothing that a script sees may follow them. Lists
//! with holes, the order of keys, weak tables, the turn where a budget or the memory ends, and
//! when garbage is collected are compared over many states that live at once.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use atlas_script_lua::{LuaLimits, LuaSystem};
use mlua::{Lua, LuaOptions, StdLib};

use super::work::{failure, tick};
use crate::common::{load_with, probe_world, run_text, Probe};

const STATES: usize = 256;

/// What a script sees, each in a loop that only its budget or its memory ends. `see` adds a value
/// to what is compared; `t` is a new table, `turns` the turn.
const SCRIPTS: &[(&str, &str)] = &[
    (
        "the length of a list with holes, with numbers beside it",
        "for i = 1, 400 do t[i * 977] = i t[i] = i end
        for i = 1, 900 do
            t[i * 977] = nil t[(i + 400) * 977] = i
            t[i % 400 + 1] = nil if i % 7 == 0 then t[i % 300 + 1] = i end
            see(#t)
        end",
    ),
    (
        "the length of a list with holes, with texts beside it",
        "for i = 1, 300 do t['k' .. i] = i t[i] = i end
        for i = 1, 900 do
            t['k' .. i] = nil t['k' .. i % 350] = i t[i % 300 + 1] = nil t[i % 200 + 5] = i
            see(#t)
        end",
    ),
    (
        "insert, remove and unpack",
        "for i = 1, 200 do t['k' .. i] = i table.insert(t, i) end
        for i = 1, 300 do
            t['k' .. i] = nil t['n' .. i % 90] = i t[i % 200 + 1] = nil
            table.insert(t, i)
            if i % 3 == 0 then see(table.remove(t)) end
            if i % 20 == 0 then see(select('#', table.unpack(t))) end
        end",
    ),
    (
        "pairs and next while keys go",
        "for i = 1, 200 do t[i * 0.37] = i t[-i] = 'v' .. i t[i << 40] = i t['n' .. i] = i end
        for k, v in pairs(t) do
            see(k) see(v) t[k] = nil if type(k) == 'string' then t['m' .. k] = v end
        end
        local k = next(t) for i = 1, 4 do see(k) k = next(t, k) end",
    ),
    (
        "a list as one text",
        "for i = 1, 200 do t[#t + 1] = 'a' .. i t['k' .. i] = {} end
        for i = 1, 200 do t['k' .. i] = nil t['j' .. i] = i end
        see(#table.concat(t, ',')) see(table.concat(t, ',', 190))",
    ),
    (
        "tables and functions as keys",
        "local keep, first = {}, tostring(t)
        for i = 1, 200 do
            local f = function() return i end
            keep[i] = i % 2 == 0 and f or { i }
            t[keep[i]] = i t[{}] = i t[i] = i
        end
        for i = 1, 200 do
            if i % 3 == 0 then t[keep[i]] = nil t[{}] = i end
            t[i * 7 % 200 + 1] = nil
            see(t[keep[i]]) see(#t)
        end
        see(tostring(keep[1])) see(tostring(keep[2])) see(string.format('%s', first))",
    ),
    (
        "what a weak table still holds",
        "setmetatable(t, { __mode = 'v' })
        for i = 1, 400 do t[i] = { i } t['k' .. i] = { i } end
        local n = 0 for _ in pairs(t) do n = n + 1 end see(n)",
    ),
    (
        "the moment when garbage is collected",
        "setmetatable(t, { __mode = 'v' })
        for i = 1, 9000 do
            if t.one == nil then see(i) t.one = {} end
            local garbage = text .. i
        end",
    ),
    (
        "keys that come and go for ever",
        "for i = 1, 600 do
            t[i * 977] = i t['k' .. i] = {} t[(i - 90) * 977] = nil t['k' .. i - 70] = nil
        end
        for k in pairs(t) do see(k) end",
    ),
    (
        "the memory in use, until it ends",
        "kept = kept or {} kept[turns] = t
        for i = 1, 20 do t['k' .. turns * i] = { i } t[{}] = text .. turns * i end
        t.big = text:rep(150) .. turns
        for i = 1, 10 do t['k' .. turns * i] = nil end",
    ),
    (
        "long texts that are garbage at once",
        "local text = '' for i = 1, 200 do text = text .. 'more ' .. i t[text] = {} end see(#text)",
    ),
];

/// What each script of [`SCRIPTS`] gives in `system`: the failure that ends it, the values it saw
/// and the turn it ended in.
fn answers(system: &mut LuaSystem) -> Vec<(String, u64, u64)> {
    let (mut world, entity) = probe_world();
    let mut one = |_| {
        let failed = run_text(system, &mut world).join("\n");
        assert_eq!(run_text(system, &mut world).join("\n"), "");
        let probe = world.get::<Probe>(entity).unwrap();
        (failed, probe.a.to_bits(), probe.b.to_bits())
    };
    SCRIPTS.iter().map(&mut one).collect()
}

#[test]
fn every_state_gives_the_same_answer() {
    let limits = LuaLimits {
        instructions: 300_000,
        memory: 5 << 19,
    };
    let mut bodies = String::new();
    for (_, body) in SCRIPTS {
        let _ = write!(bodies, "function(t)\n{body}\nend,\n");
    }
    // A tick runs a script to its end, and the next one shows what it saw.
    let text = format!(
        "access = {{ writes = {{ 'Probe' }} }}
        turns, sum, at, over, world, text = 0, 0, 0, false, {{}}, ('x'):rep(300)
        for i = 1, 30 do world['thing' .. i] = {{ table.unpack({{}}, 1, i * 1637 % 4000) }} end
        local function see(v)
            v = tostring(v)
            for i = 1, #v do sum = (sum * 31 + v:byte(i)) % 1000000007 end
        end
        local scripts = {{ {bodies} }}
        function tick(e)
            over = not over
            if not over then kept = nil e.Probe.a, e.Probe.b = sum, turns return end
            turns, sum, at = 0, 0, at + 1
            while true do turns = turns + 1 scripts[at]({{}}) end
        end"
    );
    // All are alive at once, so no two have the same seed and addresses.
    let mut systems: Vec<_> = (0..STATES)
        .map(|_| load_with(&text, limits).unwrap())
        .collect();
    let seen: Vec<_> = std::thread::scope(|scope| {
        let parts = systems.chunks_mut(STATES / 4);
        let run =
            parts.map(|part| scope.spawn(move || part.iter_mut().map(answers).collect::<Vec<_>>()));
        let run: Vec<_> = run.collect();
        run.into_iter()
            .flat_map(|part| part.join().unwrap())
            .collect()
    });
    let mut wrong = Vec::new();
    for (at, (name, _)) in SCRIPTS.iter().enumerate() {
        let first = &seen[0][at];
        let end = if name.contains("memory") {
            "0006"
        } else {
            "0005"
        };
        assert!(
            first.0.contains(&format!("ATL-LUA-{end}")),
            "{name}: {first:?}"
        );
        let other = seen.iter().filter(|s| s[at] != *first).count();
        if other > 0 {
            wrong.push(format!("{name}: {other} of {STATES}"));
        }
    }
    assert!(wrong.is_empty(), "states differ:\n{}", wrong.join("\n"));
}

/// The turns in which garbage is collected beside a few tables of many sizes, which the collector
/// meets in the order of their keys, and the bytes in use then, in Lua itself.
const COLLECTED: &str = "local out, world, weak = {}, {}, setmetatable({}, { __mode = 'v' })
    for i = 1, 60 do
        local key = i % 3 == 0 and {} or i % 3 == 1 and 'thing' .. i or i * -977
        world[key] = { table.unpack({}, 1, i * 1637 % 4000) }
    end
    for i = 1, 60000 do
        local a = {}
        if weak[1] == nil then
            out[#out + 1] = string.format('%d: %d', i, collectgarbage('count') * 1024)
            weak[1] = {}
        end
    end
    return table.concat(out, ', ')";

#[test]
fn every_state_collects_its_garbage_at_the_same_time() {
    let library = StdLib::TABLE | StdLib::STRING;
    let states: Vec<Lua> = (0..STATES)
        .map(|_| Lua::new_with(library, LuaOptions::default()).unwrap())
        .collect();
    let seen = states.iter().map(|lua| {
        let chunk = lua.load(COLLECTED).set_name("=collected");
        chunk.eval::<String>().unwrap()
    });
    let seen: BTreeSet<String> = seen.collect();
    assert_eq!(seen.len(), 1, "ways that {STATES} states collected garbage");
    // The same in each build and on each machine; another version of Lua or `mlua` changes it.
    let turns = "1: 1963435, 20182: 1874808, 49737: 1874863";
    assert_eq!(seen.first().unwrap(), turns);
}

/// A new object may get the address of a key that is gone and was collected, and with it the list
/// where that one lay. `next` then found the first and came back to it, for ever.
#[test]
fn going_through_a_table_ends_when_an_address_comes_again() {
    let text = "for i = 1, 300 do
            local t = {}
            for j = 1, 100 do t[{}] = 1 end
            for k in next, t do t[k] = nil end
            collectgarbage()
            for j = 1, 28 do t[{}] = 2 end
            local n = 0
            for _ in next, t do
                n = n + 1 if n > 28 then error('key ' .. n .. ' of 28') end
            end
        end";
    Lua::new().load(text).exec().unwrap();
}

/// The same where the host goes through the keys (`tally`), which no budget stops: the collector
/// takes the values of a weak table, and new keys come before one is taken out.
#[test]
fn a_weak_table_whose_object_keys_come_and_go_ends() {
    let body = "local text = ('x'):rep(2000)
        for i = 1, 100 do
            local t, live = setmetatable({}, { __mode = 'v' }), {}
            for j = 1, 200 do t[{}] = {} end
            for j = 1, 400 do local garbage = text .. j end
            for j = 1, 50 do t[{}] = live end
            t.x = 1 t.x = nil t.y = 1
        end";
    let limits = LuaLimits::default();
    assert_eq!(failure(&tick("", body), limits), "");
}

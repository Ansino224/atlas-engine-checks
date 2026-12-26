//! Where a key lies in a table is no way to work for nothing (L-script-lua-25 and 26): the search
//! for one looks at a few places whatever the keys are, to go through a table pays for its places
//! too that are empty, and nothing of it can be seen in what a script gives. The places are
//! asked of our copy of Lua (`tablework`), never of a clock.

use std::fmt::Write as _;
use std::sync::mpsc;
use std::time::Duration;

use atlas_script_lua::LuaLimits;
use mlua::{Function, Lua, Value};
use proptest::prelude::*;

use super::steps::{assert_paid, turns, BUDGET};
use super::work::{failure, tick};
use crate::common::{load, load_with, probe_world, run, run_text, Probe};

/// The most places that a search may look at: a read costs two steps or more, and a step pays
/// for 16. With places given by chance, one in 10^14 tables has more for a key.
const FEW: i64 = 16;

/// Runs `fill` over `t`, which returns keys that it does not leave in it, in Lua itself; the most
/// places that the search for one of them, or for a key of the table, looks at.
fn longest(lua: &Lua, fill: &str) -> i64 {
    let text = format!(
        "local t, most = {{}}, 0
        local function look(k) local _, n = tablework(t, k) if n > most then most = n end end
        for _, k in ipairs((function() {fill} end)() or {{}}) do look(k) end
        for k in next, t do look(k) end
        return most"
    );
    lua.load(text).eval().unwrap()
}

fn assert_short(name: &str, fill: &str) {
    let most = longest(&Lua::new(), fill);
    assert!(most <= FEW, "{name}: {most} places for one key");
}

#[test]
fn our_copy_of_lua_is_the_one_in_use() {
    let ours: Value = Lua::new().globals().get("tablework").unwrap();
    assert!(ours.is_function(), "Cargo.toml no longer patches `lua-src`");
    let text = tick("", "if tablework ~= nil then error('a script has it') end");
    assert_eq!(failure(&text, LuaLimits::default()), "");
}

#[test]
fn number_keys_that_share_a_place_pay_or_are_refused() {
    for (name, key) in [
        ("one remainder at two sizes", "i * 65535 * 32767"),
        ("one remainder", "i * 65535"),
        ("below zero", "-i * 65535"),
        ("high bits only", "i << 40"),
        ("the highest bits", "i << 49"),
        ("high and low bits", "i << 32 | i"),
        ("in order", "-i"),
    ] {
        assert_short(name, &format!("for i = 1, 20000 do t[{key}] = i end"));
        // A script that does it ends well: there is nothing to refuse, and little to pay.
        let before = format!("t = {{}} for i = 1, 20000 do t[{key}] = i end");
        let body = "local n = 0 for i = 1, 20000 do if t[i * 2.0 ^ -60] then n = n + 1 end end
            if n ~= 0 then error('found') end";
        let text = tick(&before, &body.replace("2.0 ^ -60", "0x1p-60"));
        assert_eq!(failure(&text, LuaLimits::default()), "", "{name}");
    }
}

#[test]
fn float_keys_a_step_apart_end() {
    for key in [
        "1 + i * 0x1p-52",
        "-1 - i * 0x1p-52",
        "i * 0x1p-1074",
        "1e300 + i * 0x1p944",
        "i + 0.5",
        "i * 65535 + 0.5",
    ] {
        assert_short(key, &format!("for i = 1, 20000 do t[{key}] = i end"));
        let before = format!("t = {{}} for i = 1, 20000 do t[{key}] = i end");
        assert_eq!(
            failure(&tick(&before, ""), LuaLimits::default()),
            "",
            "{key}"
        );
    }
}

#[test]
fn a_packed_grid_key_still_works_and_stays_cheap() {
    let fill = "for x = 0, 255 do for y = 0, 255 do t[x * 65536 + y] = x + y end end";
    assert_short("a grid", fill);
    assert_short(
        "a grid of three sides",
        "for x = 0, 39 do for y = 0, 39 do for z = 0, 39 do
            t[x << 32 | y << 16 | z] = 1 end end end",
    );
    // Written and read in one call, with no step more than before these keys were looked at.
    let body = format!(
        "local t = {{}} {fill} local sum = 0
        for x = 0, 255 do for y = 0, 255 do sum = sum + t[x * 65536 + y] end end
        if sum ~= 65536 * 255 then error('the sum is ' .. sum) end"
    );
    let limits = LuaLimits {
        instructions: 840_000,
        ..LuaLimits::default()
    };
    assert_eq!(failure(&tick("", &body), limits), "");
}

#[test]
fn a_missing_key_in_a_crowded_table_ends() {
    let missing = "local missing = {}
        for i = 1, 3000 do missing[i] = (i + 70000) * 65535 * 32767 end
        for i = 1, 1000 do missing[#missing + 1] = i * 0x1p-52 end return missing";
    let fill = "for i = 1, 20000 do t[i * 65535 * 32767] = i end";
    assert_short("full", &format!("{fill} {missing}"));
    // A key that is gone leaves its place in the list it was in. Put to new use, such places
    // would join the lists of keys that share nothing.
    let gone = "for i = 1, 20000 do
            t[i * 65535 * 32767] = nil
            t[i * 32767 + 7] = i
            t[i * 32767 + 7] = nil
            t[32767 * 32768 + i] = i
        end";
    assert_short(
        "keys that came and went",
        &format!("{fill} {gone} {missing}"),
    );
}

/// Keys that a plain remainder puts together, one way or another.
fn alike() -> impl Strategy<Value = String> {
    let size = 3_u32..17;
    (0_i64..1 << 40, size, 1_i64..200, 0_u32..5).prop_map(|(from, size, by, kind)| match kind {
        0 => format!("{from} + i * {by} * ((1 << {size}) - 1)"),
        1 => format!("{from} + (i << {})", size + 30),
        2 => format!("{from} - i * {by}"),
        3 => format!("{by} + i * 0x1p-45"),
        _ => format!("(i % {by}) * (1 << {size}) + i // {by}"),
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn no_set_of_number_keys_is_read_longer_than_what_is_paid(
        parts in prop::collection::vec((alike(), 1_u32..1500, 1_u32..5), 1..5),
    ) {
        let mut fill = String::new();
        for (key, count, kept) in &parts {
            let _ = write!(
                fill,
                "for i = 1, {count} do t[{key}] = i end
                for i = 1, {count} do if i % {kept} ~= 0 then t[{key}] = nil end end\n"
            );
        }
        fill += "local missing = {}\n";
        for (key, count, _) in &parts {
            let _ = write!(
                fill,
                "for i = {count} + 1, 2 * {count} do
                    local k = {key} if t[k] == nil then missing[#missing + 1] = k end end\n"
            );
        }
        let most = longest(&Lua::new(), &format!("{fill} return missing"));
        prop_assert!(most <= FEW, "{most} places for one key");
    }
}

/// What a state made with another value for the places of its keys gives: `body` adds to `out`.
const SEEN: &[&str] = &[
    // Which end `#` finds in a list with holes follows the size of the table, and so when it was
    // built again.
    "for i = 1, 400 do t[i * 977] = i t[i] = i end
    for i = 1, 900 do
        t[i * 977] = nil t[(i + 400) * 977] = i
        t[i % 400 + 1] = nil if i % 7 == 0 then t[i % 300 + 1] = i end
        out[#out + 1] = #t
    end",
    "for i = 1, 300 do t['k' .. i] = i t[i] = i end
    for i = 1, 900 do
        t['k' .. i] = nil t['k' .. i + 300] = i t[i % 300 + 1] = nil t[i % 200 + 5] = i
        out[#out + 1] = #t
    end",
    "for i = 1, 500 do t[i * 0.37] = i t[-i] = 'v' .. i t[i << 40] = i t['n' .. i] = i end
    for i = 1, 500, 3 do t[i * 0.37] = nil t[i << 40] = nil end
    for k, v in pairs(t) do out[#out + 1] = tostring(k) .. '=' .. tostring(v) end
    local k = next(t) for i = 1, 4 do k = next(t, k) out[#out + 1] = k end",
];

#[test]
fn nothing_shows_where_a_state_puts_its_keys() {
    // All are alive at once, so no two have the same value.
    let states: Vec<Lua> = (0..8).map(|_| Lua::new()).collect();
    let orders = states.iter().map(|lua| {
        let text = "local t, out = {}, {} for i = 1, 40 do t[-i] = i end
            for k in next, t do out[#out + 1] = k end return table.concat(out, ' ')";
        lua.load(text).eval::<String>().unwrap()
    });
    let mut orders: Vec<String> = orders.collect();
    orders.sort();
    orders.dedup();
    assert!(orders.len() > 1, "the states put number keys at one place");

    for body in SEEN {
        let text = format!(
            "access = {{ writes = {{ 'Probe' }} }}
            local function made()
                local t, out = {{}}, {{}}
                {body}
                local sum = 0
                for _, v in ipairs(out) do
                    v = tostring(v)
                    for i = 1, #v do sum = (sum * 31 + v:byte(i)) % 1000000007 end
                end
                return sum
            end
            turns, sum = 0, made()
            function tick(e)
                if turns > 0 then e.Probe.a, e.Probe.b = sum, turns return end
                local t, out, i = {{}}, {{}}, 0
                while true do
                    turns = turns + 1 i = i + 1
                    t[i * 977] = i t['k' .. i] = {{}} t[(i - 90) * 977] = nil t['k' .. i - 70] = nil
                    if i % 200 == 0 then for k in pairs(t) do i = i + 1 end t = {{}} end
                end
            end"
        );
        let limits = LuaLimits {
            instructions: 2_000_000,
            memory: 64 << 20,
        };
        let mut systems: Vec<_> = (0..8).map(|_| load_with(&text, limits).unwrap()).collect();
        let seen = systems.iter_mut().map(|system| {
            let (mut world, entity) = probe_world();
            let failed = run_text(system, &mut world).join("\n");
            assert!(failed.contains("ATL-LUA-0005"), "{failed}");
            assert!(run(system, &mut world).is_empty());
            let probe = world.get::<Probe>(entity).unwrap();
            (probe.a.to_bits(), probe.b.to_bits())
        });
        let seen: Vec<_> = seen.collect();
        assert!(seen.iter().all(|s| *s == seen[0]), "{body}: {seen:?}");
    }
}

#[test]
fn going_through_the_empty_places_of_a_table_pays() {
    let emptied = "t = {} for i = 1, 60000 do t[i] = 1 end for i = 1, 60000 do t[i] = nil end";
    let others = "t = {} for i = 1, 40000 do t[-i] = 1 end for i = 1, 40000 do t[-i] = nil end";
    let never = "t = { table.unpack({}, 1, 65536) }";
    let bodies = [
        "pairs(t)",
        "next(t)",
        "for _ in pairs(t) do end",
        "local x = next(t) == nil",
    ];
    for before in [emptied, others, never] {
        assert_paid(before, &bodies, 60_000 / 16);
    }
}

#[test]
fn an_emptied_table_is_as_cheap_to_use_as_any() {
    let emptied = "t = {} for i = 1, 40000 do t[-i] = 1 end for i = 1, 40000 do t[-i] = nil end";
    let change = "t.a = nil t.a = turns";
    let made = turns(&format!("{emptied} t.a = 1"), change, BUDGET);
    assert!(made >= 20_000.0, "{made}");
    // The next one finds the empty places counted once; the rest is as for a new table.
    let lua = Lua::new();
    let places: Function = lua.globals().get("tablework").unwrap();
    let table = lua.create_table().unwrap();
    assert_eq!(places.call::<i64>(&table).unwrap(), 0);
    for i in 1..=5 {
        table.raw_set(-i, i).unwrap();
    }
    assert_eq!(places.call::<i64>(&table).unwrap(), 8);
    let mut system = load("access = {}\nfunction tick(e) for k in pairs({ 1, 2 }) do end end");
    assert!(run(&mut system, &mut probe_world().0).is_empty());
}

/// What `work` gives, or a failure when it does not end: `next` that goes back for ever is a loop
/// in C, which no hook and no budget sees. The thread that goes on ends with the program.
fn in_time<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    let (done, wait) = mpsc::channel();
    std::thread::spawn(move || done.send(work()));
    let given = wait.recv_timeout(Duration::from_mins(1));
    assert!(given.is_ok(), "going through a table does not end");
    given.unwrap()
}

/// Keys of `t` that left it, were collected and came back: 33 need 64 places, so 31 come back
/// before the table is built again. The names stay, as those written in a script do. Such a key
/// may have two places, and `next` must go on from the later one. In which order they lie follows
/// the seed of the state, so each test asks several states.
const CAME_BACK: &str = "
    local name = {} for i = 1, 33 do name[i] = 'k' .. i end
    for i = 1, 33 do t[name[i]] = i end
    for i = 1, 33 do t[name[i]] = nil end
    collectgarbage()
    for i = 1, 31 do t[name[i]] = i end";

#[test]
fn a_key_that_came_back_is_gone_through_once() {
    let text = format!(
        "local t, n = {{}}, 0 {CAME_BACK}
        for _ in next, t do n = n + 1 if n > 31 then break end end
        return n"
    );
    for _ in 0..20 {
        assert_eq!(Lua::new().load(&text).eval::<i64>().unwrap(), 31);
    }
}

#[test]
fn an_error_is_told_when_globals_came_back() {
    // The text of an error names the function by going through the globals, in C.
    let told: Vec<String> = in_time(|| {
        let text = format!("local t = _G {CAME_BACK} local function f() return 1 < 'a' end f()");
        let told = |_| Lua::new().load(&text).exec().unwrap_err().to_string();
        (0..20).map(told).collect()
    });
    for told in told {
        assert!(told.contains("attempt to compare"), "{told}");
    }
}

#[test]
fn pairs_of_a_script_ends_when_keys_came_back() {
    let told = in_time(|| {
        let body = "for i = 1, 33 do t[name[i]] = nil end
            for i = 1, 20 do local s = {} for j = 1, 2000 do s[j] = { j } end end
            for i = 1, 31 do t[name[i]] = i end
            local n = 0 for _ in pairs(t) do n = n + 1 end
            if n ~= 31 then error(n) end";
        let before = "t, name = {}, {} for i = 1, 33 do name[i] = 'k' .. i t[name[i]] = i end";
        (0..20)
            .map(|_| failure(&tick(before, body), LuaLimits::default()))
            .collect::<String>()
    });
    assert_eq!(told, "");
}

/// Does `steps` to a table and goes through it after each; what is wrong, if anything. A step takes
/// a key away, collects, goes through the table taking every other key away, or sets a key.
fn gone_through(steps: &[(u8, u8)]) -> String {
    let mut list = String::new();
    for (what, key) in steps {
        write!(list, "{{{what},{key}}},").unwrap();
    }
    let text = format!(
        "local names, t, held = {{}}, {{}}, {{}}
        for i = 0, 11 do names[i], held[i] = i % 3 == 0 and {{}} or 'k' .. i, false end
        local function walk(clear)
            local n, most, k = 0, 0, next(t)
            for i = 0, 11 do most = most + (held[i] and 1 or 0) end
            while k ~= nil do
                n = n + 1
                if n > most then return 'more than ' .. most end
                if clear and n % 2 == 0 then
                    for i = 0, 11 do if names[i] == k then held[i] = false end end
                    t[k] = nil collectgarbage()
                end
                k = next(t, k)
            end
            if n ~= most then return n .. ' of ' .. most end
        end
        for at, step in ipairs({{ {list} }}) do
            local what, i = step[1], step[2]
            if what == 0 then t[names[i]], held[i] = nil, false
            elseif what == 1 then collectgarbage()
            elseif what > 2 then t[names[i]], held[i] = at, true end
            local wrong = walk(what == 2)
            if wrong then return at .. ': ' .. wrong end
        end
        return ''"
    );
    Lua::new().load(text).eval().unwrap()
}

proptest! {
    // Each case is a state with a seed of its own.
    #[test]
    fn a_table_is_gone_through_once_whatever_left_and_came_back(
        steps in prop::collection::vec((0_u8..7, 0_u8..12), 1..60)
    ) {
        prop_assert_eq!(gone_through(&steps), "");
    }
}

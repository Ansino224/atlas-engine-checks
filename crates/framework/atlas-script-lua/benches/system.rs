//! Lua script system cost (target T-282, LUA-1): one tick of the script of
//! `atlas-script-as/benches/system.rs` over 1 000 entities, and the parts of that cost; the
//! instructions of Lua alone, with and without its count hook; and what one call of a function of
//! the sandbox costs.
//! Run with `cargo bench -p atlas-script-lua --bench system`.

use atlas_ecs::World;
use atlas_reflect::{reflect, TypeRegistry};
use atlas_script::{register_math, ActionState, Bindings, Frame};
use atlas_script_lua::LuaSystem;
use mlua::{Function, HookTriggers, Lua, VmState};

/// Entities the script runs over.
const ENTITIES: usize = 1_000; // fixed: a thousand entities of one script system

fn main() {
    divan::main();
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Mover {
    speed: f64,
    distance: f64,
}
reflect!(Mover {
    speed: f64,
    distance: f64
});

fn at_rest(_: &str) -> ActionState {
    ActionState::default()
}

fn frame() -> Frame<'static> {
    Frame {
        dt: 0.5,
        actions: &at_rest,
        screens: None,
        sounds: None,
        saves: None,
    }
}

/// One tick of a script with this text before its `tick` and this body, over 1 000 entities, or
/// once when `access` names no component.
fn tick(bencher: divan::Bencher<'_, '_>, access: &str, before: &str, body: &str) {
    let mut types = TypeRegistry::new();
    let mut world = World::new();
    let rows = (0..ENTITIES).map(|i| {
        let speed = i as f64;
        let distance = 0.0;
        (Mover { speed, distance },)
    });
    let made = register_math(&mut types)
        .and_then(|()| types.register_component::<Mover>())
        .and_then(|()| world.spawn_batch(rows).map(|_| ()));
    let text = format!("access = {{{access}}}\n{before}\nfunction tick(e)\n{body}\nend\n");
    let bindings = Bindings::from_registry(&types);
    match made.and_then(|()| LuaSystem::load("bench.lua", &text, &bindings)) {
        Ok(mut system) => {
            let failed = system.run(&mut world, &types, &frame());
            if let Some(failure) = failed.first() {
                eprintln!("the bench script fails: {}", failure.error);
            }
            bencher.bench_local(|| system.run(&mut world, &types, &frame()));
        }
        Err(error) => eprintln!("the bench script does not load: {error}"),
    }
}

const MOVER: &str = "writes = { 'Mover' }"; // fixed: the access of the script of T-282

#[divan::bench(sample_count = 40, sample_size = 5)]
fn tick_1000(bencher: divan::Bencher<'_, '_>) {
    let body = "local m = e.Mover m.distance = m.distance + m.speed * dt()";
    tick(bencher, MOVER, "", body);
}

/// The parts of [`tick_1000`], then a loop of 20 turns and one with a comparison in it.
#[divan::bench(sample_count = 40, sample_size = 5, args = [
    "",
    "local a = dt()",
    "local a = e.Mover.speed",
    "e.Mover.distance = 1.0",
    "local x = 0.0 for i = 1, 20 do x = x + i * 0.5 end",
    "local x, y = 0.0, 5.0 for i = 1, 20 do if x < y then x = x + 0.5 end end",
])]
fn parts_1000(bencher: divan::Bencher<'_, '_>, body: &str) {
    tick(bencher, MOVER, "", body);
}

/// 1 000 calls in one tick of what a script calls most, over small values; `local a = i` is the
/// loop alone.
#[divan::bench(sample_count = 40, sample_size = 5, args = [
    "local a = i",
    "local a = i < n",
    "local a = i == n",
    "list[n + 1] = i list[n + 1] = nil",
    "table.insert(list, i) list[#list] = nil",
    "local a = list[n]",
    "local a = list[key(2)]",
    "local a = object[name]",
    "list[2] = i",
    "list[n] = i",
    "object[name] = i",
    "object.x = i",
    "object.x = object.x + 1",
    "count = i",
    "object.x, object.y = i, i",
    "object.y = nil object.y = i",
    "local a = setmetatable({}, class)",
    "local a = text:sub(2, 5)",
    "local a = text:upper()",
    "local a = text:rep(3)",
    "local a = table.unpack(list)",
    "local a = tonumber('12')",
    "for _ in text:gmatch('%a+') do end",
    "local a = table.concat(list)",
    "local a = string.format('%d', i)",
    "local a = text:gsub('a', 'b')",
    "local a = text .. i",
    "local a = math.floor(i)",
    "local a = math.max(i, n)",
    "local a = math.sin(i)",
    "for _, v in ipairs(list) do end",
    "for k, v in pairs(list) do end",
])]
fn calls_1000(bencher: divan::Bencher<'_, '_>, body: &str) {
    let before = "local list, text, n = { 1, 2, 3 }, 'a text', 3
        local object, name, class = { x = 1 }, 'x', { __index = {} }
        local function key(n) return n end";
    let body = format!("for i = 1, 1000 do {body} end");
    tick(bencher, "", before, &body);
}

/// A pass over 65 536 keys: of a grid of 256 by 256 packed in one number, and in order.
#[divan::bench(sample_count = 20, sample_size = 1, args = [
    "local t = {} for x = 0, 255 do for y = 0, 255 do t[x * 65536 + y] = 1 end end",
    "for x = 0, 255 do for y = 0, 255 do grid[x * 65536 + y] = 2 end end",
    "local s = 0 for x = 0, 255 do for y = 0, 255 do s = s + grid[x * 65536 + y] end end",
    "local t = {} for x = 0, 255 do for y = 0, 255 do t[-x * 256 - y] = 1 end end",
    "local s = 0 for x = 0, 255 do for y = 0, 255 do s = s + list[x * 256 + y + 1] end end",
])]
fn keys_65536(bencher: divan::Bencher<'_, '_>, body: &str) {
    let before = "local grid, list = {}, {}
        for x = 0, 255 do for y = 0, 255 do
            grid[x * 65536 + y], list[x * 256 + y + 1] = 1, 1 end end";
    tick(bencher, "", before, body);
}

/// 100 000 turns of a loop in Lua itself, nothing of ours: with the count hook and without.
#[divan::bench(sample_count = 40, sample_size = 5, args = [false, true])]
fn lua_loop_100_000(bencher: divan::Bencher<'_, '_>, hook: bool) {
    let lua = Lua::new();
    let text = "return function() local x = 0.0 for i = 1, 100000 do x = x + i * 0.5 end end";
    let Ok(run) = lua.load(text).eval::<Function>() else {
        return;
    };
    if hook {
        let every = HookTriggers::new().every_nth_instruction(1000);
        let _ = lua.set_hook(every, |_, _| Ok(VmState::Continue));
    }
    bencher.bench_local(|| run.call::<()>(()));
}

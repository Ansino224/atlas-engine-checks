//! A Lua script is a system (ADR 0047, amendment of 2026-11-28): bindings come from reflection,
//! the script declares the components it reads and writes in `access`, host calls give the tick
//! input and the tick length, each call has an instruction budget and the state a memory limit,
//! and a failing entity is reported while the others run.

#![expect(clippy::float_cmp, reason = "the values are exact")]

use crate::common;
mod anim;
mod behaviour;
mod bodies;
mod contacts;
mod game;
mod links;
mod pointer;
mod reload;
mod saves;
mod settings;
mod sound;
mod state;
mod values;

use atlas_ecs::World;
use atlas_script::ActionState;
use atlas_script_lua::{LuaLimits, DEFAULT_INSTRUCTIONS, DEFAULT_MEMORY};
use common::{get, load, load_code, load_with, mover, run, run_text, run_with, Tag};

#[test]
fn lua_system_reads_and_writes_reflected_fields() {
    let mut system = load(
        r#"
access = { reads = { "Tag" }, writes = { "Mover" } }
function tick(e)
    local m = e.Mover
    m.speed = m.speed * 2
    m.offset.y = m.offset.x + e.Tag.level
    m.count = m.count + 1
    m.active = not m.active
end
"#,
    );
    assert_eq!(system.file(), "test.lua");
    assert_eq!(system.reads(), ["Tag"]);
    assert_eq!(system.writes(), ["Mover"]);
    let mut world = World::new();
    let both = world.spawn((mover(1.5, 3.0, 4), Tag { level: 2 })).unwrap();
    let only = world.spawn((mover(1.5, 3.0, 4),)).unwrap();
    assert!(run(&mut system, &mut world).is_empty());
    let m = get(&world, both);
    assert_eq!(m.speed, 3.0);
    assert_eq!(m.offset.y, 5.0);
    assert_eq!(m.count, 5);
    assert!(m.active);
    assert_eq!(
        get(&world, only),
        mover(1.5, 3.0, 4),
        "without Tag: not run"
    );
    assert_eq!(world.get::<Tag>(both).unwrap().level, 2, "read-only");
}

#[test]
fn integral_numbers_write_integer_fields_and_others_are_refused() {
    let mut system = load(
        r#"
access = { writes = { "Mover" } }
function tick(e)
    if e.Mover.speed == 0 then e.Mover.count = 7.0 end
    if e.Mover.speed == 1 then e.Mover.count = 2.5 end
    if e.Mover.speed == 2 then e.Mover.active = 1 end
    if e.Mover.speed == 3 then e.Mover.offset = 4 end
    if e.Mover.speed == 4 then e.Mover.speed = "fast" end
end
"#,
    );
    let mut world = World::new();
    let whole = world.spawn((mover(0.0, 0.0, 1),)).unwrap();
    let half = world.spawn((mover(1.0, 0.0, 1),)).unwrap();
    let flag = world.spawn((mover(2.0, 0.0, 1),)).unwrap();
    let table = world.spawn((mover(3.0, 0.0, 1),)).unwrap();
    let text = world.spawn((mover(4.0, 0.0, 1),)).unwrap();
    let failures = run(&mut system, &mut world);
    assert_eq!(
        failures,
        [
            (Some(half), "ATL-LUA-0010".to_owned()),
            (Some(flag), "ATL-LUA-0010".to_owned()),
            (Some(table), "ATL-LUA-0010".to_owned()),
            (Some(text), "ATL-LUA-0010".to_owned()),
        ]
    );
    assert_eq!(get(&world, whole).count, 7);
    assert_eq!(get(&world, half), mover(1.0, 0.0, 1), "kept what it had");
    let texts = run_text(&mut system, &mut world);
    assert!(texts[0].contains("Mover.count"), "{texts:?}");
    assert!(texts[0].contains("2.5"), "{texts:?}");
    assert!(texts[0].contains("integer"), "{texts:?}");
    assert!(texts[1].contains("Mover.active"), "{texts:?}");
    assert!(texts[2].contains("Mover.offset.x"), "{texts:?}");
}

#[test]
fn integer_fields_keep_their_range() {
    let mut system = load(
        r#"
access = { writes = { "Mover" }, reads = { "Tag" } }
function tick(e)
    e.Mover.count = math.maxinteger
end
"#,
    );
    let mut world = World::new();
    let a = world.spawn((mover(0.0, 0.0, 1), Tag { level: 1 })).unwrap();
    assert_eq!(
        run(&mut system, &mut world),
        [(Some(a), "ATL-LUA-0010".to_owned())]
    );
}

#[test]
fn lua_access_is_declared_and_checked_at_load() {
    let tick = "function tick(e) end";
    assert_eq!(load_code(tick), "ATL-LUA-0004", "no access table");
    for access in [
        r#"access = { reads = { "Ghost" } }"#,
        r#"access = { reads = { "Mover" }, writes = { "Mover" } }"#,
        r#"access = { reads = "Mover" }"#,
        "access = { reads = { 3 } }",
        r#"access = { writes = { "Mover", "Mover" } }"#,
        r#"access = { reads = { "Tag" }, owns = { "Mover" } }"#,
        "access = 1",
    ] {
        let code = load_code(&format!("{access}\n{tick}"));
        assert_eq!(code, "ATL-LUA-0004", "{access}");
    }
    assert_eq!(load_code("access = {}"), "ATL-LUA-0004", "no tick");
    assert_eq!(load_code("access = {}\ntick = 3"), "ATL-LUA-0004");
    let error = common::try_load(&format!("access = {{ reads = {{ \"Ghost\" }} }}\n{tick}"))
        .err()
        .unwrap()
        .to_string();
    assert!(error.contains("Ghost"), "{error}");
    assert!(error.contains("test.lua"), "{error}");
    assert_eq!(load_code(&format!("access = {{}}\n{tick}")), "loaded");
}

#[test]
fn lua_access_is_enforced_at_run() {
    let mut system = load(
        r#"
access = { reads = { "Tag" }, writes = { "Mover" } }
function tick(e)
    if e.Mover.count == 1 then e.Tag.level = 9 end
    if e.Mover.count == 2 then e.Probe.a = 1 end
    if e.Mover.count == 3 then e.Mover.offset.x = 8 end
    e.Mover.speed = 1
end
"#,
    );
    let mut world = World::new();
    let write_read = world.spawn((mover(0.0, 0.0, 1), Tag { level: 2 })).unwrap();
    let undeclared = world.spawn((mover(0.0, 0.0, 2), Tag { level: 2 })).unwrap();
    let fine = world.spawn((mover(0.0, 0.0, 3), Tag { level: 2 })).unwrap();
    let failures = run(&mut system, &mut world);
    assert_eq!(
        failures,
        [
            (Some(write_read), "ATL-LUA-0008".to_owned()),
            (Some(undeclared), "ATL-LUA-0009".to_owned()),
        ]
    );
    assert_eq!(world.get::<Tag>(write_read).unwrap().level, 2);
    assert_eq!(get(&world, write_read).speed, 0.0, "the call wrote nothing");
    assert_eq!(get(&world, fine).offset.x, 8.0);
    assert_eq!(get(&world, fine).speed, 1.0);
    let texts = run_text(&mut system, &mut world);
    assert!(texts[0].contains("Tag"), "{texts:?}");
    assert!(texts[1].contains("Probe"), "{texts:?}");
}

#[test]
fn a_tick_without_components_runs_once() {
    let mut system = load(
        r#"
access = {}
calls = 0
function tick(e)
    calls = calls + 1
    if calls > 1 then error("ran twice in one tick") end
end
"#,
    );
    let mut world = World::new();
    world.spawn((mover(0.0, 0.0, 1),)).unwrap();
    world.spawn((mover(0.0, 0.0, 1),)).unwrap();
    assert!(run(&mut system, &mut world).is_empty());
    assert_eq!(
        run(&mut system, &mut world),
        [(None, "ATL-LUA-0007".to_owned())],
        "module variables persist from call to call"
    );
}

#[test]
fn lua_reads_dt_and_input_actions() {
    let mut system = load(
        r#"
access = { writes = { "Mover" } }
function tick(e)
    e.Mover.speed = dt()
    e.Mover.offset.x = action_value("move_x")
    e.Mover.offset.y = action_value("nothing")
    e.Mover.active = action_down("move_x") and action_pressed("jump")
        and not action_released("jump") and not action_down("nothing")
end
"#,
    );
    let mut world = World::new();
    let a = world.spawn((mover(0.0, 0.0, 1),)).unwrap();
    let actions = |name: &str| match name {
        "move_x" => ActionState {
            value: 0.75,
            down: true,
            ..ActionState::default()
        },
        "jump" => ActionState {
            value: 1.0,
            down: true,
            pressed: true,
            released: false,
        },
        _ => ActionState::default(),
    };
    assert!(run_with(&mut system, &mut world, &actions).is_empty());
    let m = get(&world, a);
    assert_eq!(m.speed, 0.5);
    assert_eq!(m.offset.x, 0.75);
    assert_eq!(m.offset.y, 0.0);
    assert!(m.active);
}

#[test]
fn host_calls_outside_a_tick_refuse_the_load() {
    assert_eq!(
        load_code("access = {}\nlocal t = dt()\nfunction tick(e) end"),
        "ATL-LUA-0001"
    );
}

#[test]
fn a_failing_entity_is_reported_and_the_next_runs() {
    let mut system = load(
        r#"
access = { writes = { "Mover" } }
function tick(e)
    e.Mover.speed = 1
    if e.Mover.count == 5 then error("five is not allowed") end
end
"#,
    );
    let mut world = World::new();
    let stuck = world.spawn((mover(0.0, 0.0, 5),)).unwrap();
    let fine = world.spawn((mover(0.0, 0.0, 1),)).unwrap();
    assert_eq!(
        run(&mut system, &mut world),
        [(Some(stuck), "ATL-LUA-0007".to_owned())]
    );
    assert_eq!(get(&world, stuck).speed, 0.0);
    assert_eq!(get(&world, fine).speed, 1.0);
    let text = run_text(&mut system, &mut world).join("\n");
    assert!(text.contains("test.lua:5: five is not allowed"), "{text}");
}

#[test]
fn instruction_budget_stops_an_endless_loop_per_call_and_the_next_entity_runs() {
    let mut system = load_with(
        r#"
access = { writes = { "Mover" } }
function tick(e)
    while e.Mover.count == 5 do end
    e.Mover.speed = 1
end
"#,
        LuaLimits {
            instructions: 10_000,
            ..LuaLimits::default()
        },
    )
    .unwrap();
    let mut world = World::new();
    let stuck = world.spawn((mover(0.0, 0.0, 5),)).unwrap();
    let fine = world.spawn((mover(0.0, 0.0, 1),)).unwrap();
    assert_eq!(
        run(&mut system, &mut world),
        [(Some(stuck), "ATL-LUA-0005".to_owned())]
    );
    assert_eq!(get(&world, fine).speed, 1.0);
    let text = run_text(&mut system, &mut world).join("\n");
    assert!(text.contains("budget of 10000 instructions"), "{text}");
    // The next tick runs again and stops again.
    assert_eq!(run(&mut system, &mut world).len(), 1);
}

#[test]
fn instruction_budget_is_per_call_and_exact_to_a_look() {
    // A loop of about 4000 instructions per call passes a budget of 5000 every time (the budget
    // is per call, not per tick or per state) and fails a budget of 3000.
    let text = r#"
access = { writes = { "Mover" } }
function tick(e)
    local n = 0
    for i = 1, 2000 do n = n + i end
    e.Mover.count = e.Mover.count + 1
end
"#;
    let limits = |instructions| LuaLimits {
        instructions,
        ..LuaLimits::default()
    };
    let mut fits = load_with(text, limits(5_000)).unwrap();
    let mut world = World::new();
    let a = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let b = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    for _ in 0..3 {
        assert!(run(&mut fits, &mut world).is_empty());
    }
    assert_eq!(get(&world, a).count, 3);
    assert_eq!(get(&world, b).count, 3);
    let mut short = load_with(text, limits(3_000)).unwrap();
    assert_eq!(run(&mut short, &mut world).len(), 2);
}

#[test]
fn loading_runs_under_the_budget_too() {
    let code = match load_with(
        "access = {}\nwhile true do end\nfunction tick(e) end",
        LuaLimits {
            instructions: 10_000,
            ..LuaLimits::default()
        },
    ) {
        Ok(_) => "loaded".to_owned(),
        Err(error) => error.code().to_string(),
    };
    assert_eq!(code, "ATL-LUA-0005");
}

#[test]
fn lua_memory_limit_is_a_coded_refusal() {
    let limits = LuaLimits {
        memory: 1 << 20,
        instructions: 1 << 40,
    };
    let mut system = load_with(
        r#"
access = { writes = { "Mover" } }
function tick(e)
    if e.Mover.count == 5 then
        local t = {}
        for i = 1, 100000000 do t[i] = i end
    end
    e.Mover.speed = 1
end
"#,
        limits,
    )
    .unwrap();
    let mut world = World::new();
    let big = world.spawn((mover(0.0, 0.0, 5),)).unwrap();
    let fine = world.spawn((mover(0.0, 0.0, 1),)).unwrap();
    assert_eq!(
        run(&mut system, &mut world),
        [(Some(big), "ATL-LUA-0006".to_owned())]
    );
    assert_eq!(get(&world, fine).speed, 1.0, "the next entity runs");
    let text = run_text(&mut system, &mut world).join("\n");
    assert!(text.contains("memory limit of 1048576 bytes"), "{text}");
    // A string that does not fit is refused the same way.
    let at_load = load_with(
        "access = {}\nlocal s = string.rep(\"x\", 4000000)\nfunction tick(e) end",
        limits,
    )
    .err()
    .unwrap();
    assert_eq!(at_load.code().to_string(), "ATL-LUA-0006");
}

#[test]
fn default_limits_are_the_documented_ones() {
    assert_eq!(DEFAULT_INSTRUCTIONS, 1_000_000);
    assert_eq!(DEFAULT_MEMORY, 16 << 20);
    let limits = LuaLimits::default();
    assert_eq!(limits.instructions, DEFAULT_INSTRUCTIONS);
    assert_eq!(limits.memory, DEFAULT_MEMORY);
}

#[test]
fn a_limit_of_zero_is_refused() {
    for limits in [
        LuaLimits {
            instructions: 0,
            ..LuaLimits::default()
        },
        LuaLimits {
            memory: 0,
            ..LuaLimits::default()
        },
    ] {
        let error = load_with("access = {}\nfunction tick(e) end", limits)
            .err()
            .unwrap();
        assert!(
            matches!(error, atlas_core::AtlasError::InvalidArgument(_)),
            "{error}"
        );
    }
}

/// Screens a test can show and hide: the known names and the calls, in order.
struct Screens {
    calls: std::cell::RefCell<Vec<(String, bool)>>,
}

impl atlas_script::UiScreens for Screens {
    fn has(&self, name: &str) -> bool {
        matches!(name, "menu" | "hud")
    }
    fn set(&self, name: &str, visible: bool) {
        self.calls.borrow_mut().push((name.to_owned(), visible));
    }
    fn shown(&self, _: &str) -> bool {
        false
    }
}

#[test]
fn lua_reads_interface_events_and_shows_and_hides_screens() {
    let mut system = load(
        r#"
access = { writes = { "Mover" } }
function tick(e)
    if ui_event("start") then e.Mover.count = e.Mover.count + 1; e.Mover.active = ui_hide("menu") end
    if ui_event("quit") then e.Mover.count = e.Mover.count + 10 end
    if not ui_show("nowhere") then e.Mover.count = e.Mover.count + 100 end
    ui_show("hud")
    if e.Mover.speed > 0 then error("stop") end
end
"#,
    );
    let mut world = World::new();
    // The failing entity runs first: what it asked for must not reach the next call.
    let stuck = world.spawn((mover(1.0, 0.0, 0),)).unwrap();
    let a = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    // A button's event is the input action `ui:<name>`, pressed for one tick.
    let actions = |name: &str| ActionState {
        pressed: name == format!("{}start", atlas_script::UI_EVENT_PREFIX),
        ..ActionState::default()
    };
    let screens = Screens {
        calls: std::cell::RefCell::new(Vec::new()),
    };
    let frame = atlas_script::Frame {
        dt: 0.5,
        actions: &actions,
        screens: Some(&screens),
        sounds: None,
        saves: None,
    };
    let failures = system.run(&mut world, &common::types(), &frame);
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].entity, Some(stuck));
    let after = get(&world, a);
    assert_eq!((after.count, after.active), (101, true));
    assert_eq!(
        screens.calls.borrow().as_slice(),
        [("menu".to_owned(), false), ("hud".to_owned(), true)],
        "known screens, in call order; an unknown one is false; a failed call asks for nothing"
    );
    // Without screens every call is false and nothing happens.
    let none = atlas_script::Frame {
        screens: None,
        sounds: None,
        saves: None,
        ..frame
    };
    assert_eq!(system.run(&mut world, &common::types(), &none).len(), 1);
    assert!(!get(&world, a).active);
    // The calls exist only while a tick runs, as the other host calls.
    assert_eq!(
        load_code("access = {}\nlocal shown = ui_show(\"menu\")\nfunction tick(e) end"),
        "ATL-LUA-0001"
    );
}

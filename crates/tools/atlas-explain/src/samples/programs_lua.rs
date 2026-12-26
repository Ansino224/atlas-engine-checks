//! Sample programs, group lua: domain LUA (the Lua scripts of `atlas-script-lua`). The table is
//! in `samples.rs`.

// Clippy accepts a wildcard of `super` when the crate is built for tests, so the expectation holds only otherwise.
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the programs share the imports and helpers of the table file"
    )
)]
use super::*;

use atlas_script::{ActionState, Behaviours, Bindings, Frame};
use atlas_script_lua::{held_locals, LuaLimits, LuaSystem};

/// A component the samples bind: one number.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Dial {
    angle: f64,
}
reflect!(Dial { angle: f64 });

pub(super) fn lua_0001() -> AtlasError {
    let text = "access = {}\nfunction tick(e)\n";
    LuaSystem::load("scripts/broken.lua", text, &Bindings::default())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn lua_0002() -> AtlasError {
    let text = "access = {}\nfunction tick(e)\n    local now = os.time()\nend\n";
    LuaSystem::load("scripts/clock.lua", text, &Bindings::default())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn lua_0003() -> AtlasError {
    let text = "\u{1b}LuaT\0\u{19}\u{93}\r\n\u{1a}\n";
    LuaSystem::load("scripts/compiled.lua", text, &Bindings::default())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn lua_0004() -> AtlasError {
    let text = "function tick(e)\nend\n";
    LuaSystem::load("scripts/spin.lua", text, &Bindings::default())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn lua_0005() -> AtlasError {
    let run = || -> Result<Option<AtlasError>> {
        let text = "access = {}\nfunction tick(e)\n    while true do end\nend\n";
        let limits = LuaLimits {
            instructions: 10_000,
            ..LuaLimits::default()
        };
        let mut script =
            LuaSystem::load_with("scripts/endless.lua", text, &Bindings::default(), limits)?;
        let at_rest = |_: &str| ActionState::default();
        let frame = Frame {
            dt: 1.0 / 60.0,
            actions: &at_rest,
            screens: None,
            sounds: None,
            saves: None,
        };
        let failures = script.run(&mut World::new(), &TypeRegistry::new(), &frame);
        Ok(failures.into_iter().next().map(|f| f.error))
    };
    match run() {
        Ok(Some(error)) | Err(error) => error,
        Ok(None) => unexpected(),
    }
}

pub(super) fn lua_0006() -> AtlasError {
    let text = "access = {}\nlocal big = string.rep(\"x\", 4000000)\nfunction tick(e) end\n";
    let limits = LuaLimits {
        memory: 1 << 20,
        ..LuaLimits::default()
    };
    LuaSystem::load_with("scripts/big.lua", text, &Bindings::default(), limits)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn lua_0007() -> AtlasError {
    let run = || -> Result<Option<AtlasError>> {
        let text = "access = {}\nfunction tick(e)\n    error(\"no target\")\nend\n";
        let mut script = LuaSystem::load("scripts/aim.lua", text, &Bindings::default())?;
        let at_rest = |_: &str| ActionState::default();
        let frame = Frame {
            dt: 1.0 / 60.0,
            actions: &at_rest,
            screens: None,
            sounds: None,
            saves: None,
        };
        let failures = script.run(&mut World::new(), &TypeRegistry::new(), &frame);
        Ok(failures.into_iter().next().map(|f| f.error))
    };
    match run() {
        Ok(Some(error)) | Err(error) => error,
        Ok(None) => unexpected(),
    }
}

pub(super) fn lua_0008() -> AtlasError {
    let run = || -> Result<Option<AtlasError>> {
        let mut types = TypeRegistry::new();
        types.register_component::<Dial>()?;
        let text =
            "access = { reads = { \"Dial\" } }\nfunction tick(e)\n    e.Dial.angle = 0\nend\n";
        let mut script =
            LuaSystem::load("scripts/reset.lua", text, &Bindings::from_registry(&types))?;
        let mut world = World::new();
        world.spawn((Dial { angle: 0.5 },))?;
        let at_rest = |_: &str| ActionState::default();
        let frame = Frame {
            dt: 1.0 / 60.0,
            actions: &at_rest,
            screens: None,
            sounds: None,
            saves: None,
        };
        let failures = script.run(&mut world, &types, &frame);
        Ok(failures.into_iter().next().map(|f| f.error))
    };
    match run() {
        Ok(Some(error)) | Err(error) => error,
        Ok(None) => unexpected(),
    }
}

pub(super) fn lua_0009() -> AtlasError {
    let run = || -> Result<Option<AtlasError>> {
        let mut types = TypeRegistry::new();
        types.register_component::<Dial>()?;
        let text = "access = {}\nfunction tick(e)\n    local a = e.Dial.angle\nend\n";
        let mut script =
            LuaSystem::load("scripts/peek.lua", text, &Bindings::from_registry(&types))?;
        let mut world = World::new();
        world.spawn((Dial { angle: 0.5 },))?;
        let at_rest = |_: &str| ActionState::default();
        let frame = Frame {
            dt: 1.0 / 60.0,
            actions: &at_rest,
            screens: None,
            sounds: None,
            saves: None,
        };
        let failures = script.run(&mut world, &types, &frame);
        Ok(failures.into_iter().next().map(|f| f.error))
    };
    match run() {
        Ok(Some(error)) | Err(error) => error,
        Ok(None) => unexpected(),
    }
}

pub(super) fn lua_0010() -> AtlasError {
    let run = || -> Result<Option<AtlasError>> {
        let mut types = TypeRegistry::new();
        types.register_component::<Dial>()?;
        let text = "access = { writes = { \"Dial\" } }\nfunction tick(e)\n    e.Dial.angle = \"wide\"\nend\n";
        let mut script =
            LuaSystem::load("scripts/turn.lua", text, &Bindings::from_registry(&types))?;
        let mut world = World::new();
        world.spawn((Dial { angle: 0.5 },))?;
        let at_rest = |_: &str| ActionState::default();
        let frame = Frame {
            dt: 1.0 / 60.0,
            actions: &at_rest,
            screens: None,
            sounds: None,
            saves: None,
        };
        let failures = script.run(&mut world, &types, &frame);
        Ok(failures.into_iter().next().map(|f| f.error))
    };
    match run() {
        Ok(Some(error)) | Err(error) => error,
        Ok(None) => unexpected(),
    }
}

pub(super) fn lua_0011() -> AtlasError {
    let text = "access = {}\nlocal count = 0\nfunction tick()\n    count = count + 1\nend\n";
    // A saved game would not hold the count: `count = 0`, without `local`, is saved.
    let told = held_locals("scripts/counter.lua", text);
    told.into_iter()
        .next()
        .map_or_else(unexpected, AtlasError::coded)
}

pub(super) fn lua_0012() -> AtlasError {
    let text =
        "access = {}\n---@rnage 0 20\nexport.speed = 2.0\n---@behaviour\nfunction tick() end\n";
    LuaSystem::load("scripts/Lift.lua", text, &Bindings::default())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn lua_0013() -> AtlasError {
    let text =
        "access = {}\n---@range 20\nexport.speed = 2.0\n---@behaviour\nfunction tick() end\n";
    LuaSystem::load("scripts/Lift.lua", text, &Bindings::default())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn lua_0014() -> AtlasError {
    let text = "access = {}\nexport.stops = { 1, 2 }\n---@behaviour\nfunction tick() end\n";
    LuaSystem::load("scripts/Lift.lua", text, &Bindings::default())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn lua_0015() -> AtlasError {
    let text = "access = {}\nexport.speed = 2.0\nfunction tick() end\n";
    LuaSystem::load("scripts/Lift.lua", text, &Bindings::default())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn lua_0016() -> AtlasError {
    let run = || -> Result<Option<AtlasError>> {
        let text = "access = {}\nexport.speed = 2.0\n---@behaviour\nfunction tick()\n    export.sped = 3.0\nend\n";
        let mut script = LuaSystem::load("scripts/Lift.lua", text, &Bindings::default())?;
        let mut world = World::new();
        let mut carried = Behaviours::default();
        carried.carry("Lift", Vec::new());
        world.spawn((carried,))?;
        let at_rest = |_: &str| ActionState::default();
        let frame = Frame {
            dt: 1.0 / 60.0,
            actions: &at_rest,
            screens: None,
            sounds: None,
            saves: None,
        };
        let failures = script.run(&mut world, &TypeRegistry::new(), &frame);
        Ok(failures.into_iter().next().map(|f| f.error))
    };
    match run() {
        Ok(Some(error)) | Err(error) => error,
        Ok(None) => unexpected(),
    }
}

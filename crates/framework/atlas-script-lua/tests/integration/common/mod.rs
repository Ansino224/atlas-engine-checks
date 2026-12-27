//! What the tests of `atlas-script-lua` share: two reflected components, a world and a runner.

#![expect(dead_code, reason = "each test binary uses part of the helpers")]

use atlas_ecs::{Entity, World};
use atlas_math::Vec3;
use atlas_reflect::{reflect, TypeRegistry};
use atlas_script::{register_math, ActionState, Bindings, Frame};
use atlas_script_lua::{LuaLimits, LuaSystem};

/// A component with fields of every kind a script binds, and one it does not.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mover {
    pub speed: f64,
    pub offset: Vec3,
    pub count: i32,
    pub active: bool,
    pub label: String,
}
reflect!(Mover {
    speed: f64,
    offset: Vec3,
    count: i32,
    active: bool,
    label: String
});

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tag {
    pub level: u32,
}
reflect!(Tag { level: u32 });

/// Eight numbers a test script fills.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Probe {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub e: f64,
    pub f: f64,
    pub g: f64,
    pub h: f64,
}
reflect!(Probe {
    a: f64,
    b: f64,
    c: f64,
    d: f64,
    e: f64,
    f: f64,
    g: f64,
    h: f64
});

pub fn types() -> TypeRegistry {
    let mut types = TypeRegistry::new();
    register_math(&mut types).unwrap();
    types.register_component::<Mover>().unwrap();
    types.register_component::<Tag>().unwrap();
    types.register_component::<Probe>().unwrap();
    types
}

pub fn mover(speed: f64, x: f64, count: i32) -> Mover {
    Mover {
        speed,
        offset: Vec3::new(x, 0.0, 0.0),
        count,
        ..Mover::default()
    }
}

pub fn try_load(text: &str) -> atlas_core::Result<LuaSystem> {
    LuaSystem::load("test.lua", text, &Bindings::from_registry(&types()))
}

pub fn load(text: &str) -> LuaSystem {
    try_load(text).unwrap()
}

pub fn load_with(text: &str, limits: LuaLimits) -> atlas_core::Result<LuaSystem> {
    LuaSystem::load_with("test.lua", text, &Bindings::from_registry(&types()), limits)
}

/// The code of a refusal at load.
pub fn load_code(text: &str) -> String {
    match try_load(text) {
        Ok(_) => "loaded".to_owned(),
        Err(error) => error.code().to_string(),
    }
}

pub fn at_rest(_: &str) -> ActionState {
    ActionState::default()
}

/// Runs the system once over `world` with `dt` 0.5 and no input; returns the failures.
pub fn run(system: &mut LuaSystem, world: &mut World) -> Vec<(Option<Entity>, String)> {
    run_with(system, world, &at_rest)
}

/// Runs the system once with `dt` 0.5 and `actions`; returns the failures as (entity, code).
pub fn run_with(
    system: &mut LuaSystem,
    world: &mut World,
    actions: &(dyn Fn(&str) -> ActionState + Sync),
) -> Vec<(Option<Entity>, String)> {
    let frame = Frame {
        dt: 0.5,
        actions,
        screens: None,
        sounds: None,
        saves: None,
    };
    system
        .run(world, &types(), &frame)
        .into_iter()
        .map(|f| (f.entity, f.error.code().to_string()))
        .collect()
}

/// Runs the system once and returns the failures with their full text.
pub fn run_text(system: &mut LuaSystem, world: &mut World) -> Vec<String> {
    let frame = Frame {
        dt: 0.5,
        actions: &at_rest,
        screens: None,
        sounds: None,
        saves: None,
    };
    system
        .run(world, &types(), &frame)
        .into_iter()
        .map(|f| f.error.to_string())
        .collect()
}

pub fn get(world: &World, entity: Entity) -> Mover {
    world.get::<Mover>(entity).unwrap().clone()
}

/// A world with one `Probe`; returns it and the entity.
pub fn probe_world() -> (World, Entity) {
    let mut world = World::new();
    let entity = world.spawn((Probe::default(),)).unwrap();
    (world, entity)
}

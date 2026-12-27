//! The world of the tests that check types and run systems: a component with a field of each kind,
//! two that mark an entity, and one tick.

use atlas_core::Diagnostic;
use atlas_ecs::{Entity, JobSystem, World};
use atlas_math::{Quat, Vec3};
use atlas_reflect::{reflect, TypeRegistry};
use atlas_script::{
    register_math, ActionState, Bindings, EntitySinks, Frame, ScriptHost, ScriptState, ScriptValue,
};
use atlas_script_ats::{check, ScriptSystem};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mover {
    pub speed: f64,
    pub at: f64,
    pub count: i64,
    pub small: i32,
    pub never_negative: u32,
    pub short: f32,
    pub on: bool,
    pub id: u64,
}
reflect!(Mover {
    speed: f64,
    at: f64,
    count: i64,
    small: i32,
    never_negative: u32,
    short: f32,
    on: bool,
    id: u64
});

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stunned {
    pub left: f64,
}
reflect!(Stunned { left: f64 });

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Goal {
    pub near: bool,
}
reflect!(Goal { near: bool });

/// A component with a field a script has no type for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tagged {
    pub label: String,
}
reflect!(Tagged { label: String });

/// The place of an entity, under the name the engine's has.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LocalTransform {
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}
reflect!(LocalTransform {
    translation: Vec3,
    rotation: Quat,
    scale: Vec3
});

/// The first line of every file.
pub const HEADER: &str = "#! atlas script 1\n";

/// The length of a tick, in seconds: not exact in binary, so another order of operations shows.
pub const DT: f64 = 0.1;

pub fn types() -> TypeRegistry {
    let mut types = TypeRegistry::new();
    register_math(&mut types).unwrap();
    types.register_component::<Mover>().unwrap();
    types.register_component::<Stunned>().unwrap();
    types.register_component::<Goal>().unwrap();
    types.register_component::<Tagged>().unwrap();
    types.register_component::<LocalTransform>().unwrap();
    types
}

pub fn bindings() -> Bindings {
    Bindings::from_registry(&types())
}

/// The messages of a file with these lines under its first one, which is line 1.
pub fn said(lines: &str) -> Vec<Diagnostic> {
    check("test.ats", &format!("{HEADER}{lines}"), &bindings()).diagnostics
}

/// The one message of these lines: its text.
pub fn message(lines: &str) -> String {
    let said = said(lines);
    assert_eq!(said.len(), 1, "{lines}: {said:?}");
    said[0].message.clone()
}

pub fn load(lines: &str) -> ScriptSystem {
    let text = format!("{HEADER}{lines}");
    let script = ScriptSystem::load("test.ats", &text, &bindings());
    assert!(script.is_ok(), "{lines}: {:?}", script.err());
    script.unwrap()
}

/// Runs one tick on `threads` threads; the failures as entity and text.
pub fn tick_on(
    script: &mut ScriptSystem,
    world: &mut World,
    threads: usize,
) -> Vec<(Option<Entity>, String)> {
    let frame = Frame {
        dt: DT,
        actions: &|_| ActionState::default(),
        screens: None,
        sounds: None,
        saves: None,
    };
    let jobs = JobSystem::new(threads).unwrap();
    script
        .run_tick(&jobs, world, &types(), &frame, EntitySinks::default())
        .into_iter()
        .map(|failure| (failure.entity, failure.error.to_string()))
        .collect()
}

pub fn tick(script: &mut ScriptSystem, world: &mut World) -> Vec<(Option<Entity>, String)> {
    tick_on(script, world, 1)
}

/// One mover after one tick of a system with this body, which must not fail.
pub fn after(body: &str, before: Mover) -> Mover {
    let (mover, failed) = tried(body, before);
    assert_eq!(failed, None, "{body}");
    mover
}

/// One mover after one tick of a system with this body, and why it failed.
pub fn tried(body: &str, before: Mover) -> (Mover, Option<String>) {
    let mut script = load(&format!(
        "system test_body(var m: Mover):\n{}",
        indented(body)
    ));
    let mut world = World::new();
    let entity = world.spawn((before,)).unwrap();
    let mut failed = tick(&mut script, &mut world);
    (
        world.get::<Mover>(entity).unwrap().clone(),
        failed.pop().map(|(_, text)| text),
    )
}

fn indented(body: &str) -> String {
    format!("    {}\n", body.trim_end().replace('\n', "\n    "))
}

/// The shared values of a script, by name.
pub fn shared(script: &ScriptSystem) -> Vec<(String, ScriptValue)> {
    match script.saved_state().unwrap() {
        ScriptState::Variables(list) => list,
        ScriptState::Globals(_) => Vec::new(),
    }
}

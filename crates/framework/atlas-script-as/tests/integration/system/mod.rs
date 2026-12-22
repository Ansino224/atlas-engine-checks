//! Slice S4 (the part ADR 0047 decision 2 names): a script is a system. Bindings come from
//! reflection, the tick declares the components it reads and writes, host calls give the tick
//! input and the tick length, and a failing entity is reported while the others run.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]
#![expect(clippy::float_cmp, reason = "the values are exact")]

use atlas_ecs::{Entity, World};
use atlas_lang::{Type, Value};
use atlas_math::Vec3;
use atlas_reflect::{reflect, TypeRegistry};
use atlas_script_as::{
    register_math, ActionState, Bindings, BoundField, Frame, ScriptSystem, UiScreens, Unbound,
    UI_EVENT_PREFIX,
};
use atlas_vm::Limits;

mod anim;
mod bodies;
mod contacts;
mod fields;
mod game;
mod log;
mod maths;
mod pointer;
mod reload;
mod saves;
mod settings;
mod sound;
mod state;
mod values;

/// A component with fields of every kind a script binds, and one it does not.
#[derive(Clone, Debug, Default, PartialEq)]
struct Mover {
    speed: f64,
    offset: Vec3,
    count: i32,
    active: bool,
    label: String,
}
reflect!(Mover {
    speed: f64,
    offset: Vec3,
    count: i32,
    active: bool,
    label: String
});

#[derive(Clone, Debug, Default, PartialEq)]
struct Tag {
    level: u32,
}
reflect!(Tag { level: u32 });

fn types() -> TypeRegistry {
    let mut types = TypeRegistry::new();
    register_math(&mut types).unwrap();
    types.register_component::<Mover>().unwrap();
    types.register_component::<Tag>().unwrap();
    types
}

fn mover(speed: f64, x: f64, count: i32) -> Mover {
    Mover {
        speed,
        offset: Vec3::new(x, 0.0, 0.0),
        count,
        ..Mover::default()
    }
}

fn load(text: &str) -> ScriptSystem {
    ScriptSystem::load("test.as", text, &Bindings::from_registry(&types())).unwrap()
}

fn load_error(text: &str) -> atlas_core::AtlasError {
    ScriptSystem::load("test.as", text, &Bindings::from_registry(&types())).unwrap_err()
}

fn at_rest(_: &str) -> ActionState {
    ActionState::default()
}

/// Runs the system once over `world` with no input; returns the failures.
fn run(system: &mut ScriptSystem, world: &mut World) -> Vec<(Option<Entity>, String)> {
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
        .map(|f| (f.entity, f.error.code().to_string()))
        .collect()
}

fn get(world: &World, entity: Entity) -> Mover {
    world.get::<Mover>(entity).unwrap().clone()
}

#[test]
fn bindings_come_from_type_info() {
    let bindings = Bindings::from_registry(&types());
    let names: Vec<&str> = bindings
        .components()
        .iter()
        .map(|c| c.name.as_str())
        .collect();
    assert_eq!(names, ["Mover", "Tag"], "components only, in name order");
    let field = |path: &str, ty| BoundField {
        path: path.to_owned(),
        ty,
    };
    assert_eq!(
        bindings.component("Mover").unwrap().fields,
        [
            field("speed", Type::F64),
            field("offset.x", Type::F64),
            field("offset.y", Type::F64),
            field("offset.z", Type::F64),
            field("count", Type::I32),
            field("active", Type::Bool),
        ]
    );
    assert_eq!(
        bindings.component("Tag").unwrap().fields,
        [field("level", Type::U32)]
    );
    assert_eq!(
        bindings.unbound(),
        [Unbound {
            path: "Mover.label".to_owned(),
            reason: "`String` has no script type yet".to_owned(),
        }]
    );
    // Without the maths types registered, a vector field is listed, not bound.
    let mut bare = TypeRegistry::new();
    bare.register_component::<Mover>().unwrap();
    let bare = Bindings::from_registry(&bare);
    assert_eq!(bare.unbound()[0].path, "Mover.offset");
    assert!(bare.component("Mover").unwrap().field("offset.x").is_none());
}

#[test]
fn script_reads_and_writes_reflected_fields() {
    let mut world = World::new();
    let a = world.spawn((mover(2.0, 1.0, 5),)).unwrap();
    let b = world.spawn((Tag { level: 1 },)).unwrap();
    let mut system = load(
        "void tick(Mover& m) {
            m.offset.x += m.speed;
            m.offset.z = m.offset.x * 2.0;
            m.count++;
            m.active = !m.active;
        }",
    );
    assert!(run(&mut system, &mut world).is_empty());
    let moved = get(&world, a);
    assert_eq!(moved.offset, Vec3::new(3.0, 0.0, 6.0));
    assert_eq!((moved.count, moved.active), (6, true));
    assert!(run(&mut system, &mut world).is_empty());
    let moved = get(&world, a);
    assert_eq!(moved.offset, Vec3::new(5.0, 0.0, 10.0));
    assert_eq!((moved.count, moved.active), (7, false));
    assert_eq!(world.get::<Tag>(b), Some(&Tag { level: 1 }), "untouched");
}

#[test]
fn script_access_is_declared_and_checked() {
    let mut world = World::new();
    let both = world.spawn((mover(0.0, 0.0, 1), Tag { level: 3 })).unwrap();
    let only = world.spawn((mover(0.0, 0.0, 1),)).unwrap();
    let mut system = load("void tick(const Tag& t, Mover& m) { m.count += int(t.level); }");
    assert_eq!(system.reads(), ["Tag"]);
    assert_eq!(system.writes(), ["Mover"]);
    assert!(run(&mut system, &mut world).is_empty());
    assert_eq!(get(&world, both).count, 4);
    assert_eq!(
        get(&world, only).count,
        1,
        "it has no Tag: the tick does not run on it"
    );
    // A component the tick does not declare cannot be reached.
    let error = load_error("void tick(Mover& m) { m.count = int(Tag.level); }");
    assert_eq!(error.code().to_string(), "ATL-SCR-0012");
    assert!(error.to_string().contains("Tag"), "{error}");
    let error = load_error("void tick(Mover& m) { Tag.level = 2; }");
    assert_eq!(error.code().to_string(), "ATL-SCR-0012");
    // Each component once, and only bound components.
    let error = load_error("void tick(Mover& a, const Mover& b) { }");
    assert_eq!(error.code().to_string(), "ATL-LANG-0013");
    let error = load_error("void tick(Nothing& n) { }");
    assert_eq!(error.code().to_string(), "ATL-LANG-0010");
    // A component is a reference: a value parameter is refused.
    let error = load_error("void tick(Mover m) { }");
    assert_eq!(error.code().to_string(), "ATL-LANG-0011");
    // A whole struct is not a value at this level.
    let error = load_error("void tick(Mover& m) { double x = m.offset; }");
    assert_eq!(error.code().to_string(), "ATL-LANG-0012");
}

#[test]
fn undeclared_write_is_refused_at_load_with_its_code() {
    let error = load_error("void tick(const Mover& m) {\n    m.count = 1;\n}");
    assert_eq!(error.code().to_string(), "ATL-SCR-0011");
    let text = error.to_string();
    assert!(text.contains("test.as") && text.contains("Mover"), "{text}");
    let text = "void tick(const Mover& m) {\n    m.count++;\n}";
    let compiled =
        atlas_script_as::compile_with("test.as", text, &Bindings::from_registry(&types()));
    let span = compiled.diagnostics[0].span.clone().unwrap();
    assert_eq!(
        &text[span.start..span.end],
        "m.count",
        "the write is pointed at"
    );
    // `&in` reads too.
    let error = load_error("void tick(Mover&in m) { m.count = 1; }");
    assert_eq!(error.code().to_string(), "ATL-SCR-0011");
}

#[test]
fn script_reads_tick_input_actions_and_dt() {
    let mut world = World::new();
    let a = world.spawn((mover(0.0, 1.0, 5),)).unwrap();
    let mut system = load(
        "void tick(Mover& m) {
            m.offset.x += action_value(\"move_x\") * dt();
            if (action_down(\"jump\")) m.count += 1;
            if (action_pressed(\"jump\")) m.count += 10;
            if (action_released(\"fire\")) m.count += 100;
            m.active = action_down(\"missing\") || action_pressed(\"fire\");
        }",
    );
    let actions = |name: &str| match name {
        "move_x" => ActionState {
            value: -1.0,
            down: true,
            ..ActionState::default()
        },
        "jump" => ActionState {
            value: 1.0,
            down: true,
            pressed: true,
            released: false,
        },
        "fire" => ActionState {
            released: true,
            ..ActionState::default()
        },
        _ => ActionState::default(),
    };
    let frame = Frame {
        dt: 0.25,
        actions: &actions,
        screens: None,
        sounds: None,
        saves: None,
    };
    assert!(system.run(&mut world, &types(), &frame).is_empty());
    let moved = get(&world, a);
    assert_eq!(moved.offset.x, 0.75);
    assert_eq!((moved.count, moved.active), (116, false));
    // An action name is a string literal and nothing else.
    let error = load_error("void tick(Mover& m) { m.active = action_down(\"a\" + \"b\"); }");
    assert_eq!(error.code().to_string(), "ATL-LANG-0011");
    let error = load_error("void tick() { double x = dt(1); }");
    assert_eq!(error.code().to_string(), "ATL-LANG-0014");
    // A string is not a value elsewhere.
    let error = load_error("void tick() { bool b = \"x\" == \"y\"; }");
    assert_eq!(error.code().to_string(), "ATL-LANG-0012");
}

/// Screens a test can show and hide: the known names and the calls, in order.
struct Screens {
    calls: std::cell::RefCell<Vec<(String, bool)>>,
}

impl UiScreens for Screens {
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
fn script_reads_interface_events_and_shows_and_hides_screens() {
    let mut world = World::new();
    let a = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let mut system = load(
        "void tick(Mover& m) {
            if (ui_event(\"start\")) { m.count += 1; m.active = ui_hide(\"menu\"); }
            if (ui_event(\"quit\")) m.count += 10;
            if (!ui_show(\"nowhere\")) m.count += 100;
            ui_show(\"hud\");
        }",
    );
    // A button's event is the input action `ui:<name>`, pressed for one tick.
    let actions = |name: &str| ActionState {
        pressed: name == format!("{UI_EVENT_PREFIX}start"),
        ..ActionState::default()
    };
    let screens = Screens {
        calls: std::cell::RefCell::new(Vec::new()),
    };
    let frame = Frame {
        dt: 0.25,
        actions: &actions,
        screens: Some(&screens),
        sounds: None,
        saves: None,
    };
    assert!(system.run(&mut world, &types(), &frame).is_empty());
    let after = get(&world, a);
    assert_eq!((after.count, after.active), (101, true));
    assert_eq!(
        screens.calls.borrow().as_slice(),
        [("menu".to_owned(), false), ("hud".to_owned(), true)],
        "known screens, in call order; an unknown one is `false` and changes nothing"
    );
    // Without screens every call is `false` and nothing happens.
    let none = Frame {
        screens: None,
        sounds: None,
        saves: None,
        ..frame
    };
    assert!(system.run(&mut world, &types(), &none).is_empty());
    assert!(!get(&world, a).active);
    // A call that fails shows and hides nothing.
    let mut failing = load(
        "void tick(Mover& m) {
            ui_hide(\"menu\");
            int zero = 0;
            m.count = 1 / zero;
        }",
    );
    let screens = Screens {
        calls: std::cell::RefCell::new(Vec::new()),
    };
    let frame = Frame {
        dt: 0.25,
        actions: &actions,
        screens: Some(&screens),
        sounds: None,
        saves: None,
    };
    assert_eq!(failing.run(&mut world, &types(), &frame).len(), 1);
    assert!(screens.calls.borrow().is_empty());
}

#[test]
fn a_failing_entity_is_reported_and_the_others_run() {
    let mut world = World::new();
    let stuck = world.spawn((mover(0.0, 0.0, 5),)).unwrap();
    let fine = world.spawn((mover(0.0, 0.0, 1),)).unwrap();
    let mut system = load(
        "void tick(Mover& m) {
            m.count += 100;
            if (m.count == 105) { while (true) { } }
        }",
    )
    .limits(Limits {
        steps: 1_000,
        ..Limits::default()
    });
    let failures = run(&mut system, &mut world);
    assert_eq!(failures, [(Some(stuck), "ATL-SCR-0001".to_owned())]);
    assert_eq!(
        get(&world, stuck).count,
        5,
        "the failed call's writes are discarded"
    );
    assert_eq!(get(&world, fine).count, 101);
}

#[test]
fn a_tick_without_components_runs_once_and_keeps_its_variables() {
    let mut world = World::new();
    world.spawn((mover(0.0, 0.0, 1),)).unwrap();
    let mut system = load("int ticks = 10;\nvoid tick() { ticks++; }");
    assert!(system.reads().is_empty() && system.writes().is_empty());
    for _ in 0..3 {
        assert!(run(&mut system, &mut world).is_empty());
    }
    assert_eq!(system.global("ticks"), Some(Value::I32(13)));
    assert_eq!(system.file(), "test.as");
}

#[test]
fn the_entry_must_be_a_tick_of_components() {
    for text in [
        "void update() { }",
        "void tick(int x) { }",
        "int tick() { return 1; }",
    ] {
        assert_eq!(
            load_error(text).code().to_string(),
            "ATL-SCR-0021",
            "{text}"
        );
    }
    // Host calls are refused in a module variable's initial value (no tick is running).
    let error = load_error("double start = dt();\nvoid tick() { }");
    assert_eq!(error.code().to_string(), "ATL-LANG-0010");
}

//! Whole values of a component (ASL-6): read, written, kept by a script, and kept by a reload
//! and a save by the name of the variable and of each number (`at.x`).

use std::collections::BTreeMap;

use atlas_ecs::{Entity, World, CHUNK_CAPACITY};
use atlas_lang::Value;
use atlas_math::{Color, Quat, Vec2, Vec3, Vec4};
use atlas_reflect::{reflect, TypeRegistry};
use atlas_script::{register_math, Bindings, Frame};
use atlas_script_as::ScriptSystem;

use super::{at_rest, get, load, load_error, mover, run};

/// The makers of the engine's transform and of a lamp, with a value of every kind.
#[derive(Clone, Debug, Default, PartialEq)]
struct Placed {
    translation: Vec3,
    turn: Quat,
    scale: Vec3,
    cell: Vec2,
    plane: Vec4,
    tint: Color,
    single: f32,
}
reflect!(Placed {
    translation: Vec3,
    turn: Quat,
    scale: Vec3,
    cell: Vec2,
    plane: Vec4,
    tint: Color,
    single: f32
});

fn placed_types() -> TypeRegistry {
    let mut types = TypeRegistry::new();
    register_math(&mut types).unwrap();
    types.register_component::<Placed>().unwrap();
    types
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

/// `placed` after one tick of `void tick(Placed& t) { body }`.
fn after(placed: Placed, body: &str) -> Placed {
    let types = placed_types();
    let text = format!("void tick(Placed& t) {{ {body} }}");
    let mut system =
        ScriptSystem::load("placed.as", &text, &Bindings::from_registry(&types)).unwrap();
    let mut world = World::new();
    let e = world.spawn((placed,)).unwrap();
    let failed = system.run(&mut world, &types, &frame());
    assert!(failed.is_empty(), "{failed:?}");
    world.get::<Placed>(e).unwrap().clone()
}

fn placed() -> Placed {
    Placed {
        translation: Vec3::new(1.0, 2.0, 3.0),
        scale: Vec3::ONE,
        cell: Vec2::new(4.0, 5.0),
        plane: Vec4::new(6.0, 7.0, 8.0, 9.0),
        tint: Color::new(0.25, 0.5, 0.75, 1.0),
        ..Placed::default()
    }
}

#[test]
fn whole_translation_read_and_write_from_a_component() {
    let moved = after(
        placed(),
        "Vec3 v = t.translation; v.y += 0.5; t.translation = v;",
    );
    let expected = Placed {
        translation: Vec3::new(1.0, 2.5, 3.0),
        ..placed()
    };
    assert_eq!(moved, expected, "and nothing else");
    let moved = after(placed(), "t.translation += Vec3(2, 0, 4) * dt();");
    assert_eq!(moved.translation, Vec3::new(2.0, 2.0, 5.0));
    // From one field to another, and numbers changed places in one.
    let moved = after(placed(), "t.scale = t.translation; t.scale.x = 9;");
    assert_eq!(moved.scale, Vec3::new(9.0, 2.0, 3.0));
    assert_eq!(moved.translation, placed().translation);
    let body = "t.translation = Vec3(t.translation.z, t.translation.x, t.translation.y);";
    assert_eq!(after(placed(), body).translation, Vec3::new(3.0, 1.0, 2.0));
    // A whole value and its numbers show each other's writes in a call.
    let body = "t.translation.x = 7; Vec3 v = t.translation; t.translation = v * 2; \
        t.single = float(t.translation.x);";
    let moved = after(placed(), body);
    assert_eq!((moved.translation.x, moved.single), (14.0, 14.0));
    assert_eq!(
        after(
            placed(),
            "if (t.translation == Vec3(1, 2, 3)) t.single = 1;"
        )
        .single,
        1.0
    );
}

#[test]
fn every_value_type_goes_to_a_component_and_back() {
    let body = "Vec2 c = t.cell; Vec4 p = t.plane; Color k = t.tint;
        t.cell = Vec2(c.y, c.x); t.plane = -p; k.a = 0.5f; t.tint = k * 2;";
    let moved = after(placed(), body);
    assert_eq!(moved.cell, Vec2::new(5.0, 4.0));
    assert_eq!(moved.plane, Vec4::new(-6.0, -7.0, -8.0, -9.0));
    assert_eq!(moved.tint, Color::new(0.5, 1.0, 1.5, 1.0));
}

#[test]
fn a_whole_write_follows_the_declared_access() {
    let types = placed_types();
    let codes = |text: &str| -> Vec<String> {
        let compiled =
            atlas_script_as::compile_with("t.as", text, &Bindings::from_registry(&types));
        let codes = compiled.diagnostics.iter().map(|d| d.code.to_string());
        codes.collect()
    };
    for body in [
        "t.translation = Vec3(1, 2, 3);",
        "t.translation += Vec3(1, 2, 3);",
        "t.translation.x = 1;",
    ] {
        let text = format!("void tick(const Placed& t) {{ {body} }}");
        assert_eq!(codes(&text), ["ATL-SCR-0011"], "{body}");
    }
    let read = "void tick(const Placed& t) { Vec3 v = t.translation; v.x = 1; }";
    assert_eq!(codes(read), Vec::<String>::new());
    // A value of another type, a struct that is no value type yet, the component itself, and a
    // value where a component goes.
    for (text, code) in [
        (
            "void tick(Placed& t) { t.translation = t.cell; }",
            "ATL-LANG-0011",
        ),
        (
            "void tick(Placed& t) { t.translation = 1.0; }",
            "ATL-LANG-0011",
        ),
        (
            "void tick(Placed& t) { double d = t.translation; }",
            "ATL-LANG-0011",
        ),
        ("void tick(Placed& t) { Vec4 q = t.turn; }", "ATL-LANG-0012"),
        ("void tick(Placed& t) { t = 1.0; }", "ATL-LANG-0015"),
        (
            "void tick(Placed& t) { t.translation.w = 1.0; }",
            "ATL-LANG-0010",
        ),
        ("void tick(Placed& t) { t.none = 1.0; }", "ATL-LANG-0010"),
        ("void tick(Placed& t, Vec3& v) { }", "ATL-LANG-0012"),
    ] {
        assert_eq!(codes(text), [code], "{text}");
    }
    let error = load_error("void tick(Mover& m, Vec3 v) { }");
    assert_eq!(error.code().to_string(), "ATL-SCR-0021");
}

#[test]
fn a_failed_call_leaves_the_whole_value_as_it_was() {
    let mut world = World::new();
    let e = world.spawn((mover(1.0, 4.0, 0),)).unwrap();
    let mut system =
        load("void tick(Mover& m) { m.offset = Vec3(1, 2, 3); m.count = 1 / m.count; }");
    assert_eq!(run(&mut system, &mut world).len(), 1);
    assert_eq!(get(&world, e).offset, Vec3::new(4.0, 0.0, 0.0));
}

#[test]
fn an_equal_whole_write_does_not_mark_the_chunk() {
    // The second script keeps to one thread, by a road of its own.
    for more in ["", "if (m.count == -99) { despawn(1); }"] {
        let mut world = World::new();
        let rows = (0..CHUNK_CAPACITY).map(|_| (mover(1.0, 4.0, 1),));
        let e = world.spawn_batch(rows).unwrap()[0];
        let mut marks = |body: &str| {
            world.advance_tick();
            let mut system = load(&format!("void tick(Mover& m) {{ {more} {body} }}"));
            assert!(run(&mut system, &mut world).is_empty());
            changed(&world, e) == world.tick()
        };
        assert!(!marks("m.offset = m.offset;"));
        assert!(!marks("m.offset = Vec3(4, 0, 0);"));
        assert!(!marks(
            "m.offset = Vec3(1, 2, 3); m.offset = Vec3(4, 0, 0);"
        ));
        assert!(marks("m.offset = Vec3(4, 0, 1);"), "one number");
        assert!(marks("m.offset = Vec3(4, -0.0, 1);"), "other bits");
        assert!(!marks("m.offset = Vec3(4, -0.0, 1);"));
    }
}

fn changed(world: &World, e: Entity) -> u64 {
    let id = std::any::TypeId::of::<super::Mover>();
    world.changed_tick_id(e, id).unwrap()
}

/// A component as a build with `precision-f32` has it: `Real` is `f32`.
mod narrow {
    use atlas_reflect::reflect;

    pub type Real = f32;

    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct Vec3 {
        pub x: Real,
        pub y: Real,
        pub z: Real,
    }
    reflect!(Vec3 {
        x: Real,
        y: Real,
        z: Real
    });

    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Spot {
        pub place: Vec3,
    }
    reflect!(Spot { place: Vec3 });
}

#[test]
fn a_whole_value_stored_as_f32_is_rounded_once_when_it_is_written() {
    let mut types = TypeRegistry::new();
    types.register::<narrow::Vec3>().unwrap();
    types.register_component::<narrow::Spot>().unwrap();
    let bindings = Bindings::from_registry(&types);
    let text =
        "void tick(Spot& s) { Vec3 v = s.place; v += Vec3(0.1, 0.2, 0.3); s.place = v / 3; }";
    let mut system = ScriptSystem::load("spot.as", text, &bindings).unwrap();
    let mut world = World::new();
    let start = narrow::Vec3 {
        x: 0.1,
        y: 2.5,
        z: -7.3,
    };
    let e = world.spawn((narrow::Spot { place: start },)).unwrap();
    assert!(system.run(&mut world, &types, &frame()).is_empty());
    let one = |v: f32, d: f64| ((f64::from(v) + d) / 3.0) as f32;
    let expected = narrow::Vec3 {
        x: one(0.1, 0.1),
        y: one(2.5, 0.2),
        z: one(-7.3, 0.3),
    };
    assert_eq!(world.get::<narrow::Spot>(e).unwrap().place, expected);
}

/// A project's own component called `Color`, with other fields.
mod own {
    use atlas_reflect::reflect;

    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Color {
        pub hue: f64,
    }
    reflect!(Color { hue: f64 });
}

#[test]
fn a_component_of_a_project_may_be_called_color() {
    let mut types = TypeRegistry::new();
    types.register_component::<own::Color>().unwrap();
    register_math(&mut types).unwrap();
    let bindings = Bindings::from_registry(&types);
    let text = "void tick(Color& c) { Color k = Color(1, 2, 3, 4); c.hue += k.b; }";
    let mut system = ScriptSystem::load("own.as", text, &bindings).unwrap();
    let mut world = World::new();
    let e = world.spawn((own::Color { hue: 0.5 },)).unwrap();
    assert!(system.run(&mut world, &types, &frame()).is_empty());
    assert_eq!(world.get::<own::Color>(e).unwrap().hue, 3.5);
}

const KEEPER: &str = "const Vec3 STEP = Vec3(1, 0, 0);
    Vec3 at = Vec3(1, 2, 3);
    void tick(Mover& m) { at += STEP; m.offset = at; }";

fn saved(list: &[(&str, Value)]) -> BTreeMap<String, Value> {
    let owned = list.iter().map(|(n, v)| ((*n).to_owned(), v.clone()));
    owned.collect()
}

#[test]
fn a_whole_module_variable_is_saved_by_the_name_of_each_number() {
    let mut world = World::new();
    let e = world.spawn((mover(1.0, 0.0, 0),)).unwrap();
    let mut script = load(KEEPER);
    assert!(run(&mut script, &mut world).is_empty());
    let numbers = [2.0, 2.0, 3.0].map(Value::F64);
    let [x, y, z] = numbers;
    let state = script.state().unwrap();
    assert_eq!(state, [("at.x", x), ("at.y", y), ("at.z", z)], "not `STEP`");
    let state = saved(&state);
    let mut again = load(KEEPER);
    let (globals, carry) = again.restored(&state).unwrap();
    assert_eq!(carry.kept, ["at.x", "at.y", "at.z"]);
    assert!(carry.reset.is_empty() && carry.added.is_empty() && carry.dropped.is_empty());
    again.put_state(globals);
    assert!(run(&mut again, &mut world).is_empty());
    assert_eq!(get(&world, e).offset, Vec3::new(3.0, 2.0, 3.0));
}

#[test]
fn a_state_saved_before_a_variable_was_a_whole_value_still_loads() {
    let script = load(&format!("int n = 1;\n{KEEPER}"));
    let before = saved(&[("n", Value::I32(5)), ("at", Value::F64(9.0))]);
    let (globals, carry) = script.restored(&before).unwrap();
    assert_eq!(carry.kept, ["n"]);
    assert_eq!(carry.added, ["at.x", "at.y", "at.z"]);
    assert_eq!(carry.dropped, ["at"]);
    let mut script = script;
    script.put_state(globals);
    assert_eq!(script.global("n"), Some(Value::I32(5)));
    assert_eq!(
        script.global("at.y"),
        Some(Value::F64(2.0)),
        "its first value"
    );
}

#[test]
fn a_reload_keeps_a_whole_value_or_none_of_it() {
    let source = |ty: &str, numbers: &str| {
        format!("{ty} at = {ty}({numbers});\nint n = 3;\nvoid tick(Mover& m) {{ at.x += 1; n++; }}")
    };
    let mut world = World::new();
    world.spawn((mover(1.0, 0.0, 0),)).unwrap();
    let mut old = load(&source("Vec3", "1, 2, 3"));
    assert!(run(&mut old, &mut world).is_empty());
    let mut same = load(&source("Vec3", "0, 0, 0"));
    let carry = same.keep_state_of(&old).unwrap();
    assert_eq!(carry.kept, ["at.x", "at.y", "at.z", "n"]);
    assert_eq!(same.global("at.x"), Some(Value::F64(2.0)));
    // Another type starts again, though some of its numbers have the names of the old ones.
    for (ty, numbers, reset, added, dropped) in [
        (
            "Vec2",
            "8, 9",
            &["at.x", "at.y"][..],
            &[][..],
            &["at.z"][..],
        ),
        (
            "Vec4",
            "8, 9, 7, 6",
            &["at.x", "at.y", "at.z"],
            &["at.w"],
            &[],
        ),
        (
            "Color",
            "8, 9, 7, 6",
            &[],
            &["at.r", "at.g", "at.b", "at.a"],
            &["at.x", "at.y", "at.z"],
        ),
    ] {
        let text = source(ty, numbers).replace("at.x += 1;", "");
        let mut new = load(&text);
        let carry = new.keep_state_of(&old).unwrap();
        assert_eq!(carry.kept, ["n"], "{ty}");
        assert_eq!(carry.reset, reset, "{ty}");
        assert_eq!(carry.added, added, "{ty}");
        assert_eq!(carry.dropped, dropped, "{ty}");
        assert_eq!(new.global("n"), Some(Value::I32(4)));
        // A load of the saved state says and does the same.
        let state = saved(&old.state().unwrap());
        let (globals, loaded) = load(&text).restored(&state).unwrap();
        assert_eq!(loaded, carry, "{ty}");
        let mut again = load(&text);
        again.put_state(globals);
        assert_eq!(again.state().unwrap(), new.state().unwrap(), "{ty}");
        let first = if ty == "Color" {
            new.global("at.r")
        } else {
            new.global("at.x")
        };
        let eight = first.unwrap().to_bits();
        assert!(
            [8.0_f64.to_bits(), u64::from(8.0_f32.to_bits())].contains(&eight),
            "{ty}"
        );
    }
}

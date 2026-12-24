//! Live reload of a script (slice S4b, script-debugger-and-hot-reload section 6): the new
//! program is compiled next to the old one; module variables with the same name and type keep
//! their values, a changed type takes the new initial value, added ones start at theirs and
//! removed ones are dropped, each reported; a script that does not compile leaves the old one
//! running and names the line.

use super::{get, load, mover, run, types};
use atlas_ecs::World;
use atlas_lang::Value;
use atlas_script::Bindings;
use atlas_script_as::ScriptSystem;

#[test]
fn script_reload_keeps_state_per_the_design() {
    let mut world = World::new();
    let a = world.spawn((mover(1.0, 0.0, 0),)).unwrap();
    let mut old = load(
        "int ticks = 0;\ndouble pace = 1.5;\nint gone = 7;\nint kind = 3;\n\
         void tick(Mover &m) { ticks++; m.count = ticks; }",
    );
    for _ in 0..4 {
        assert!(run(&mut old, &mut world).is_empty());
    }
    assert_eq!(get(&world, a).count, 4);
    let mut new = ScriptSystem::load(
        "test.as",
        "int ticks = 100;\ndouble pace = 0.0;\nfloat kind = 0.5f;\nint fresh = 9;\n\
         void tick(Mover &m) { ticks += 10; m.count = ticks + fresh; }",
        &Bindings::from_registry(&types()),
    )
    .unwrap();
    let carry = new.keep_state_of(&old).unwrap();
    assert_eq!(carry.kept, ["ticks", "pace"]);
    assert_eq!(carry.reset, ["kind"]);
    assert_eq!(carry.added, ["fresh"]);
    assert_eq!(carry.dropped, ["gone"]);
    assert_eq!(new.global("ticks"), Some(Value::I32(4)), "kept, not 100");
    assert_eq!(new.global("pace"), Some(Value::F64(1.5)));
    assert_eq!(
        new.global("kind"),
        Some(Value::F32(0.5)),
        "retyped: the new initial value"
    );
    assert_eq!(new.global("fresh"), Some(Value::I32(9)));
    assert!(run(&mut new, &mut world).is_empty());
    assert_eq!(
        get(&world, a).count,
        14 + 9,
        "the new code on the kept state"
    );
    // The old system is untouched by the carry.
    assert_eq!(old.global("ticks"), Some(Value::I32(4)));
}

#[test]
fn an_unchanged_script_keeps_the_same_results() {
    let source = "int n = 0;\nvoid tick(Mover &m) { n += 3; m.count = n; }";
    let mut world = World::new();
    let a = world.spawn((mover(1.0, 0.0, 0),)).unwrap();
    let mut first = load(source);
    let mut reference = load(source);
    let mut other = World::new();
    let b = other.spawn((mover(1.0, 0.0, 0),)).unwrap();
    for _ in 0..5 {
        run(&mut first, &mut world);
        run(&mut reference, &mut other);
    }
    let mut reloaded = load(source);
    reloaded.keep_state_of(&first).unwrap();
    for _ in 0..5 {
        run(&mut reloaded, &mut world);
        run(&mut reference, &mut other);
    }
    assert_eq!(
        get(&world, a),
        get(&other, b),
        "a reload at tick 5 changes nothing"
    );
}

#[test]
fn script_compile_error_keeps_the_old_program_and_names_the_line() {
    let mut world = World::new();
    let a = world.spawn((mover(1.0, 0.0, 0),)).unwrap();
    let mut old = load("int n = 0;\nvoid tick(Mover &m) { n++; m.count = n; }");
    run(&mut old, &mut world);
    let text = "int n = 0;\nvoid tick(Mover &m) {\n  n++;\n  m.count = missing;\n}";
    let error =
        ScriptSystem::load("test.as", text, &Bindings::from_registry(&types())).unwrap_err();
    // The host wraps this cause in its keep-the-old-version code (`atlas_assets::kept_old`),
    // which takes the file and the line from here.
    let d = error.to_diagnostic();
    assert!(d.code.to_string().starts_with("ATL-LANG-"), "{d:?}");
    let span = d.span.expect("a compile error has a place");
    assert_eq!(span.file, "test.as");
    assert_eq!(atlas_core::line_of(text, span.start).0, 4);
    // Nothing was swapped: the old program runs on.
    run(&mut old, &mut world);
    assert_eq!(get(&world, a).count, 2);
}

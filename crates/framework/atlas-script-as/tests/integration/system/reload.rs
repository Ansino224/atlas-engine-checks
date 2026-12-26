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

/// A `const` is code: what the file says now, whatever the script before held.
#[test]
fn a_reload_takes_the_new_value_of_a_const() {
    let mut old = load(
        "const double pace = 1.5;\nconst Vec3 up = Vec3(0, 1, 0);\nint n = 0;\n\
         void tick(Mover &m) { n++; m.speed = pace; }",
    );
    let mut world = World::new();
    let a = world.spawn((mover(1.0, 0.0, 0),)).unwrap();
    run(&mut old, &mut world);
    let mut new = load(
        "const double pace = 4.0;\nconst Vec3 up = Vec3(0, 2, 0);\nint n = 100;\n\
         void tick(Mover &m) { n++; m.speed = pace + up.y; }",
    );
    let carry = new.keep_state_of(&old).unwrap();
    assert_eq!(new.global("n"), Some(Value::I32(1)), "kept beside it");
    assert_eq!(new.global("pace"), Some(Value::F64(4.0)));
    assert_eq!(new.global("up.y"), Some(Value::F64(2.0)));
    assert_eq!(carry.kept, ["n"]);
    for list in [&carry.reset, &carry.added, &carry.dropped] {
        assert!(list.is_empty(), "nothing is said of a const: {list:?}");
    }
    run(&mut new, &mut world);
    assert_eq!(get(&world, a).speed, 6.0);
}

#[test]
fn a_const_that_becomes_a_variable_starts_at_the_new_text() {
    let constant = "const double pace = 1.5;\nint n = 1;\nvoid tick(Mover &m) { n++; }";
    let variable = "double pace = 4.0;\nint n = 100;\nvoid tick(Mover &m) { n++; }";
    // What the new script says of `pace`: added as a variable; dropped as a `const`.
    let cases = [
        (constant, variable, 4.0, (vec!["pace"], vec![])),
        (variable, constant, 1.5, (vec![], vec!["pace"])),
    ];
    for (before, after, pace, (added, dropped)) in cases {
        let mut world = World::new();
        world.spawn((mover(1.0, 0.0, 0),)).unwrap();
        let mut old = load(before);
        run(&mut old, &mut world);
        let mut new = load(after);
        let carry = new.keep_state_of(&old).unwrap();
        assert_eq!(new.global("pace"), Some(Value::F64(pace)), "{after}");
        assert_eq!(new.global("n"), old.global("n"), "{after}");
        assert_eq!(carry.kept, ["n"]);
        assert!(carry.reset.is_empty());
        assert_eq!((carry.added, carry.dropped), (own(&added), own(&dropped)));
    }
}

fn own(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| (*n).to_owned()).collect()
}

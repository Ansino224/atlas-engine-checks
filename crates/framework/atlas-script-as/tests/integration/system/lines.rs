//! A script that fails names the file and the line of the developer's text (SDB-1a), in the form
//! the Studio's console opens: `test.as:3: `.

use atlas_ecs::World;
use atlas_script::{EntitySinks, Frame};
use atlas_vm::{refusal_line, Limits, Machine};

use super::{at_rest, load, load_error, mover, types};

/// What marks the line of a source that must be named.
const MARK: &str = "// here";

fn frame() -> Frame<'static> {
    Frame {
        dt: 0.5,
        actions: &at_rest,
        screens: None,
        sounds: None,
        saves: None,
    }
}

/// What a call of the script `text` that fails says, run by chunks and on one thread.
fn failures(text: &str) -> Vec<String> {
    let single = text.replacen(
        "(Mover& m) {",
        "(Mover& m) { if (m.count == -99) { despawn(1); }",
        1,
    );
    assert_ne!(single, text);
    let run = |text: &str, chunks: bool| {
        let limits = Limits {
            steps: 10_000,
            depth: 20,
            ..Limits::default()
        };
        let mut system = load(text).limits(limits);
        assert_eq!(system.writes_only_its_entity(), chunks, "{text}");
        let mut world = World::new();
        world.spawn((mover(1.0, 0.0, 0),)).unwrap();
        let failed = system.run_with_sinks(&mut world, &types(), &frame(), EntitySinks::default());
        assert_eq!(failed.len(), 1, "{text}");
        failed[0].error.to_string()
    };
    vec![run(text, true), run(&single, false)]
}

/// Checks that `text` fails on its marked line with `code`, whichever way it runs.
fn names(code: &str, text: &str) {
    let line = text.lines().position(|l| l.contains(MARK)).unwrap() + 1;
    let start = format!("{code}: test.as:{line}: ");
    for said in failures(text) {
        assert!(said.starts_with(&start), "{said}\nnot {start}\n{text}");
        assert_eq!(said.matches("test.as").count(), 1, "{said}");
    }
}

#[test]
fn every_way_a_call_fails_names_its_line() {
    // An integer divided by zero, inside a value of several lines.
    names(
        "ATL-SCR-0002",
        "void tick(Mover& m) {\n    m.speed = 1.0\n        + m.speed\n        + 1 / m.count // here\n        + 2.0;\n}\n",
    );
    names(
        "ATL-SCR-0002",
        "void tick(Mover& m) {\n    int n = 4;\n    n %= m.count; // here\n    m.count = n;\n}\n",
    );
    // An operation over two lines is of the line where it starts, not of its last operand's.
    names(
        "ATL-SCR-0002",
        "void tick(Mover& m) {\n    m.count = 1 // here\n        / m.count;\n}\n",
    );
    // The budget of steps.
    names(
        "ATL-SCR-0001",
        "void tick(Mover& m) {\n    m.speed = 2.0;\n    while (true) { m.count += 1; } // here\n    m.speed = 3.0;\n}\n",
    );
    // A call that goes too deep.
    names(
        "ATL-SCR-0003",
        "int down(int n) {\n    int next = n + 1;\n    return down(next); // here\n}\n\nvoid tick(Mover& m) {\n    m.count = down(1);\n}\n",
    );
    // A text cut inside a character.
    names(
        "ATL-SCR-0013",
        "void tick(Mover& m) {\n    string word = \"\u{e9}t\u{e9}\";\n    string part = word.substr(1); // here\n    m.count = int(part.length());\n}\n", // lang-ignore
    );
}

#[test]
fn a_budget_names_the_line_it_stops_at() {
    let text = "void tick(Mover& m) {\n    if (m.count == 0) {\n        m.count = 2;\n    }\n}\n";
    let mut lines = Vec::new();
    for steps in 0..100 {
        let limits = Limits {
            steps,
            ..Limits::default()
        };
        let mut world = World::new();
        world.spawn((mover(1.0, 0.0, 0),)).unwrap();
        let failed = load(text)
            .limits(limits)
            .run(&mut world, &types(), &frame());
        lines.extend(failed.iter().map(|f| refusal_line(&f.error)));
    }
    lines.dedup();
    // The condition, the body, and the end of the function.
    assert_eq!(lines, [Some(2), Some(3), Some(5)]);
}

#[test]
fn a_budget_of_the_first_values_names_their_lines() {
    let text = "int a = 1;\nbool b = a == 2 || a == 1;\nint c = a;\n";
    let program = atlas_script_as::compile("test.as", text)
        .into_program()
        .unwrap();
    let refused = |steps| {
        let limits = Limits {
            steps,
            ..Limits::default()
        };
        Machine::new(&program, limits).err()
    };
    let mut lines: Vec<_> = (0..100)
        .filter_map(refused)
        .map(|e| refusal_line(&e))
        .collect();
    lines.dedup();
    // `b` is written in several blocks; the last one stores it and goes on with `c`.
    assert_eq!(lines, [Some(1), Some(2)]);
}

#[test]
fn a_failure_in_a_called_function_names_that_line() {
    names(
        "ATL-SCR-0002",
        "void tick(Mover& m) {\n    m.count = half(m.count);\n}\n\nint half(int n) {\n    if (n == 0)\n        return 10 / n; // here\n    return n;\n}\n",
    );
}

#[test]
fn the_line_is_the_one_of_the_file_whatever_comes_before() {
    let body = "/* one\n   two */\n\n// \u{e9}\u{1f600}\n\nvoid tick(Mover& m) {\n    /* three\n    */ m.count = 1 / m.count; // here\n}\n"; // lang-ignore
    names("ATL-SCR-0002", body);
    names("ATL-SCR-0002", &body.replace('\n', "\r\n"));
}

#[test]
fn a_refused_call_of_the_engine_names_its_line() {
    // An index past the contacts of the entity.
    let text = "void tick(Mover& m) {\n    m.count = 1;\n    contact_began(5);\n}\n";
    let mut system = load(text);
    let mut world = World::new();
    world.spawn((mover(1.0, 0.0, 0),)).unwrap();
    let failed = system.run_with_sinks(&mut world, &types(), &frame(), EntitySinks::default());
    let said: Vec<String> = failed.iter().map(|f| f.error.to_string()).collect();
    assert_eq!(said.len(), 1);
    assert!(said[0].contains(": test.as:3: "), "{said:?}");
    assert_eq!(refusal_line(&failed[0].error), Some(3));
}

#[test]
fn the_first_value_of_a_module_variable_names_its_line() {
    let error = load_error("int zero = 0;\nint one = 1;\nint bad = one / zero;\nvoid tick() {}\n");
    let said = error.to_string();
    assert!(said.starts_with("ATL-SCR-0002: test.as:3: "), "{said}");
}

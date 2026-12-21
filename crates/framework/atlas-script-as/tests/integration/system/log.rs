//! The log calls of a script (LOG-6): the text literal as the log hears it, the entity of the
//! call, a line written before its call fails, and the answers of a run without a log.

use std::cell::RefCell;

use super::{at_rest, load, load_error, mover, types};
use atlas_core::Severity;
use atlas_ecs::{Entity, World};
use atlas_script_as::{EntitySinks, Frame, ScriptLog};

type Line = (Severity, String, Option<Entity>, String);

/// A log that keeps `info` and up and remembers every line it hears.
#[derive(Default)]
struct Heard(RefCell<Vec<Line>>);

impl ScriptLog for Heard {
    fn enabled(&self, level: Severity, _: &str) -> bool {
        level >= Severity::Info
    }

    fn write(&self, level: Severity, category: &str, entity: Option<Entity>, text: &str) {
        let line = (level, category.to_owned(), entity, text.to_owned());
        self.0.borrow_mut().push(line);
    }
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

/// The lines one tick of `text` writes over an entity with a `Mover`, and its failures' codes.
fn heard(text: &str) -> (Vec<Line>, Entity, Vec<String>) {
    let mut world = World::new();
    let entity = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let log = Heard::default();
    let sinks = EntitySinks {
        log: Some(&log),
        ..EntitySinks::default()
    };
    let failures = load(text).run_with_sinks(&mut world, &types(), &frame(), sinks);
    let codes = failures
        .iter()
        .map(|f| f.error.code().to_string())
        .collect();
    (log.0.into_inner(), entity, codes)
}

#[test]
fn the_text_is_read_as_written_with_its_escapes() {
    let (lines, entity, codes) = heard(
        r#"void tick(const Mover& m) {
    log_info("a: \"b\" \\ c\td\n");
    log_info("ai", 'it\'s');
    log_error("""raw \n "x" """);
    log_info("");
}
"#,
    );
    assert!(codes.is_empty(), "{codes:?}");
    let line = |level, category: &str, text: &str| {
        (level, category.to_owned(), Some(entity), text.to_owned())
    };
    assert_eq!(
        lines,
        [
            line(Severity::Info, "game", "a: \"b\" \\ c\td\n"),
            line(Severity::Info, "game.ai", "it's"),
            line(Severity::Error, "game", "raw \\n \"x\" "),
            line(Severity::Info, "game", ""),
        ]
    );
}

#[test]
fn a_line_is_kept_when_its_call_fails_later() {
    let (lines, _, codes) =
        heard("void tick(const Mover& m) {\n    log_info(\"before\");\n    contact_other(7);\n}\n");
    assert_eq!(codes, ["ATL-SCR-0014"]);
    assert_eq!(lines.len(), 1);
}

#[test]
fn a_level_or_a_category_that_is_not_one_fails_the_call() {
    for call in [
        "log_enabled(\"loud\")",
        "log_enabled(\"fatal\")",
        "log_enabled(\"info\", \"Loud\")",
        "log_info(\"Loud\", \"text\")",
    ] {
        let (lines, _, codes) = heard(&format!("void tick(const Mover& m) {{ {call}; }}"));
        assert_eq!(codes, ["ATL-SCR-0014"], "{call}");
        assert!(lines.is_empty(), "{call}");
    }
}

#[test]
fn a_text_that_is_not_a_literal_is_refused_at_load() {
    let code = |text: &str| load_error(text).code().to_string();
    assert_eq!(code("void tick() { log_info(1); }"), "ATL-LANG-0011");
    assert_eq!(code("void tick() { log_info(); }"), "ATL-LANG-0014");
}

#[test]
fn a_run_without_a_log_writes_nothing_and_ends_well() {
    let mut world = World::new();
    let mut script = load(
        "void tick() { log_error(\"x\"); if (log_enabled(\"error\")) log_info(\"Bad\", \"y\"); }",
    );
    let failures = script.run(&mut world, &types(), &frame());
    assert!(failures.is_empty());
}

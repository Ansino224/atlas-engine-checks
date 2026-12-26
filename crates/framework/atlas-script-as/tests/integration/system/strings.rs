//! Strings in a script that runs as a system (ASL-1): what a hot reload and a saved state keep,
//! a log line made from values, and the same run at any number of workers.

use std::cell::RefCell;

use super::{at_rest, get, load, load_error, mover, run, types};
use atlas_core::Severity;
use atlas_ecs::{Entity, JobSystem, World};
use atlas_lang::{Text, Value};
use atlas_script::{EntitySinks, Frame, ScriptHost, ScriptLog};

fn text(s: &str) -> Value {
    Value::Str(Text::from(s))
}

type Line = (Severity, String, Option<Entity>, String);

/// A log that remembers every line it hears.
#[derive(Default)]
struct Heard(RefCell<Vec<Line>>);

impl ScriptLog for Heard {
    fn enabled(&self, _: Severity, _: &str) -> bool {
        true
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

#[test]
fn string_module_variable_survives_hot_reload() {
    let mut world = World::new();
    let a = world.spawn((mover(0.0, 0.0, 3),)).unwrap();
    let mut old = load(
        "string seen = \"\u{e9}:\";\nstring gone = \"x\";\nstring kind = \"y\";
        void tick(const Mover& m) { seen += formatInt(m.count); }",
    );
    for _ in 0..3 {
        assert!(run(&mut old, &mut world).is_empty());
    }
    let mut new = load(
        "int kind = 4;\nstring fresh = \"new\";\nstring seen = \"\";
        void tick(Mover& m) { seen += \"!\"; m.count = int(seen.length()); }",
    );
    let carry = new.keep_state_of(&old).unwrap();
    assert_eq!(carry.kept, ["seen"]);
    assert_eq!(
        (carry.reset, carry.added),
        (vec!["kind".to_owned()], vec!["fresh".to_owned()])
    );
    assert_eq!(carry.dropped, ["gone"]);
    assert_eq!(new.global("seen"), Some(text("\u{e9}:333")));
    assert_eq!(new.global("fresh"), Some(text("new")));
    assert_eq!(new.global("kind"), Some(Value::I32(4)));
    for _ in 0..2 {
        assert!(run(&mut new, &mut world).is_empty());
    }
    assert_eq!(new.global("seen"), Some(text("\u{e9}:333!!")));
    assert_eq!(get(&world, a).count, 8);
    assert_eq!(old.global("seen"), Some(text("\u{e9}:333")));
}

#[test]
fn a_saved_state_keeps_the_texts() {
    const SOURCE: &str = "string name = \"none\";\nconst string TAG = \"t\";
        void tick(const Mover& m) { name = TAG + formatInt(m.count); }";
    let mut world = World::new();
    world.spawn((mover(0.0, 0.0, 3),)).unwrap();
    let mut script = load(SOURCE);
    let small = script.memory_used();
    assert!(run(&mut script, &mut world).is_empty());
    let state = script.state().unwrap();
    assert_eq!(state, [("name", text("t3"))]);
    let saved = state
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value))
        .collect();
    let mut again = load(SOURCE);
    let (globals, carry) = again.restored(&saved).unwrap();
    assert_eq!(carry.kept, ["name"]);
    again.put_state(globals);
    assert_eq!(again.global("name"), Some(text("t3")));
    // The bytes of the texts are part of what a script holds: `none`, then `t3`.
    assert_eq!(small, 16 + 5);
    assert_eq!(again.memory_used(), 16 + 3);
}

/// Everything a run over a crowd leaves: the failures, the lines and the numbers.
type Left = (Vec<(Option<Entity>, String)>, Vec<Line>, Vec<i32>);

fn left(source: &str, threads: usize) -> Left {
    let (types, jobs) = (types(), JobSystem::new(threads).unwrap());
    let (mut world, mut system, heard) = (World::new(), load(source), Heard::default());
    let entities: Vec<Entity> = (0..3000)
        .map(|i| {
            world
                .spawn((mover(f64::from(i) * 0.1, 0.0, i % 11),))
                .unwrap()
        })
        .collect();
    let mut failures = Vec::new();
    for _ in 0..2 {
        let sinks = EntitySinks {
            log: Some(&heard),
            ..EntitySinks::default()
        };
        let failed = system.run_on(&jobs, &mut world, &types, &frame(), sinks);
        failures.extend(failed.into_iter().map(|f| (f.entity, f.error.to_string())));
        world.advance_tick();
    }
    let counts = entities.iter().map(|e| get(&world, *e).count).collect();
    (failures, heard.0.into_inner(), counts)
}

#[test]
fn string_run_is_the_same_at_1_and_n_threads() {
    let body = "const string MARK = \"\u{e9}\";
        void tick(Mover& m) {
            string s = MARK;
            for (int i = 0; i < m.count; i++) { s += formatFloat(m.speed, \"\", 0, 3) + \"|\"; }
            if (m.count == 7) { s = s.substr(1); }
            if (m.count == 5 && m.speed < 200.0) { log_info(\"ai\", s + formatInt(m.count)); }
            m.count = int(s.length()) + s.findFirst(\"|\");
        }";
    assert!(load(body).writes_only_its_entity(), "it is shared out");
    let one = left(body, 1);
    assert!(one.0.len() > 100 && one.0.iter().all(|f| f.1.contains("character")));
    assert!(one.1.len() > 100);
    assert_eq!(one.1[0].3, "\u{e9}0.500|0.500|0.500|0.500|0.500|5");
    for threads in [2, 4, 12] {
        assert_eq!(left(body, threads), one, "{threads} workers");
    }
    // On the road of one thread, which a call that reaches the world takes, it is the same.
    let slow = body.replace(
        "string s = MARK;",
        "string s = MARK; if (m.count == -99) { despawn(1); }",
    );
    assert!(!load(&slow).writes_only_its_entity());
    let slow = left(&slow, 12);
    assert_eq!((slow.1, slow.2), (one.1, one.2));
}

#[test]
fn a_log_line_is_made_from_values() {
    let mut world = World::new();
    let entity = world.spawn((mover(2.5, 0.0, 9),)).unwrap();
    let heard = Heard::default();
    let sinks = EntitySinks {
        log: Some(&heard),
        ..EntitySinks::default()
    };
    let mut script = load(
        "int calls = 0;
        void tick(const Mover& m) {
            string who = \"hp \";
            log_info(who + formatInt(m.count));
            log_warning(\"ai\", formatFloat(m.speed, \"\", 0, 1));
            calls++;
            log_error(\"\");
        }",
    );
    assert!(script
        .run_with_sinks(&mut world, &types(), &frame(), sinks)
        .is_empty());
    let line = |level, category: &str, text: &str| {
        (level, category.to_owned(), Some(entity), text.to_owned())
    };
    assert_eq!(
        heard.0.into_inner(),
        [
            line(Severity::Info, "game", "hp 9"),
            line(Severity::Warning, "game.ai", "2.5"),
            line(Severity::Error, "game", ""),
        ]
    );
    // The category is still a name in quotes, known when the script loads.
    let error = load_error("void tick() { string c = \"ai\"; log_info(c, \"x\"); }");
    assert_eq!(error.code().to_string(), "ATL-LANG-0011");
}

#[test]
fn a_component_field_of_text_is_still_not_bound() {
    let error = load_error("void tick(Mover& m) { string s = m.label; }");
    assert_eq!(error.code().to_string(), "ATL-LANG-0010");
}

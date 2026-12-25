//! The table of engine calls in `AtlasScript`: every row by its grouped name, the short names, and
//! the values that go in and come out.

use std::cell::RefCell;

use atlas_core::Severity;
use atlas_ecs::{Entity, JobSystem, World};
use atlas_lang::Type;
use atlas_script::{
    ActionState, EntitySinks, Frame, Param, Permission, Permissions, ScriptHost, ScriptLog, CALLS,
};
use atlas_script_ats::check;

use super::world::{after, bindings, load, message, said, tried, types, Mover, DT, HEADER};

fn in_system(line: &str) -> String {
    format!("system run(var m: Mover):\n    {line}\n")
}

/// The one message of a line of a system.
fn wrong(line: &str) -> String {
    message(&in_system(line))
}

#[test]
fn every_call_of_the_table_is_a_call_here() {
    for row in CALLS {
        let args: Vec<&str> = row
            .params
            .iter()
            .map(|arg| match arg.takes {
                Param::Name => "\"debug\"",
                Param::Layers => "\"\"",
                Param::Value(Type::Str) => "\"a text\"",
                Param::Value(Type::Bool) => "true",
                Param::Value(Type::F64 | Type::F32) => "0.5",
                Param::Value(_) => "1",
            })
            .collect();
        let line = in_system(&format!("{}({})", row.name, args.join(", ")));
        let angle =
            row.unit.starts_with("rad") || row.params.iter().any(|p| p.unit.starts_with("rad"));
        let found = said(&line);
        if angle {
            assert_eq!(found.len(), 1, "{line}");
            assert!(found[0].message.contains("ATS-4"), "{line}: {found:?}");
        } else {
            assert_eq!(found, [], "{line}");
            load(&line);
        }
    }
}

#[test]
fn a_short_name_is_the_call_it_stands_for() {
    for (short, long) in [
        ("log(\"a\")", "log.info(\"a\")"),
        ("log(\"ai\", \"a\")", "log.info(\"ai\", \"a\")"),
        ("play(\"a.wav\")", "sound.play(\"a.wav\")"),
        (
            "spawn(\"a.atl\", 1, 2, 3)",
            "scene.spawn(\"a.atl\", 1, 2, 3)",
        ),
        ("despawn(5)", "scene.despawn(5)"),
        ("m.at = min(1, m.at)", "m.at = math.min(1, m.at)"),
    ] {
        let of = |line: &str| {
            let checked = check(
                "a.ats",
                &format!("{HEADER}{}", in_system(line)),
                &bindings(),
            );
            checked.into_script().unwrap().module
        };
        assert_eq!(of(short), of(long), "{short}");
    }
}

/// What a script wrote to the log: the category, the line and whether an entity wrote it.
#[derive(Default)]
struct Heard(RefCell<Vec<(String, String, bool)>>);

impl ScriptLog for Heard {
    fn enabled(&self, _: Severity, _: &str) -> bool {
        true
    }

    fn write(&self, _: Severity, category: &str, entity: Option<Entity>, line: &str) {
        let line = (category.to_owned(), line.to_owned(), entity.is_some());
        self.0.borrow_mut().push(line);
    }
}

#[test]
fn a_text_with_values_goes_to_the_log_and_a_name_to_the_input() {
    let mut script = load(
        "\
const GO = \"go\"
system run(m: Mover):
    if input.down(GO) and not input.down(\"stop\"):
        log(\"{m.at} {m.count} {m.on} {{x}}\")
    log(\"ai\", \"{input.value(GO)}\")
",
    );
    assert!(script.writes_only_its_entity());
    let mut world = World::new();
    let mover = Mover {
        at: 0.25,
        count: -3,
        ..Mover::default()
    };
    world.spawn((mover,)).unwrap();
    let frame = Frame {
        dt: DT,
        actions: &|name| ActionState {
            value: 0.5,
            down: name == "go",
            ..ActionState::default()
        },
        screens: None,
        sounds: None,
        saves: None,
    };
    let heard = Heard::default();
    let sinks = EntitySinks {
        log: Some(&heard),
        ..EntitySinks::default()
    };
    let jobs = JobSystem::new(1).unwrap();
    let failed = script.run_tick(&jobs, &mut world, &types(), &frame, sinks);
    assert!(failed.is_empty(), "{failed:?}");
    let line = |category: &str, line: &str| (category.to_owned(), line.to_owned(), true);
    assert_eq!(
        heard.0.into_inner(),
        [line("game", "0.25 -3 false {x}"), line("game.ai", "0.5")]
    );
}

#[test]
fn a_number_goes_to_a_call_whole_and_comes_back_whole() {
    // An index of 32 bits: a value that does not fit is refused and names the argument.
    let mover = || Mover {
        count: 1 << 40,
        ..Mover::default()
    };
    let (_, failed) = tried("m.on = contacts.began(m.count)", mover());
    let failed = failed.unwrap();
    assert!(failed.contains("ATL-SCR-0083"), "{failed}");
    assert!(
        failed.contains("1099511627776 does not fit in the argument `index` of `contacts.began`"),
        "{failed}"
    );
    // A not-a-number stops at the call; one in a calculation goes on.
    let (_, failed) = tried("character.walk(m.speed / m.speed, 1)", mover());
    let failed = failed.unwrap();
    assert!(failed.contains("ATL-SCR-0082"), "{failed}");
    assert!(
        failed.contains("the argument `right` of `character.walk`"),
        "{failed}"
    );
    assert!(!after("m.on = sqrt(-1.0) > 0", mover()).on);
    // The answer of 32 bits is an `int` like another.
    assert_eq!(
        after("m.count = contacts.count() + 4_294_967_296", mover()).count,
        1 << 32
    );
}

#[test]
fn a_wrong_call_says_what_to_write() {
    for (line, says) in [
        (
            "log(5)",
            "`5` is an `int`, and here goes a `text`. Write `\"{5}\"`",
        ),
        ("log()", "`log` takes 1 or 2 values, and here it gets 0"),
        (
            "m.at = sqrt(1, 2)",
            "`sqrt` takes 1 value, and here it gets 2",
        ),
        ("m.count = int(1.0, 2)", "`int` takes 1 value"),
        (
            "m.on = input.down(m.count)",
            "`m.count` is an `int`, and here goes a name of letters",
        ),
        ("m.on = input.down(\"{m.count}\")", "kept in a `const`"),
        ("m.on = input.down(\"a:b\")", "a name of letters"),
        ("m.on = input.down(\"\")", "a name of letters"),
        (
            "m.on = input.dwn(\"a\")",
            "`input` has no `dwn`. Did you mean `down`?",
        ),
        ("m.on = action_down(\"a\")", "Did you mean `input.down`?"),
        ("m.on = input", "Nothing here is named `input`"),
        (
            "m.at = sin(m.at)",
            "An angle is not built yet: package ATS-4",
        ),
        (
            "m.at = lerp(m.at, 1.0, 0.5)",
            "`lerp` is not built yet: package ATS-20",
        ),
        (
            "play(\"a.wav\", at: 3)",
            "An argument with a name is not built yet",
        ),
        (
            "entity.fly()",
            "`entity` as a value is not built yet: package ATS-3",
        ),
        ("m.on = input.down", "A function as a value"),
        ("m.at = range(3)", "outside a `for`"),
        ("m.at = bool(3)", "`bool` is a type, so it cannot be called"),
        ("m.at = dt(3)", "Nothing here is named `dt`"),
        ("run(m)", "`run` is a system, which the engine runs"),
        ("m.count = m.count.half()", "An `int` has no `half`"),
        ("m.count = m.count.bit_adn(1)", "Did you mean `bit_and`?"),
        (
            "m.count = m.count.wrapping_add(1)",
            "`wrapping_add` does not work on an `int`. It is for a `u64`",
        ),
        ("m.count = m.count.bit_and()", "`bit_and` takes 1 value"),
        ("m.count = m.count.bit_and(1.5)", "`The argument"),
        ("m.count = abs(m.count)[1]", "A place in a list"),
        (
            "m.count = abs(m.count)(1)",
            "The answer of a call is a value",
        ),
        ("m.on = log(\"a\").b", "`log` gives no value"),
        (
            "m.count = tick.length()",
            "is a `duration`, and here goes an `int`",
        ),
    ] {
        let found = wrong(line);
        let says = says.trim_start_matches("`The").trim();
        assert!(found.contains(says), "{line}: {found}");
    }
    let outside = "func f() -> float:\n    return tick.length().seconds\n";
    assert!(message(outside).contains("only a `system` has one"));
    assert_eq!(
        message("const A = dt\n"),
        "`A` is worked out before the game runs, and `dt` is known only while it runs"
    );
}

#[test]
fn a_call_without_permission_is_refused_by_its_name() {
    let without = Permissions::default().without(Permission::Saves);
    let bindings = bindings().with_permissions(without);
    let text = format!("{HEADER}{}", in_system("m.on = save.load(\"one\")"));
    let said = check("a.ats", &text, &bindings).diagnostics;
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(said[0].code.to_string(), "ATL-SCR-0078");
    assert!(said[0].message.contains("saves"), "{said:?}");
}

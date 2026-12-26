//! The scenario document: reading, writing back, refusals and a fuzz-lite pass.

use atlas_reflect::Value;
use proptest::prelude::*;

use crate::picture::{Capture, Class};
use crate::scenario::{InputValue, Scenario, Step, StepKind, Subject, Target};

const WALK: &str = r#"//! atlas scenario 1
{
  name: "walk",
  seed: 1,
  rate_hz: 60,
  tags: ["fast", "gameplay"],
  threads: [1, 4],
  steps: [
    { id: "forward", input: { action: "move", value: [0.0, 1.0] } },
    { id: "jump", input: { action: "jump", value: 1 } },
    { wait: { ticks: 30 } },
    { id: "place", query: { entity: "ent_player1", field: "position.z", name: "z" } },
    { id: "moved", check: { query: "z", equals: -1, within: 0.001 } },
    { id: "speed", check: { entity: "ent_player1", field: "Walker.speed", equals: 2.0 } },
    { id: "note", log: { text: "the walker moved" } },
    { id: "replay", golden: { file: "tests/replays/walk.atl", ticks: 60, every: 10 } },
  ],
}
"#;

fn step(id: Option<&str>, kind: StepKind) -> Step {
    Step {
        id: id.map(str::to_owned),
        kind,
    }
}

fn walk() -> Scenario {
    let walker = |field: &str| Target {
        entity: "ent_player1".to_owned(),
        field: field.to_owned(),
    };
    Scenario {
        name: Some("walk".to_owned()),
        seed: Some(1),
        rate_hz: Some(60),
        tags: vec!["fast".to_owned(), "gameplay".to_owned()],
        threads: vec![1, 4],
        trace: None,
        steps: vec![
            step(
                Some("forward"),
                StepKind::Input {
                    action: "move".to_owned(),
                    value: InputValue::Vector([0.0, 1.0]),
                },
            ),
            step(
                Some("jump"),
                StepKind::Input {
                    action: "jump".to_owned(),
                    value: InputValue::Button(1.0),
                },
            ),
            step(None, StepKind::Wait { ticks: 30 }),
            step(
                Some("place"),
                StepKind::Query {
                    target: walker("position.z"),
                    name: "z".to_owned(),
                },
            ),
            step(
                Some("moved"),
                StepKind::Check {
                    subject: Subject::Query("z".to_owned()),
                    equals: Value::Float(-1.0),
                    within: 0.001,
                },
            ),
            step(
                Some("speed"),
                StepKind::Check {
                    subject: Subject::Field(walker("Walker.speed")),
                    equals: Value::Float(2.0),
                    within: 0.0,
                },
            ),
            step(
                Some("note"),
                StepKind::Log {
                    text: "the walker moved".to_owned(),
                },
            ),
            step(
                Some("replay"),
                StepKind::Golden {
                    file: "tests/replays/walk.atl".to_owned(),
                    ticks: 60,
                    every: 10,
                },
            ),
        ],
    }
}

#[test]
fn scenario_parses_and_round_trips() {
    let read = Scenario::from_atl("walk.scenario.atl", WALK).unwrap();
    assert_eq!(read, walk());
    assert_eq!(read.total_ticks(), 90);
    let text = read.to_atl().unwrap();
    assert!(text.starts_with("//! atlas scenario 1"), "{text}");
    assert_eq!(Scenario::from_atl("again", &text).unwrap(), read);
    assert_eq!(read.steps[2].label(2), "step 3");
    assert_eq!(read.steps[0].label(0), "forward");
}

#[test]
fn an_empty_scenario_reads_with_defaults() {
    let read = Scenario::from_atl("e", "//! atlas scenario 1\n{ steps: [] }\n").unwrap();
    assert_eq!(read, Scenario::default());
    assert_eq!(read.total_ticks(), 0);
}

#[test]
fn the_trace_of_a_scenario_round_trips() {
    let text = "//! atlas scenario 1
{
  trace: { file: \"tests/replays/walk.atl\", every: 2, fields: [
    { entity: \"ent_player1\", field: \"Animator.pose_hash\" },
    { entity: \"ent_player1\", field: \"position\" },
  ] },
  steps: [ { wait: { ticks: 4 } } ],
}
";
    let read = Scenario::from_atl("trace", text).unwrap();
    let written = read.to_atl().unwrap();
    for part in [
        "trace:",
        "every: 2",
        "Animator.pose_hash",
        "tests/replays/walk.atl",
    ] {
        assert!(written.contains(part), "{part} in {written}");
    }
    assert_eq!(Scenario::from_atl("again", &written).unwrap(), read);
}

#[test]
fn a_capture_step_round_trips() {
    let text = "//! atlas scenario 1
{
  steps: [
    { wait: { ticks: 4 } },
    { capture: { name: \"first-1\", tick: 4 } },
    { id: \"again\", capture: { name: \"second\", tick: 4, size: [64, 36], class: \"temporal\" } },
    { golden: { file: \"tests/replays/a.atl\", ticks: 6, every: 3 } },
    { capture: { name: \"third\", tick: 10, size: [1, 4096] } },
  ],
}
";
    let read = Scenario::from_atl("capture", text).unwrap();
    assert_eq!(
        read.steps[1].kind,
        StepKind::Capture(Capture {
            name: "first-1".to_owned(),
            tick: 4,
            size: [320, 180],
            class: Class::Stable3d,
        })
    );
    assert_eq!(
        read.steps[2],
        step(
            Some("again"),
            StepKind::Capture(Capture {
                name: "second".to_owned(),
                tick: 4,
                size: [64, 36],
                class: Class::Temporal,
            })
        )
    );
    assert_eq!(read.total_ticks(), 10, "a picture takes no tick");
    let written = read.to_atl().unwrap();
    assert_eq!(Scenario::from_atl("again", &written).unwrap(), read);
    for class in Class::ALL {
        assert_eq!(Class::parse(class.word()), Some(class));
    }
    // A refused capture names what is wrong.
    let capture =
        |body: &str| format!("steps: [ {{ wait: {{ ticks: 4 }} }}, {{ capture: {{ {body} }} }} ]");
    for (body, needle) in [
        ("tick: 4", "`name`"),
        ("name: \"a\"", "`tick`"),
        ("name: \"a\", tick: 3", "tick 4"),
        ("name: \"a\", tick: 4, size: [0, 4]", "`size`"),
        ("name: \"a\", tick: 4, size: [4, 4097]", "`size`"),
        ("name: \"a\", tick: 4, size: [4]", "`size`"),
        ("name: \"a\", tick: 4, size: 4", "`size`"),
        ("name: \"a\", tick: 4, class: \"close\"", "`class`"),
        ("name: \"a\", tick: 4, golden: \"a.png\"", "`golden`"),
    ] {
        let message = refused(&capture(body));
        assert!(message.contains(needle), "{body}: {message}");
    }
    let twice = refused(
        "steps: [ { capture: { name: \"a\", tick: 0 } }, { capture: { name: \"a\", tick: 0 } } ]",
    );
    assert!(twice.contains("two pictures"), "{twice}");
}

#[test]
fn the_classes_order_what_they_accept() {
    let image = |v: u8, odd: u8| {
        let mut rgba = [v, v, v, 255].repeat(64 * 64);
        rgba[..3].copy_from_slice(&[odd, odd, odd]);
        atlas_image::Image::new(64, 64, rgba).unwrap()
    };
    let grey = image(128, 128);
    let accepts = |class: Class, other: &atlas_image::Image| {
        class.accepts(&atlas_image::compare(&grey, other).unwrap())
    };
    let accepted = |other: &atlas_image::Image| Class::ALL.map(|c| accepts(c, other));
    assert_eq!(
        accepted(&grey),
        [true; 5],
        "the same picture in every class"
    );
    // One pixel a little off: every class but `exact`.
    assert_eq!(accepted(&image(128, 130)), [false, true, true, true, true]);
    // One pixel half way off: not the interface's, whose largest difference is small.
    assert_eq!(accepted(&image(128, 180)), [false, false, true, true, true]);
    // One pixel of another colour altogether is bounded in `stable_3d`.
    assert_eq!(
        accepted(&image(128, 255)),
        [false, false, false, true, true]
    );
    // The whole picture a little brighter, then more and more.
    assert_eq!(accepted(&image(130, 130)), [false, false, true, true, true]);
    assert_eq!(
        accepted(&image(133, 133)),
        [false, false, false, true, true]
    );
    assert_eq!(
        accepted(&image(136, 136)),
        [false, false, false, false, true]
    );
    assert_eq!(accepted(&image(148, 148)), [false; 5]);
}

fn refused(body: &str) -> String {
    let text = format!("//! atlas scenario 1\n{{ {body} }}\n");
    Scenario::from_atl("bad.scenario.atl", &text)
        .unwrap_err()
        .to_string()
}

#[test]
fn scenario_refusals_name_the_problem() {
    let cases = [
        ("steps: [], colour: 1", "`colour`"),
        ("name: 3, steps: []", "`name`"),
        ("steps: [ { id: \"a\" } ]", "no kind"),
        (
            "steps: [ { wait: { ticks: 1 }, log: { text: \"x\" } } ]",
            "two kinds",
        ),
        ("steps: [ { wait: { ticks: -1 } } ]", "`ticks`"),
        ("steps: [ { wait: { tick: 1 } } ]", "`tick`"),
        (
            "steps: [ { check: { query: \"z\", equals: 1, within: -0.1 } } ]",
            "`within`",
        ),
        (
            "steps: [ { check: { equals: 1 } } ]",
            "`query` or `entity` and `field`",
        ),
        (
            "steps: [ { input: { action: \"move\", value: [1.0] } } ]",
            "`value`",
        ),
        (
            "steps: [ { golden: { file: \"../out.atl\", ticks: 10, every: 5 } } ]",
            "inside the project",
        ),
        (
            "steps: [ { golden: { file: \"a.atl\", ticks: 10, every: 0 } } ]",
            "`every`",
        ),
        ("steps: [ { wait: { ticks: 400000 } } ]", "ticks"),
        ("steps: [ { a: 1 } ]", "`a`"),
        ("rate_hz: 70000000000, steps: []", "`rate_hz`"),
        (
            "trace: 1, steps: []",
            "the `trace`",
        ),
        (
            "trace: { file: \"a.atl\", every: 1, fields: [] }, steps: []",
            "`fields`",
        ),
        (
            "trace: { file: \"a.atl\", every: 0, fields: [ { entity: \"e\", field: \"position\" } ] }, steps: []",
            "`every`",
        ),
        (
            "trace: { file: \"../a.atl\", every: 1, fields: [ { entity: \"e\", field: \"position\" } ] }, steps: []",
            "inside the project",
        ),
        (
            "trace: { file: \"a.atl\", every: 1, fields: [ { entity: \"e\" } ] }, steps: []",
            "`field`",
        ),
        (
            "trace: { file: \"a.atl\", every: 1, fields: [ { entity: \"e\", field: \"position\" } ] }, steps: [ { golden: { file: \"a.atl\", ticks: 1, every: 1 } } ]",
            "`a.atl`",
        ),
        ("threads: 4, steps: []", "`threads`"),
        ("threads: [], steps: []", "`threads`"),
        ("threads: [0], steps: []", "`threads`"),
        ("threads: [1, 65], steps: []", "`threads`"),
        ("threads: [1, \"4\"], steps: []", "`threads`"),
    ];
    for (body, needle) in cases {
        let message = refused(body);
        assert!(message.contains("ATL-TEST-0001"), "{body}: {message}");
        assert!(message.contains(needle), "{body}: {message}");
    }
    let other = Scenario::from_atl("x", "//! atlas scene 1\n{ steps: [] }\n").unwrap_err();
    assert!(other.to_string().contains("`scene`"), "{other}");
    let newer = Scenario::from_atl("x", "//! atlas scenario 2\n{ steps: [] }\n").unwrap_err();
    assert!(newer.to_string().contains("ATL-FORMAT-0007"), "{newer}");
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Fuzz-lite: any text is read or refused with a coded error, never a panic.
    #[test]
    fn scenario_reader_never_panics(text in "\\PC{0,200}") {
        let _ = Scenario::from_atl("fuzz", &format!("//! atlas scenario 1\n{text}"));
    }

    /// A scenario of waits and logs written back reads back the same.
    #[test]
    fn written_scenarios_read_back(waits in proptest::collection::vec(1u64..1000, 0..8)) {
        let scenario = Scenario {
            steps: waits
                .iter()
                .map(|&ticks| step(None, StepKind::Wait { ticks }))
                .collect(),
            ..Scenario::default()
        };
        let text = scenario.to_atl().unwrap();
        prop_assert_eq!(Scenario::from_atl("p", &text).unwrap(), scenario);
    }
}

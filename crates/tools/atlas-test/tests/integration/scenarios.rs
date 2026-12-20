//! Scenarios run on a real project folder: steps, checks with tolerances, golden replays and the
//! reports.

#![allow(
    clippy::unwrap_used,
    reason = "a test unwraps what its own setup must give"
)]

use crate::common;

use atlas_runtime::project::{LocalTransform, Project, System, TickInput};
use atlas_test::{write_project, Case, GoldenReplay, Harness, Options, Report, Scenario, Status};
use common::{scene, setup, Scratch, Walker};

/// Walks right for half a second at 2 m/s (one metre), then checks it.
const WALK: &str = r#"//! atlas scenario 1
{
  name: "walk",
  steps: [
    { id: "right", input: { action: "move", value: [1.0, 0.0] } },
    { id: "half", wait: { ticks: 30 } },
    { id: "x", query: { entity: "ent_walker1", field: "position.x", name: "x" } },
    { id: "moved", check: { query: "x", equals: 1.0, within: 0.000001 } },
    { id: "stop", input: { action: "move", value: [0.0, 0.0] } },
    { id: "rest", wait: { ticks: 30 } },
    { id: "still", check: { entity: "ent_walker1", field: "position", equals: [1.0, 0.0, 0.0], within: 0.000001 } },
    { id: "speed", check: { entity: "ent_walker1", field: "Walker.speed", equals: 2.0 } },
    { id: "note", log: { text: "walked one metre" } },
  ],
}
"#;

fn harness() -> Harness {
    Harness::new(setup).component::<Walker>()
}

fn project(tag: &str, speed: f64, files: &[(&str, &str)]) -> Scratch {
    let scratch = Scratch::new(tag);
    write_project(scratch.path(), &scene(speed), files).unwrap();
    scratch
}

#[test]
fn scenario_steps_wait_query_check() {
    let scratch = project("steps", 2.0, &[]);
    let scenario = Scenario::from_atl("walk", WALK).unwrap();
    let case = harness().run(
        scratch.path(),
        "tests/walk.scenario.atl",
        &scenario,
        &Options::default(),
    );
    assert_eq!(case.status, Status::Passed, "{:?}", case.message);
    assert_eq!(case.name, "walk");
    assert_eq!(case.ticks, 60);
    assert!(
        case.log
            .iter()
            .any(|l| l.starts_with("x = 0.99999") || l.starts_with("x = 1.0")),
        "the query is in the log: {:?}",
        case.log
    );
    assert!(
        case.log.iter().any(|l| l == "walked one metre"),
        "{:?}",
        case.log
    );
}

#[test]
fn scenario_check_within_tolerance_fails_with_a_clear_message() {
    // At 1.5 m/s the walker is a quarter metre short: outside 0.000001, inside 0.3.
    let scratch = project("tolerance", 1.5, &[]);
    let scenario = Scenario::from_atl("walk", WALK).unwrap();
    let case = harness().run(scratch.path(), "walk", &scenario, &Options::default());
    assert_eq!(case.status, Status::Failed);
    let message = case.message.unwrap();
    assert!(message.contains("ATL-TEST-0002"), "{message}");
    assert!(
        message.contains("Step `moved` failed at tick 30"),
        "{message}"
    );
    assert!(message.contains("is 0.7500000"), "{message}");
    assert!(
        message.contains("expected 1.0 within 0.000001"),
        "{message}"
    );
    assert!(message.contains("(off by 0.249999"), "{message}");
    assert_eq!(case.ticks, 30, "the case stops at the failing step");

    let loose = WALK.replace(
        "within: 0.000001 } },\n    { id: \"stop\"",
        "within: 0.3 } },\n    { id: \"stop\"",
    );
    let scenario = Scenario::from_atl("walk", &loose).unwrap();
    let case = harness().run(scratch.path(), "walk", &scenario, &Options::default());
    // `moved` now passes; `still` (exact to a micrometre) fails at tick 60.
    let message = case.message.unwrap();
    assert!(
        message.contains("Step `still` failed at tick 60"),
        "{message}"
    );
}

#[test]
fn a_missing_entity_or_field_is_a_query_failure() {
    let scratch = project("query", 2.0, &[]);
    for (field, entity, needle) in [
        ("position.x", "ent_nobody1", "no entity"),
        ("Walker.pace", "ent_walker1", "`pace`"),
        ("Flyer.speed", "ent_walker1", "`Flyer`"),
    ] {
        let text = format!(
            "//! atlas scenario 1\n{{ steps: [ {{ id: \"q\", query: {{ entity: \"{entity}\", field: \"{field}\", name: \"v\" }} }} ] }}\n"
        );
        let scenario = Scenario::from_atl("q", &text).unwrap();
        let case = harness().run(scratch.path(), "q", &scenario, &Options::default());
        assert_eq!(case.status, Status::Failed, "{field}");
        let message = case.message.unwrap();
        assert!(message.contains("ATL-TEST-0003"), "{message}");
        assert!(message.contains(needle), "{message}");
    }
}

/// A sample that sets no rate and no seed runs as it did when every run was seed 1 at 60 ticks a
/// second; the goldens beside each one hold the results themselves.
#[test]
fn the_defaults_keep_every_sample_hash() {
    let samples = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../samples");
    for sample in [
        "third-person",
        "feature-lab",
        "feature-lab/camera_stack",
        "feature-lab/joints",
        "feature-lab/path_follow",
        "feature-lab/root_motion",
        "feature-lab/surfaces",
    ] {
        let result = |setup: fn(&mut Project)| {
            let mut run = atlas_runtime::run_project(&samples.join(sample), setup).unwrap();
            for _ in 0..30 {
                run.step().unwrap();
            }
            run.report().unwrap()
        };
        let pinned = result(|p| {
            p.run_at(Some(1), Some(60)).threads(1);
        });
        assert_eq!(result(|_| {}), pinned, "{sample}");
    }
}

/// Walks right for a second; the place after it says the rate the run had.
fn after_a_second(scratch: &Scratch, head: &str, rate: u32) -> Case {
    let text = format!(
        "//! atlas scenario 1\n{{ {head} steps: [\n\
         {{ input: {{ action: \"move\", value: [1.0, 0.0] }} }},\n\
         {{ wait: {{ ticks: {rate} }} }},\n\
         {{ check: {{ entity: \"ent_walker1\", field: \"position.x\", equals: 2.0, within: 0.000001 }} }} ] }}\n"
    );
    let scenario = Scenario::from_atl("s", &text).unwrap();
    harness().run(scratch.path(), "s", &scenario, &Options::default())
}

#[test]
fn a_scenario_wins_over_the_settings() {
    let settings = "//! atlas settings 1\n{ boot: { rate_hz: 30, seed: 7 } }\n";
    let scratch = project("settings", 2.0, &[("settings.atl", settings)]);
    // Without a rate of its own a scenario runs at the project's; with one, at its own.
    for (head, rate) in [
        ("", 30),
        ("rate_hz: 120,", 120),
        ("seed: 9, rate_hz: 60,", 60),
    ] {
        let case = after_a_second(&scratch, head, rate);
        assert_eq!(case.status, Status::Passed, "{head} {:?}", case.message);
    }
    // The check can tell: at the project's rate 60 ticks are two seconds.
    assert_eq!(after_a_second(&scratch, "", 60).status, Status::Failed);
    for rate in ["481", "100000"] {
        let case = after_a_second(&scratch, &format!("rate_hz: {rate},"), 1);
        assert_eq!(case.status, Status::Error);
        let message = case.message.unwrap();
        assert!(message.contains("ATL-TEST-0006"), "{message}");
        assert!(message.contains("1 to 480"), "{message}");
    }
}

/// Walks right for a second while the golden step compares the world every 10 ticks.
const GOLDEN: &str = r#"//! atlas scenario 1
{
  name: "golden",
  steps: [
    { id: "right", input: { action: "move", value: [1.0, 0.0] } },
    { id: "replay", golden: { file: "tests/replays/walk.atl", ticks: 60, every: 10 } },
  ],
}
"#;

fn bless() -> Options {
    Options {
        bless: true,
        reason: Some("first recording".to_owned()),
        ..Options::default()
    }
}

#[test]
fn golden_replay_bless_then_pass() {
    let scratch = project("bless", 2.0, &[("tests/walk.scenario.atl", GOLDEN)]);
    let before = harness().run_folder(scratch.path(), &Options::default());
    assert_eq!(before.cases.len(), 1);
    assert_eq!(before.cases[0].status, Status::Failed);
    let message = before.cases[0].message.clone().unwrap();
    assert!(message.contains("ATL-TEST-0005"), "{message}");

    let blessed = harness().run_folder(scratch.path(), &bless());
    assert!(blessed.passed(), "{:?}", blessed.cases);
    let golden = scratch.read("tests/replays/walk.atl");
    assert!(golden.starts_with("//! atlas golden_replay 1"), "{golden}");
    let read = atlas_test::GoldenReplay::from_atl("walk.atl", &golden).unwrap();
    assert_eq!(read.every, 10);
    assert_eq!(read.reason.as_deref(), Some("first recording"));
    let ticks: Vec<u64> = read.checkpoints.iter().map(|c| c.tick).collect();
    assert_eq!(ticks, [10, 20, 30, 40, 50, 60]);
    assert!(read.checkpoints[5]
        .state
        .iter()
        .any(|row| row.entity == "ent_walker1" && row.field == "Walker.speed"));

    let again = harness().run_folder(scratch.path(), &Options::default());
    assert!(again.passed(), "{:?}", again.cases);
    assert_eq!(again.exit_code(), 0);
    assert_eq!(
        scratch.read("tests/replays/walk.atl"),
        golden,
        "a pass writes nothing"
    );
}

/// The golden walk at one and at four simulation threads.
const THREADS: &str = r#"//! atlas scenario 1
{
  name: "threads",
  threads: [1, 4],
  steps: [
    { id: "right", input: { action: "move", value: [1.0, 0.0] } },
    { id: "replay", golden: { file: "tests/replays/walk.atl", ticks: 60, every: 10 } },
    { id: "moved", check: { entity: "ent_walker1", field: "position.x", equals: 2.0, within: 0.000001 } },
  ],
}
"#;

#[test]
fn a_scenario_runs_at_each_thread_count_against_one_golden() {
    let scratch = project("threads", 2.0, &[("tests/walk.scenario.atl", THREADS)]);
    let blessed = harness().run_folder(scratch.path(), &bless());
    assert!(blessed.passed(), "{:?}", blessed.cases);
    let case = &blessed.cases[0];
    assert_eq!(case.ticks, 60, "the ticks of one run");
    let counts: Vec<&String> = case
        .log
        .iter()
        .filter(|l| l.starts_with("threads "))
        .collect();
    assert_eq!(counts, ["threads 1", "threads 4"], "{:?}", case.log);
    let golden = scratch.read("tests/replays/walk.atl");

    let again = harness().run_folder(scratch.path(), &Options::default());
    assert!(again.passed(), "{:?}", again.cases);
    assert_eq!(
        scratch.read("tests/replays/walk.atl"),
        golden,
        "a pass writes nothing"
    );

    // A world that moved on: the first count already fails, and the message names it.
    scratch.write("scenes/main.atl", &scene(3.0));
    let report = harness().run_folder(scratch.path(), &Options::default());
    let message = report.cases[0].message.clone().unwrap();
    assert!(message.starts_with("threads 1: "), "{message}");
    assert!(message.contains("ATL-TEST-0004"), "{message}");
}

/// A game that walks faster on every run it is set up for (each thread count is a new run): a
/// result that differs between the counts, as a game that depends on the thread count would.
fn faster_each_run() -> impl Fn(&mut Project) + 'static {
    let runs = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
    move |project: &mut Project| {
        let run = runs.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let fast = 1.0 + f64::from(run);
        project.register::<Walker>();
        project.add(System::new("walk", move |ctx| {
            let dt = ctx.dt;
            let x = ctx
                .resources
                .get::<TickInput>()
                .map_or(0.0, |input| input.vector("move")[0]);
            ctx.world
                .for_each::<(&Walker, &mut LocalTransform)>(|_, (walker, local)| {
                    local.0.translation.x += walker.speed * fast * x * dt;
                })
        }));
    }
}

#[test]
fn bless_records_with_the_first_count_and_compares_the_others() {
    let scratch = project(
        "threads-differ",
        2.0,
        &[("tests/walk.scenario.atl", THREADS)],
    );
    let harness = Harness::new(faster_each_run()).component::<Walker>();
    let report = harness.run_folder(scratch.path(), &bless());
    let message = report.cases[0].message.clone().unwrap_or_default();
    assert!(message.starts_with("threads 4: "), "{message}");
    assert!(message.contains("ATL-TEST-0004"), "{message}");
}

#[test]
fn golden_replay_divergence_names_tick_and_field() {
    let scratch = project("diverge", 2.0, &[("tests/walk.scenario.atl", GOLDEN)]);
    assert!(harness().run_folder(scratch.path(), &bless()).passed());
    // The same game walking faster: the first checkpoint already differs.
    scratch.write("scenes/main.atl", &scene(3.0));
    let report = harness().run_folder(scratch.path(), &Options::default());
    assert_eq!(report.exit_code(), 1);
    let message = report.cases[0].message.clone().unwrap();
    assert!(message.contains("ATL-TEST-0004"), "{message}");
    assert!(message.contains("diverged at tick 10"), "{message}");
    assert!(message.contains("`ent_walker1`"), "{message}");
    assert!(message.contains("Walker.speed"), "{message}");
    assert!(message.contains("is 3.0, the golden has 2.0"), "{message}");

    // A step that now asks for other checkpoints says the golden is stale.
    scratch.write("scenes/main.atl", &scene(2.0));
    scratch.write(
        "tests/walk.scenario.atl",
        &GOLDEN.replace("every: 10", "every: 20"),
    );
    let report = harness().run_folder(scratch.path(), &Options::default());
    let message = report.cases[0].message.clone().unwrap();
    assert!(message.contains("ATL-TEST-0008"), "{message}");
}

#[test]
fn json_and_junit_reports_list_every_case() {
    let failing = WALK.replace("equals: 1.0, within", "equals: 5.0, within");
    let scratch = project(
        "reports",
        2.0,
        &[
            ("tests/a_walk.scenario.atl", WALK),
            (
                "tests/b_fail.scenario.atl",
                &failing.replace("\"walk\"", "\"fail <&>\""),
            ),
            (
                "tests/c_broken.scenario.atl",
                "//! atlas scenario 1\n{ steps: [ { a: 1 } ] }\n",
            ),
            ("tests/notes.atl", "//! atlas scenario 1\n{ steps: [] }\n"),
        ],
    );
    let report: Report = harness().run_folder(scratch.path(), &Options::default());
    let names: Vec<&str> = report.cases.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        names,
        ["walk", "fail <&>", "c_broken"],
        "sorted by file; .atl alone is no scenario"
    );
    let statuses: Vec<Status> = report.cases.iter().map(|c| c.status).collect();
    assert_eq!(statuses, [Status::Passed, Status::Failed, Status::Error]);
    assert_eq!(report.exit_code(), 2);
    assert!(!report.passed());

    let json = report.to_json();
    assert!(json.contains("\"passed\": 1"), "{json}");
    assert!(json.contains("\"failed\": 1"), "{json}");
    assert!(json.contains("\"errors\": 1"), "{json}");
    for file in [
        "tests/a_walk.scenario.atl",
        "tests/b_fail.scenario.atl",
        "tests/c_broken.scenario.atl",
    ] {
        assert!(json.contains(&format!("\"file\": \"{file}\"")), "{json}");
    }
    assert!(json.contains("\"status\": \"failed\""), "{json}");

    let junit = report.to_junit();
    assert!(
        junit.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"),
        "{junit}"
    );
    assert!(
        junit.contains("<testsuite name=\"atlas test\" tests=\"3\" failures=\"1\" errors=\"1\""),
        "{junit}"
    );
    assert_eq!(junit.matches("<testcase ").count(), 3, "{junit}");
    assert!(junit.contains("name=\"fail &lt;&amp;&gt;\""), "{junit}");
    assert_eq!(junit.matches("<failure ").count(), 1, "{junit}");
    assert_eq!(junit.matches("<error ").count(), 1, "{junit}");

    let lines = report.lines();
    assert_eq!(lines.len(), 4, "{lines:?}");
    assert!(lines[0].starts_with("ok   walk"), "{lines:?}");
    assert!(lines[1].starts_with("FAIL fail <&>"), "{lines:?}");
    assert_eq!(
        lines[3],
        "atlas test: 3 cases, 1 passed, 1 failed, 1 could not run"
    );

    let filtered = harness().run_folder(
        scratch.path(),
        &Options {
            filter: Some("walk".to_owned()),
            ..Options::default()
        },
    );
    assert_eq!(filtered.cases.len(), 1);
    assert_eq!(filtered.exit_code(), 0);
}

#[test]
fn a_folder_without_tests_passes_with_no_cases() {
    let scratch = project("empty", 2.0, &[]);
    let report = harness().run_folder(scratch.path(), &Options::default());
    assert!(report.cases.is_empty());
    assert_eq!(report.exit_code(), 0);
    assert_eq!(report.lines(), ["atlas test: 0 cases"]);
}

/// The walker stands for two ticks, then walks on `move`; its place is traced every second tick.
const TRACE: &str = r#"//! atlas scenario 1
{
  trace: { file: "tests/replays/trace.atl", every: 2, fields: [ { entity: "ent_walker1", field: "position" } ] },
  steps: [
    { wait: { ticks: 2 } },
    { input: { action: "move", value: [1.0, 0.0] } },
    { wait: { ticks: 1 } },
    { wait: { ticks: 2 } },
  ],
}
"#;

#[test]
fn a_trace_records_its_fields_and_names_the_first_difference() {
    let scratch = project("trace", 2.0, &[]);
    let scenario = Scenario::from_atl("trace", TRACE).unwrap();
    let run = |options: &Options| harness().run(scratch.path(), "trace", &scenario, options);
    let message = run(&Options::default()).message.unwrap();
    assert!(message.contains("ATL-TEST-0005"), "{message}");
    let case = run(&bless());
    assert_eq!(case.status, Status::Passed, "{:?}", case.message);
    let text = scratch.read("tests/replays/trace.atl");
    // Ticks 2 and 4, and the last one; only the fields named.
    let golden = GoldenReplay::from_atl("trace", &text).unwrap();
    let ticks: Vec<u64> = golden.checkpoints.iter().map(|c| c.tick).collect();
    assert_eq!(ticks, [2, 4, 5]);
    for checkpoint in &golden.checkpoints {
        let fields: Vec<&str> = checkpoint.state.iter().map(|r| r.field.as_str()).collect();
        assert_eq!(fields, ["position.0", "position.1", "position.2"]);
    }
    assert_eq!(run(&Options::default()).status, Status::Passed);

    // A faster walker first differs at tick 4, while it walks.
    scratch.write("scenes/main.atl", &scene(3.0));
    let case = run(&Options::default());
    assert_eq!(case.status, Status::Failed);
    assert_eq!(case.ticks, 4);
    let message = case.message.unwrap();
    for part in ["ATL-TEST-0004", "tick 4", "position.0", "ent_walker1"] {
        assert!(message.contains(part), "{part}: {message}");
    }

    // A longer scenario is not the one recorded.
    let longer = Scenario::from_atl("t", &TRACE.replace("ticks: 1 }", "ticks: 3 }")).unwrap();
    let case = harness().run(scratch.path(), "t", &longer, &Options::default());
    let message = case.message.unwrap();
    assert!(message.contains("ATL-TEST-0008"), "{message}");
}

#[test]
fn a_trace_of_a_missing_entity_is_a_query_failure() {
    let scratch = project("trace-missing", 2.0, &[]);
    let text = TRACE.replace("ent_walker1", "ent_nobody1");
    let scenario = Scenario::from_atl("trace", &text).unwrap();
    let case = harness().run(scratch.path(), "trace", &scenario, &bless());
    let message = case.message.unwrap();
    assert!(message.contains("ATL-TEST-0003"), "{message}");
    assert!(message.contains("no entity"), "{message}");
    assert!(message.contains("at tick 2"), "{message}");
}

#[test]
fn a_trace_spans_golden_steps() {
    let scratch = project("trace-golden", 2.0, &[]);
    let text = TRACE.replace(
        "{ wait: { ticks: 1 } },",
        "{ golden: { file: \"tests/replays/step.atl\", ticks: 1, every: 1 } },",
    );
    let text = text.replace("every: 2,", "every: 1,");
    let scenario = Scenario::from_atl("trace", &text).unwrap();
    let run = |options: &Options| harness().run(scratch.path(), "trace", &scenario, options);
    assert_eq!(run(&bless()).status, Status::Passed);
    let recorded = scratch.read("tests/replays/trace.atl");
    let golden = GoldenReplay::from_atl("trace", &recorded).unwrap();
    let ticks: Vec<u64> = golden.checkpoints.iter().map(|c| c.tick).collect();
    assert_eq!(ticks, [1, 2, 3, 4, 5]);
    assert_eq!(run(&Options::default()).status, Status::Passed);
}

#[test]
fn engine_components_are_read_without_registration() {
    let scratch = project("engine", 2.0, &[]);
    let text = scene(2.0).replace("Walker:", "CharacterController: { radius: 0.25 }, Walker:");
    scratch.write("scenes/main.atl", &text);
    let read = |steps: &str| {
        let text = format!("//! atlas scenario 1\n{{ steps: [ {steps} ] }}\n");
        let scenario = Scenario::from_atl("engine", &text).unwrap();
        harness().run(scratch.path(), "engine", &scenario, &bless())
    };
    let case = read(
        "{ check: { entity: \"ent_walker1\", field: \"CharacterController.radius\", equals: 0.25, within: 0.001 } }, \
         { golden: { file: \"tests/replays/engine.atl\", ticks: 1, every: 1 } }",
    );
    assert_eq!(case.status, Status::Passed, "{:?}", case.message);
    // A golden step keeps comparing only the places and the registered components.
    let golden = scratch.read("tests/replays/engine.atl");
    assert!(golden.contains("Walker.speed"), "{golden}");
    assert!(!golden.contains("CharacterController."), "{golden}");
    // Without the component, the message says so.
    let case = read("{ check: { entity: \"ent_walker1\", field: \"Camera.fov_y\", equals: 3.0 } }");
    let message = case.message.unwrap();
    assert!(message.contains("has no `Camera`"), "{message}");
}

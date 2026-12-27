use std::fs;

use crate::loop_times::{parse_args, restore_interrupted, selected, Edit, Options, Timing, LOOPS};
use crate::test_support::{words, Fixture};

#[test]
fn defaults_and_every_option_parse() {
    let o = parse_args(&[]).unwrap();
    assert_eq!(
        o,
        Options {
            runs: 5,
            only: vec![],
            env: vec![],
            label: String::new(),
            json: None,
            target_dir: None,
            edit: Edit::Api
        }
    );
    let o = parse_args(&words(
        "--runs 3 --only check,test --env A=b=c --env X=1 --label nodebug --json out.jsonl --target-dir target/v --edit body",
    ))
    .unwrap();
    assert_eq!(o.runs, 3);
    assert_eq!(o.only, ["check", "test"]);
    assert_eq!(
        o.env,
        [("A".into(), "b=c".into()), ("X".into(), "1".into())]
    );
    assert_eq!(o.label, "nodebug");
    assert_eq!(o.json.as_deref(), Some("out.jsonl"));
    assert_eq!(o.target_dir.as_deref(), Some("target/v"));
    assert_eq!(o.edit, Edit::Body);
}

#[test]
fn bad_arguments_are_errors() {
    for bad in [
        "--runs",
        "--runs 0",
        "--env nokey",
        "--edit big",
        "--ci",
        "--only",
        "--bogus",
    ] {
        assert!(parse_args(&words(bad)).is_err(), "{bad}");
    }
}

#[test]
fn only_selects_loops_whose_name_contains_a_word() {
    assert_eq!(selected(&[]).len(), LOOPS.len());
    let names: Vec<&str> = selected(&words("check")).iter().map(|l| l.0).collect();
    assert_eq!(names, ["check_math", "check_sim"]);
    let names: Vec<&str> = selected(&["testlink".to_string(), "ws_test".to_string()])
        .iter()
        .map(|l| l.0)
        .collect();
    assert_eq!(
        names,
        ["testlink_sim", "testlink_math", "ws_testlink", "ws_test"]
    );
}

#[test]
fn the_edits_are_the_ones_of_the_script() {
    assert_eq!(Edit::Comment.snippet(7), "\n// loop_times 7\n");
    assert_eq!(
        Edit::Body.snippet(7),
        "\n#[allow(dead_code)]\nfn loop_times_probe() -> u64 { 7 }\n"
    );
    assert_eq!(
        Edit::Api.snippet(7),
        "\n#[doc(hidden)]\npub fn loop_times_probe() -> u64 { 7 }\n"
    );
}

fn timing(times: &[f64], load: Option<f64>) -> Timing {
    Timing {
        name: "check_math".into(),
        times: times.to_vec(),
        load,
    }
}

#[test]
fn min_median_and_max_come_from_the_runs() {
    let t = timing(&[3.0, 1.0, 2.0, 5.0, 4.0], None);
    assert_eq!((t.min(), t.median(), t.max()), (1.0, 3.0, 5.0));
    assert!(
        (timing(&[1.0, 2.0], None).median() - 2.0).abs() < 1e-9,
        "the upper middle one, like the script"
    );
}

#[test]
fn the_line_has_the_script_columns_and_flags_a_loaded_machine() {
    let quiet = timing(&[1.5, 2.25], Some(0.05)).line();
    assert_eq!(
        quiet,
        "check_math     min   1.50 s  median   2.25  max   2.25  load 5%"
    );
    assert!(timing(&[1.0], Some(0.21))
        .line()
        .ends_with("load 21% NOISY"));
    assert!(
        !timing(&[1.0], Some(0.20)).line().contains("NOISY"),
        "exactly the limit is not noisy"
    );
    assert!(timing(&[1.0], None).line().ends_with("load unknown"));
}

#[test]
fn the_json_line_is_the_dictionary_of_the_script() {
    let line = timing(&[1.5, 2.254], Some(0.5)).json_line("lbl", Some(0.25), None);
    assert_eq!(
        line,
        "{\"loop\": \"check_math\", \"min\": 1.5, \"median\": 2.254, \"max\": 2.254, \"runs\": [1.5, 2.25], \"load\": 0.5, \"label\": \"lbl\", \"load_before\": 0.25, \"load_after\": null}"
    );
}

#[test]
fn an_interrupted_run_is_restored_on_the_next_start() {
    let fixture = Fixture::new()
        .with(
            "crates/core/atlas-math/src/lib.rs",
            "// edited\npub fn probe() {}\n",
        )
        .with(
            "target/loop-times-backup/crates__core__atlas-math__src__lib.rs",
            "// original\n",
        );
    let restored = restore_interrupted(&fixture.repo());
    assert_eq!(restored, ["crates/core/atlas-math/src/lib.rs"]);
    assert_eq!(
        fs::read_to_string(fixture.root().join("crates/core/atlas-math/src/lib.rs")).unwrap(),
        "// original\n"
    );
    assert!(!fixture
        .root()
        .join("target/loop-times-backup/crates__core__atlas-math__src__lib.rs")
        .exists());
    assert!(
        restore_interrupted(&fixture.repo()).is_empty(),
        "nothing left to restore"
    );
}

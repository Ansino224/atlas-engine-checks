//! The flow of `atlas-ci bench` against a fake world: no cargo, no benchmark is run.

use std::cell::{Cell, RefCell};

use crate::bench::{execute, parse_args, select_targets, Baseline, Mode, Options, World, BASELINE};
use crate::test_support::words;
use crate::test_support::{real_repo, Fixture};

/// Divan output for one benchmark `x` of the target, in nanoseconds.
fn divan(ns: f64) -> String {
    format!("t   fastest │ slowest\n╰─ x     {ns} ns │ 9 ms\n") // lang-ignore
}

struct Fake {
    /// Nanoseconds each successive run of any target reports.
    times: RefCell<Vec<f64>>,
    load: Cell<Option<f64>>,
    runs: Cell<usize>,
}

impl Fake {
    fn new(times: &[f64], load: Option<f64>) -> Self {
        Self {
            times: RefCell::new(times.to_vec()),
            load: Cell::new(load),
            runs: Cell::new(0),
        }
    }

    fn call(
        &self,
        only: &str,
        options: &str,
    ) -> (Result<crate::report::Report, String>, String, Fixture) {
        let fixture = Fixture::new();
        let (result, out) = self.call_in(&fixture, only, options);
        (result, out, fixture)
    }

    fn call_in(
        &self,
        fixture: &Fixture,
        only: &str,
        options: &str,
    ) -> (Result<crate::report::Report, String>, String) {
        let build = |_: &str, _: &str| Ok(());
        let run = |_: &str, _: &str, _: &str| {
            let times = self.times.borrow();
            let at = self.runs.get().min(times.len() - 1);
            self.runs.set(self.runs.get() + 1);
            Ok(divan(times[at]))
        };
        let sample = |_: f64| self.load.get();
        let world = World {
            build: &build,
            run: &run,
            sample: &sample,
            machine: "test machine".to_string(),
        };
        let mut args = words(only);
        args.extend(words(options));
        let parsed = parse_args(&args).unwrap();
        let mut out = Vec::new();
        let result = execute(&fixture.repo(), &world, &parsed, &mut out);
        (result, String::from_utf8(out).unwrap())
    }
}

fn baseline_text(ns: f64, spread: f64) -> String {
    let mut base = Baseline {
        machine: Some("test machine".into()),
        ..Baseline::default()
    };
    for bench in [
        "scaling",
        "precision",
        "kernels",
        "batch",
        "ecs",
        "schedule",
        "collision",
        "spatial",
    ] {
        base.benches.insert(format!("{bench}/x"), ns);
        base.spread.insert(format!("{bench}/x"), spread);
    }
    base.render()
}

#[test]
fn arguments_parse_with_defaults() {
    let o = parse_args(&[]).unwrap();
    assert_eq!(
        o,
        Options {
            mode: Mode::Check,
            force: false,
            only: String::new(),
            runs: 3,
            priority: "normal".into(),
        }
    );
    let o = parse_args(&words(
        "--update --force --only spatial --runs 5 --priority high",
    ))
    .unwrap();
    assert!(o.mode == Mode::Update && o.force && o.runs == 5);
    assert_eq!((o.only.as_str(), o.priority.as_str()), ("spatial", "high"));
}

#[test]
fn bad_arguments_are_errors() {
    assert!(parse_args(&words("--priority urgent")).is_err());
    assert!(parse_args(&words("--runs 0")).is_err());
    assert!(parse_args(&words("--runs many")).is_err());
    assert!(parse_args(&words("--only")).is_err());
    assert!(parse_args(&words("--bogus")).is_err());
}

#[test]
fn only_matches_the_package_or_the_bench_name() {
    assert_eq!(select_targets("").len(), crate::bench::TARGETS.len());
    assert_eq!(select_targets("atlas-ui").len(), 6);
    assert_eq!(select_targets("spatial").len(), 1);
    assert_eq!(select_targets("atlas-math").len(), 3);
    assert!(select_targets("nothing").is_empty());
}

#[test]
fn the_selftest_passes() {
    let fake = Fake::new(&[1.0], None);
    let (result, out, _) = fake.call("--selftest", "");
    assert!(!result.unwrap().failed());
    assert_eq!(out, "bench parser selftest OK\n");
}

#[test]
fn a_check_within_the_limit_passes_and_a_regression_fails() {
    let fixture = Fixture::new().with(BASELINE, &baseline_text(10_000.0, 0.0));
    let ok = Fake::new(&[12_000.0], Some(0.05)).call_in(&fixture, "--only spatial --runs 2", "");
    let report = ok.0.unwrap();
    assert!(!report.failed(), "{}", ok.1);
    assert!(
        ok.1.contains("1 benchmarks, 0 regressions, 0 improvements, 0 new, machine busy up to 5%"),
        "{}",
        ok.1
    );
    let bad = Fake::new(&[13_000.0], Some(0.05)).call_in(&fixture, "--only spatial --runs 2", "");
    assert!(bad.0.unwrap().failed());
    assert!(
        bad.1
            .contains("SLOWER  spatial/x: 10000 ns -> 13000 ns (1.30x, limit 1.25x)"),
        "{}",
        bad.1
    );
}

#[test]
fn a_suspect_is_measured_again_and_the_minimum_decides() {
    let fixture = Fixture::new().with(BASELINE, &baseline_text(10_000.0, 0.0));
    // 2 runs show 13000 (suspect); the second round of 2 runs shows 10500: the minimum passes.
    let fake = Fake::new(&[13_000.0, 13_000.0, 10_500.0, 10_500.0], None);
    let (result, out) = fake.call_in(&fixture, "--only spatial --runs 2", "");
    assert!(!result.unwrap().failed(), "{out}");
    assert!(out.contains("1 suspect benchmarks, running their targets 2 more times"));
    assert_eq!(fake.runs.get(), 4);
}

#[test]
fn improvements_and_new_benchmarks_are_listed_without_failing() {
    let fixture = Fixture::new().with(BASELINE, &baseline_text(10_000.0, 0.0));
    let (result, out) =
        Fake::new(&[5_000.0], None).call_in(&fixture, "--only spatial --runs 1", "");
    assert!(!result.unwrap().failed());
    assert!(
        out.contains(
            "faster  spatial/x: 10000 ns -> 5000 ns (0.50x); update the baseline on purpose"
        ),
        "{out}"
    );
    let empty = Fixture::new().with(
        BASELINE,
        &Baseline::default()
            .render()
            .replace("{}", "{\"a/b\": 5000.0}"),
    );
    let (_, out) = Fake::new(&[5_000.0], None).call_in(&empty, "--only spatial --runs 1", "");
    assert!(
        out.contains("new     spatial/x: not in the baseline"),
        "{out}"
    );
}

#[test]
fn a_different_machine_only_warns() {
    let mut base = Baseline::parse(&baseline_text(10_000.0, 0.0)).unwrap();
    base.machine = Some("other".into());
    let fixture = Fixture::new().with(BASELINE, &base.render());
    let (result, out) =
        Fake::new(&[10_000.0], None).call_in(&fixture, "--only spatial --runs 1", "");
    assert!(!result.unwrap().failed());
    assert!(out.contains("warning: baseline is from \"other\", this machine is \"test machine\""));
}

#[test]
fn a_busy_machine_warns_on_a_check() {
    let fixture = Fixture::new().with(BASELINE, &baseline_text(10_000.0, 0.0));
    let (_, out) =
        Fake::new(&[10_000.0], Some(0.40)).call_in(&fixture, "--only spatial --runs 1", "");
    assert!(
        out.contains("warning: the machine was busy during the run (up to 40%, limit 25%)"),
        "{out}"
    );
}

#[test]
fn a_missing_baseline_cannot_be_checked() {
    let (result, _, _) = Fake::new(&[1.0], None).call("--only spatial --runs 1", "");
    assert!(result.unwrap_err().contains("no baseline"));
}

#[test]
fn update_refuses_a_busy_machine_unless_forced() {
    let (refused, _, _) =
        Fake::new(&[10_000.0], Some(0.5)).call("--update --only spatial --runs 1", "");
    assert!(refused
        .unwrap_err()
        .contains("refusing to write a baseline"));
    let (forced, out, fixture) =
        Fake::new(&[10_000.0], Some(0.5)).call("--update --force --only spatial --runs 1", "");
    assert!(!forced.unwrap().failed());
    assert!(out.contains(
        "baseline written: 1 benchmarks, 1 runs each, on test machine, machine busy up to 50%"
    ));
    assert!(fixture.repo().is_file(BASELINE));
}

#[test]
fn update_writes_the_baseline_in_the_script_format() {
    let (_, _, fixture) =
        Fake::new(&[1234.56, 1500.0], Some(0.1234)).call("--update --only spatial --runs 2", "");
    let text = fixture.repo().read_text(BASELINE).unwrap();
    assert_eq!(
        text,
        "{\n \"benches\": {\n  \"spatial/x\": 1234.6\n },\n \"load\": {\n  \"spatial\": {\n   \"after\": 0.123,\n   \"before\": 0.123\n  }\n },\n \"machine\": \"test machine\",\n \"runs\": 2,\n \"spread\": {\n  \"spatial/x\": 0.215\n },\n \"threshold\": 0.25\n}"
    );
}

#[test]
fn update_with_only_keeps_the_other_benchmarks_and_a_full_update_starts_fresh() {
    let fixture = Fixture::new().with(BASELINE, &baseline_text(10_000.0, 0.0));
    let (result, _) =
        Fake::new(&[20_000.0], None).call_in(&fixture, "--update --only spatial --runs 1", "");
    assert!(!result.unwrap().failed());
    let kept = Baseline::parse(&fixture.repo().read_text(BASELINE).unwrap()).unwrap();
    assert_eq!(kept.benches.len(), 8, "the other seven stay");
    assert!((kept.benches["spatial/x"] - 20_000.0).abs() < 1e-9);
    assert!((kept.benches["ecs/x"] - 10_000.0).abs() < 1e-9);
    // without --only every target is measured and nothing old survives
    let fixture = Fixture::new().with(
        BASELINE,
        &baseline_text(10_000.0, 0.0).replace("scaling/x", "gone/x"),
    );
    let (_, _) = Fake::new(&[20_000.0], None).call_in(&fixture, "--update --runs 1", "");
    let fresh = Baseline::parse(&fixture.repo().read_text(BASELINE).unwrap()).unwrap();
    assert!(!fresh.benches.contains_key("gone/x"));
    assert_eq!(fresh.benches.len(), crate::bench::TARGETS.len());
}

#[test]
fn the_self_check_calls_a_quiet_machine_quiet() {
    // two runs 2 percent apart on a quiet machine
    let fake = Fake::new(&[100_000.0, 102_000.0], Some(0.05));
    let (result, out, _) = fake.call("--self-check", "");
    let report = result.unwrap();
    assert!(
        out.contains("verdict: quiet, a baseline taken now is trustworthy"),
        "{out}"
    );
    assert_eq!(report.exit_code(), 0);
    let noisy = Fake::new(&[100_000.0, 150_000.0], Some(0.05));
    let (result, out, _) = noisy.call("--self-check", "");
    assert!(out.contains("verdict: NOT quiet"), "{out}");
    assert_eq!(result.unwrap().exit_code(), 2);
    let busy = Fake::new(&[100_000.0, 100_000.0], Some(0.9));
    assert_eq!(
        busy.call("--self-check", "").0.unwrap().exit_code(),
        2,
        "a busy machine is never quiet"
    );
}

/// A check of the `flat` target whose divan output has two size series: `flatten` (a known
/// superlinear series) and `parse`, with the times of `parse` given.
fn ratio_flow(parse_small: &str, parse_large: &str) -> (bool, String) {
    let output = format!(
        "flat   fastest │ slowest\n├─ flatten\n│  ├─ 1000      1 ms │ 9 ms\n│  ╰─ 10000     100 ms │ 9 ms\n╰─ parse\n   ├─ 1000      {parse_small} │ 9 ms\n   ╰─ 10000     {parse_large} │ 9 ms\n" // lang-ignore
    );
    let build = |_: &str, _: &str| Ok(());
    let run = |_: &str, _: &str, _: &str| Ok(output.clone());
    let sample = |_: f64| Some(0.05);
    let world = World {
        build: &build,
        run: &run,
        sample: &sample,
        machine: "test machine".to_string(),
    };
    let fixture = Fixture::new().with(BASELINE, &baseline_text(10_000.0, 0.0));
    let mut out = Vec::new();
    let options = parse_args(&words("--only flat --runs 1")).unwrap();
    let report = execute(&fixture.repo(), &world, &options, &mut out).unwrap();
    (report.failed(), String::from_utf8(out).unwrap())
}

#[test]
fn a_steeper_series_fails_the_check() {
    // Flatten (100x for 10x the items) is no longer a known exception since AP-21 was fixed.
    let (failed, out) = ratio_flow("1 ms", "10 ms");
    assert!(failed, "linear parse, steep flatten: {out}");
    assert!(
        out.contains(
            "STEEPER flat/flatten: 1000 -> 10000 items (10x) took 100.0x the time (limit 15.0x)"
        ),
        "{out}"
    );
    assert!(!out.contains("STEEPER flat/parse"), "{out}");
    let (failed, out) = ratio_flow("1 ms", "100 ms");
    assert!(failed, "{out}");
    assert!(
        out.contains(
            "STEEPER flat/parse: 1000 -> 10000 items (10x) took 100.0x the time (limit 15.0x)"
        ),
        "{out}"
    );
}

#[test]
fn baseline_has_all_declared_bench_groups() {
    let base = Baseline::parse(&real_repo().read_text(BASELINE).unwrap()).unwrap();
    for (package, bench) in crate::bench::TARGETS {
        let prefix = format!("{bench}/");
        assert!(
            base.benches.keys().any(|k| k.starts_with(&prefix)),
            "{package}/{bench} is a target of the gate and has no key in {BASELINE}"
        );
    }
    // Every series the ratio check reads has at least two sizes in the baseline.
    for series in crate::bench_logic::SCALING_SERIES {
        let sizes = base
            .benches
            .keys()
            .filter(|k| {
                k.strip_prefix(series)
                    .and_then(|rest| rest.strip_prefix('/'))
                    .is_some_and(|size| size.parse::<u64>().is_ok())
            })
            .count();
        assert!(sizes >= 2, "the series {series} has {sizes} sizes");
    }
}

#[test]
fn the_real_baseline_reads_and_writes_back_identically() {
    let text = real_repo().read_text(BASELINE).unwrap();
    let base = Baseline::parse(&text).unwrap();
    assert!(!base.benches.is_empty());
    let rendered = base.render();
    let expected = text.trim_end_matches('\n');
    let at = rendered
        .bytes()
        .zip(expected.bytes())
        .position(|(a, b)| a != b)
        .unwrap_or(rendered.len().min(expected.len()));
    assert!(
        rendered == expected,
        "first difference at {at}: {:?} against {:?}",
        &rendered[at.saturating_sub(40)..(at + 40).min(rendered.len())],
        &expected[at.saturating_sub(40)..(at + 40).min(expected.len())]
    );
}

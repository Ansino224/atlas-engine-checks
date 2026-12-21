//! The tests of `scripts/test_bench.py`, ported one by one, plus the boundaries of every
//! threshold of the gate (a gate that is off by one comparison passes quietly).

use crate::bench_logic::{
    allowed, busy_too_much, compare, is_noisy, limit, merge_runs, parse, self_check_report,
    superlinear, suspects_of, to_ns, Run, FLOOR_NS, HEAVY_NS, HEAVY_THRESHOLD, LOAD_MAX, NOISE_CAP,
    RATIO_SLACK, THRESHOLD,
};
use crate::machine_load::{busy_between, fmt};

fn run(pairs: &[(&str, f64)]) -> Run {
    pairs.iter().map(|(k, v)| ((*k).to_string(), *v)).collect()
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

// ---- Ratio check (superlinear growth within one run) ----

#[test]
fn ratio_check_flags_quadratic_growth() {
    // 10x the items taking 100x the time, then 10x more taking 100x more.
    let current = run(&[
        ("flat/flatten/1000", 1e6),
        ("flat/flatten/10000", 1e8),
        ("flat/flatten/100000", 1e10),
        ("other/x/1000", 1e6),
    ]);
    let found = superlinear(&current, &["flat/flatten"]);
    assert_eq!(found.len(), 2, "{found:?}");
    let first = &found[0];
    assert_eq!(first.series, "flat/flatten");
    assert_eq!((first.from, first.to), (1_000, 10_000));
    assert!(close(first.size_ratio, 10.0));
    assert!(close(first.time_ratio, 100.0));
    // Sizes whose text order differs from their numeric order are still compared in size order.
    let text_order = run(&[("x/y/20000", 1e6), ("x/y/100000", 1e8)]);
    assert_eq!(superlinear(&text_order, &["x/y"]).len(), 1);
    // The boundary: exactly the slack times the size ratio passes, just over it is flagged.
    let edge = |t: f64| run(&[("s/f/100", 1e5), ("s/f/1000", t)]);
    assert_eq!(
        superlinear(&edge(1e5 * 10.0 * RATIO_SLACK), &["s/f"]).len(),
        0
    );
    assert_eq!(
        superlinear(&edge(1e5 * 10.0 * RATIO_SLACK * 1.001), &["s/f"]).len(),
        1
    );
}

#[test]
fn ratio_check_passes_linear_growth() {
    let current = run(&[
        ("hierarchy/propagate_tree/10000", 1e6),
        ("hierarchy/propagate_tree/100000", 1.1e7),
        ("hierarchy/propagate_tree/1000000", 1.3e8),
    ]);
    assert!(superlinear(&current, &["hierarchy/propagate_tree"]).is_empty());
    // A series that is not declared is not read, and a size under the floor is not compared.
    let quadratic = run(&[("x/y/10", 1e5), ("x/y/100", 1e7)]);
    assert!(superlinear(&quadratic, &[]).is_empty());
    let tiny = run(&[("x/y/10", FLOOR_NS / 10.0), ("x/y/100", FLOOR_NS * 10.0)]);
    assert!(superlinear(&tiny, &["x/y"]).is_empty());
    // Sizes are compared as numbers, not as text ("100000" sorts before "20000" as text).
    let numeric = run(&[("x/y/20000", 2e6), ("x/y/100000", 1e7)]);
    assert!(superlinear(&numeric, &["x/y"]).is_empty());
    // A prefix of another series name is not that series.
    let longer = run(&[("x/yz/10", 1e5), ("x/yz/100", 1e7)]);
    assert!(superlinear(&longer, &["x/y"]).is_empty());
}

// ---- MergeRuns ----

#[test]
fn minimum_and_spread() {
    let (best, spread) = merge_runs(&[
        run(&[("a", 100.0), ("b", 50.0)]),
        run(&[("a", 130.0), ("b", 50.0)]),
        run(&[("a", 110.0)]),
    ]);
    assert_eq!(best, run(&[("a", 100.0), ("b", 50.0)]));
    assert!(close(spread["a"], 0.30));
    assert!(close(spread["b"], 0.0));
}

#[test]
fn a_single_run_has_no_spread() {
    let (best, spread) = merge_runs(&[run(&[("a", 100.0)])]);
    assert_eq!((best["a"], spread["a"]), (100.0, 0.0));
}

#[test]
fn zero_samples_are_ignored() {
    let (best, _) = merge_runs(&[run(&[("a", 0.0)]), run(&[("a", 80.0)])]);
    assert!(close(best["a"], 80.0));
    let (best, spread) = merge_runs(&[run(&[("z", 0.0)])]);
    assert!(
        best.is_empty() && spread.is_empty(),
        "only zeros: not measured"
    );
}

// ---- Allowed ----

#[test]
fn a_quiet_benchmark_keeps_the_plain_threshold() {
    assert!(close(allowed(10_000.0, 0.02, 0.03), THRESHOLD));
    assert!(close(allowed(50e6, 0.02, 0.0), HEAVY_THRESHOLD));
}

#[test]
fn a_noisy_benchmark_gets_three_times_its_spread() {
    assert!(close(allowed(10_000.0, 0.20, 0.0), 0.60));
    assert!(
        close(allowed(10_000.0, 0.0, 0.20), 0.60),
        "the baseline's spread counts too"
    );
}

#[test]
fn the_noise_allowance_is_capped() {
    assert!(close(allowed(10_000.0, 0.9, 0.0), NOISE_CAP));
    assert!(close(allowed(10_000.0, 0.0, 5.0), NOISE_CAP));
}

#[test]
fn noise_is_detected_only_above_the_plain_limit() {
    assert!(!is_noisy(10_000.0, 0.05, 0.0));
    assert!(is_noisy(10_000.0, 0.20, 0.0));
    // 3 x 0.0833.. is just over 0.25; 3 x 0.08 is under it.
    assert!(is_noisy(10_000.0, 0.0834, 0.0));
    assert!(!is_noisy(10_000.0, 0.08, 0.0));
}

#[test]
fn the_heavy_threshold_starts_at_ten_milliseconds_inclusive() {
    assert!(close(limit(HEAVY_NS), HEAVY_THRESHOLD));
    assert!(close(limit(HEAVY_NS - 1.0), THRESHOLD));
}

// ---- Compare ----

fn base() -> Run {
    run(&[
        ("q", 10_000.0),
        ("n", 10_000.0),
        ("tiny", 100.0),
        ("gone", 5_000.0),
    ])
}

#[test]
fn regression_noise_and_floor() {
    let current = run(&[
        ("q", 14_000.0),
        ("n", 14_000.0),
        ("tiny", 900.0),
        ("fresh", 1.0),
    ]);
    let result = compare(
        &current,
        &run(&[("q", 0.02), ("n", 0.30)]),
        &base(),
        &Run::new(),
    );
    let worse: Vec<&str> = result.worse.iter().map(|w| w.0.as_str()).collect();
    assert_eq!(worse, ["q"], "1.4x over the 1.25x limit; n has limit 1.9x");
    assert_eq!(result.new, ["fresh"]);
    let noisy: Vec<&str> = result.noisy.iter().map(|n| n.0.as_str()).collect();
    assert_eq!(noisy, ["n"]);
    assert!(
        result.better.is_empty(),
        "tiny is under the floor and never gated"
    );
}

#[test]
fn an_improvement_is_reported_and_is_not_a_regression() {
    let result = compare(&run(&[("q", 5_000.0)]), &Run::new(), &base(), &Run::new());
    assert!(result.worse.is_empty());
    assert_eq!(result.better.len(), 1);
    assert_eq!(result.better[0].0, "q");
}

#[test]
fn the_regression_boundary_is_strictly_above_the_limit() {
    // limit 25 percent: exactly 1.25x passes, 1.2501x fails
    let at = compare(&run(&[("q", 12_500.0)]), &Run::new(), &base(), &Run::new());
    assert!(at.worse.is_empty());
    let over = compare(&run(&[("q", 12_501.0)]), &Run::new(), &base(), &Run::new());
    assert_eq!(over.worse.len(), 1);
}

#[test]
fn the_improvement_boundary_uses_the_plain_threshold_not_the_noise_limit() {
    // exactly 0.75x is not "faster"; 0.7499x is, even for a noisy benchmark
    let at = compare(&run(&[("q", 7_500.0)]), &Run::new(), &base(), &Run::new());
    assert!(at.better.is_empty());
    let under = compare(
        &run(&[("q", 7_499.0)]),
        &run(&[("q", 0.5)]),
        &base(),
        &Run::new(),
    );
    assert_eq!(under.better.len(), 1);
}

#[test]
fn the_floor_is_exclusive_below_two_microseconds() {
    let base = run(&[("a", FLOOR_NS - 1.0), ("b", FLOOR_NS)]);
    let current = run(&[("a", 1e9), ("b", 1e9)]);
    let result = compare(&current, &Run::new(), &base, &Run::new());
    let worse: Vec<&str> = result.worse.iter().map(|w| w.0.as_str()).collect();
    assert_eq!(worse, ["b"]);
}

#[test]
fn the_baseline_spread_raises_the_limit_of_the_comparison() {
    let result = compare(
        &run(&[("q", 15_000.0)]),
        &Run::new(),
        &base(),
        &run(&[("q", 0.30)]),
    );
    assert!(
        result.worse.is_empty(),
        "limit 0.9 from the baseline spread"
    );
}

#[test]
fn suspects_are_the_regressions_only() {
    let suspects = suspects_of(
        &run(&[("q", 14_000.0), ("n", 10_000.0)]),
        &Run::new(),
        &base(),
        &Run::new(),
    );
    assert_eq!(suspects.into_iter().collect::<Vec<_>>(), ["q"]);
}

// ---- Load ----

#[test]
fn busy_is_any_known_load_over_the_maximum() {
    assert!(busy_too_much(&[Some(0.1), Some(0.5)], LOAD_MAX));
    assert!(!busy_too_much(&[Some(0.1), None, Some(0.2)], LOAD_MAX));
    assert!(!busy_too_much(&[], LOAD_MAX));
    assert!(
        !busy_too_much(&[Some(LOAD_MAX)], LOAD_MAX),
        "exactly the maximum is not over it"
    );
}

#[test]
fn busy_between_ticks() {
    // idle, kernel (includes idle), user: 100 ticks total, 40 idle
    assert!(close(
        busy_between(Some((0, 0, 0)), Some((40, 60, 40))).unwrap(),
        0.6
    ));
    assert_eq!(busy_between(None, Some((1, 1, 1))), None);
    assert_eq!(busy_between(Some((1, 1, 1)), Some((1, 1, 1))), None);
}

#[test]
fn the_load_is_formatted_as_a_percentage() {
    assert_eq!(fmt(Some(0.256)), "26%");
    assert_eq!(fmt(None), "unknown");
}

// ---- SelfCheck ----

#[test]
fn the_self_check_report_gives_median_and_worst() {
    let (median, worst) = self_check_report(
        &run(&[
            ("a", 100_000.0),
            ("b", 100_000.0),
            ("c", 100_000.0),
            ("tiny", 10.0),
        ]),
        &run(&[
            ("a", 100_000.0),
            ("b", 110_000.0),
            ("c", 150_000.0),
            ("tiny", 99.0),
        ]),
    )
    .unwrap();
    assert!(close(median, 0.10));
    assert!(close(worst, 0.50));
}

#[test]
fn nothing_comparable_gives_no_report() {
    assert_eq!(
        self_check_report(&run(&[("a", 10.0)]), &run(&[("a", 12.0)])),
        None
    );
}

// ---- Parser ----

#[test]
fn a_divan_sample_is_parsed() {
    let out = "x   fastest │ slowest │ median │ mean │ samples │ iters\n\
├─ one     1.5 µs │ 2 µs │ 2 µs │ 2 µs │ 100 │ 100\n\
╰─ two     3 ms   │ 4 ms │ 4 ms │ 4 ms │ 100 │ 100\n"; // lang-ignore
    assert_eq!(parse(out, "x"), run(&[("x/one", 1500.0), ("x/two", 3e6)]));
}

#[test]
fn the_nested_sample_of_the_script_selftest_is_parsed() {
    let sample = "Timer precision: 100 ns\n\
schedule                            fastest       │ slowest       │ median        │ mean          │ samples │ iters\n\
├─ parallel                                       │               │               │               │         │\n\
│  ├─ 10                            799.8 ns      │ 81.49 µs      │ 999.8 ns      │ 1.791 µs      │ 100     │ 100\n\
│  ╰─ 1000                          37.89 µs      │ 12.2 ms       │ 71.84 µs      │ 192.1 µs      │ 100     │ 100\n\
╰─ move_one_million_entities        1.985 ms      │ 6.239 ms      │ 2.7 ms        │ 2.896 ms      │ 100     │ 100\n"; // lang-ignore
    let got = parse(sample, "schedule");
    assert_eq!(got.len(), 3, "{got:?}");
    assert!(close(got["schedule/parallel/10"], 799.8));
    assert!(close(got["schedule/parallel/1000"], 37_890.0));
    assert!(close(
        got["schedule/move_one_million_entities"],
        1_985_000.0
    ));
}

#[test]
fn units_convert_and_nonsense_is_not_a_time() {
    assert_eq!(to_ns("12.2 ms"), Some(12.2e6));
    assert_eq!(to_ns("3 s"), Some(3e9));
    assert_eq!(to_ns("5 us"), Some(5e3));
    assert_eq!(to_ns("7ns"), Some(7.0));
    assert_eq!(to_ns("nonsense"), None);
    assert_eq!(to_ns("12 parsecs"), None);
    assert_eq!(to_ns("1.2.3 ns"), None);
    assert_eq!(to_ns(""), None);
}

#[test]
fn noise_exactly_at_the_limit_is_not_noisy() {
    // 3 x (0.25 / 3) is exactly 0.25 in floating point: the limit itself is not above the limit.
    assert!(!is_noisy(10_000.0, 0.25 / 3.0, 0.0));
}

#[test]
fn the_self_check_counts_a_benchmark_exactly_at_the_floor() {
    let (median, worst) =
        self_check_report(&run(&[("a", FLOOR_NS)]), &run(&[("a", FLOOR_NS * 1.1)])).unwrap();
    assert!(close(median, 0.1) && close(worst, 0.1));
}

#[test]
fn ratio_check_passes_flat_flatten_without_known_exception() {
    use crate::bench_logic::{KNOWN_SUPERLINEAR, SCALING_SERIES};
    // AP-21 and AP-27 are fixed: their series are checked like any other.
    for series in ["flat/flatten", "snapshot/restore"] {
        assert!(SCALING_SERIES.contains(&series), "{series} is not checked");
        assert!(
            KNOWN_SUPERLINEAR.iter().all(|(s, _)| *s != series),
            "{series} is still a known exception"
        );
    }
    // The committed baseline passes the ratio check on every series, at three sizes for these.
    let text = crate::test_support::real_repo()
        .read_text(crate::bench::BASELINE)
        .unwrap();
    let base = crate::bench::Baseline::parse(&text).unwrap();
    let steep = superlinear(&base.benches, &SCALING_SERIES);
    assert!(steep.is_empty(), "{steep:?}");
    for key in ["flat/flatten/100000", "snapshot/restore/1000000"] {
        assert!(base.benches.contains_key(key), "{key} has no baseline row");
    }
}

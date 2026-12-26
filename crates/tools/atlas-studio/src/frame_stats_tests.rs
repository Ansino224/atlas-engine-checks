//! The percentiles and late frames of `--stats`.

use std::time::Duration;

use super::{late, Series};

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn series(values: &[u64]) -> Series {
    let mut s = Series::default();
    for v in values {
        s.push(ms(*v));
    }
    s
}

#[test]
fn quantiles_are_nearest_rank() {
    // 1..=100 ms in a shuffled order: the p-th percentile is p ms.
    let values: Vec<u64> = (1..=100).map(|i| (i * 37) % 100 + 1).collect();
    let s = series(&values);
    assert_eq!(s.quantile(0.0), ms(1));
    assert_eq!(s.quantile(0.5), ms(50));
    assert_eq!(s.quantile(0.95), ms(95));
    assert_eq!(s.quantile(0.99), ms(99));
    assert_eq!(s.quantile(1.0), ms(100));
    // One sample is every quantile; none is zero.
    assert_eq!(series(&[7]).quantile(0.5), ms(7));
    assert_eq!(series(&[7]).quantile(0.99), ms(7));
    assert_eq!(Series::default().quantile(0.5), Duration::ZERO);
}

#[test]
fn late_frames_are_those_past_one_and_a_half_periods() {
    let period = ms(16);
    // 24 ms is exactly 1.5 periods: not late; 25 is.
    let s = series(&[16, 17, 24, 25, 33, 100]);
    assert_eq!(late(&s, period), 3);
    assert_eq!(late(&Series::default(), period), 0);
}

#[test]
fn line_names_the_percentiles() {
    let s = series(&[1, 2, 3, 4]);
    let line = s.line("work");
    assert_eq!(line, "work p50 2.000 p95 4.000 p99 4.000 max 4.000 ms (4)");
    assert_eq!(Series::default().line("latency"), "latency none");
}

#[test]
fn play_is_timed_from_its_ask_to_its_first_picture() {
    use super::PlayWatch;
    let t0 = std::time::Instant::now();
    let at = |n| t0 + ms(n);
    let mut w = PlayWatch::default();
    assert_eq!(w.step(false, 0, at(0), at(1)), None, "nothing asked");
    // Asked at 10 (the input's time), the copy and the launch take frames, a picture at 900.
    assert_eq!(w.step(true, 0, at(10), at(12)), None);
    assert_eq!(w.step(true, 0, at(20), at(22)), None);
    assert_eq!(w.step(true, 1, at(900), at(905)), Some(ms(895)));
    // Later pictures of the same run are not timed.
    assert_eq!(w.step(true, 2, at(920), at(925)), None);
    // Stopped, then asked again: timed again.
    assert_eq!(w.step(false, 2, at(950), at(951)), None);
    assert_eq!(w.step(true, 2, at(1000), at(1001)), None);
    assert_eq!(w.step(true, 3, at(1500), at(1510)), Some(ms(510)));
    // A run that ends before a picture is forgotten.
    let mut w = PlayWatch::default();
    w.step(true, 5, at(0), at(1));
    assert_eq!(w.step(false, 5, at(2), at(3)), None);
    assert_eq!(w, PlayWatch::Idle);
}

/// T-167: no frame's work over 50 ms, counted by `--stats`.
#[test]
fn stats_count_the_frames_over_50_ms() {
    let stats = super::Stats {
        work: series(&[3, 49, 50, 51, 120]),
        ..super::Stats::default()
    };
    let line = stats.spread(ms(16));
    assert!(
        line.contains("max 120.000 ms (5), over 50 ms 2; "),
        "{line}"
    );
    let none = super::Stats::default().spread(ms(16));
    assert!(none.starts_with("work none, over 50 ms 0; "), "{none}");
}

/// The white parts of a resize: `--stats` tells the sizes that came, the late ones and the frames
/// of a new size that were not shown.
#[test]
fn stats_tell_the_sizes_of_a_resize_only_when_there_were_some() {
    let stats = super::Stats {
        unshown: 2,
        ..super::Stats::default()
    };
    assert_eq!(
        stats.resizes((120, 3)).as_deref(),
        Some("resize: 120 sizes, 3 late, 2 not shown")
    );
    assert_eq!(stats.resizes((0, 0)), None);
    assert_eq!(stats.keep_spread().unshown, 2, "kept past the script");
}

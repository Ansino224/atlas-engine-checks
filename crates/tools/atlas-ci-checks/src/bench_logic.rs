//! The pure part of the benchmark gate (formerly the top half of `scripts/bench.py`): reading divan
//! output, merging runs, the per-benchmark limit with its noise allowance, the comparison with the
//! baseline, the load rule and the self-check report. Nothing here starts a process, so the exact
//! semantics are unit tested (`bench_logic_tests.rs`, the ported `test_bench.py`).
//!
//! The gate in one paragraph: the *fastest* sample of every benchmark (other work on the machine only
//! ever makes a run slower) is compared with the baseline. A benchmark may get `THRESHOLD` (25
//! percent) slower, or `HEAVY_THRESHOLD` (50 percent) when its baseline is 10 ms or more (memory
//! bound, measured 40 percent apart on one machine), or three times its observed spread when that is
//! larger, at most `NOISE_CAP` (100 percent). Benchmarks under 2 microseconds are listed but not
//! gated (the timer has a precision of 100 ns). Within one run, the ratio check fails a size
//! series whose time grows more than `RATIO_SLACK` times its size (a quadratic step), unless the
//! series is listed as a known finding.

use std::collections::{BTreeMap, BTreeSet};

/// Plain allowed slowdown (25 percent).
pub const THRESHOLD: f64 = 0.25; // fixed: the audit's gate
/// Benchmarks whose baseline is under this many nanoseconds are not gated.
pub const FLOOR_NS: f64 = 2000.0; // fixed: the timer has a precision of 100 ns
/// Memory-bound benchmarks above this many nanoseconds (10 ms) get the heavy threshold.
pub const HEAVY_NS: f64 = 10e6; // fixed: measured 40 percent between runs above 10 ms
/// Allowed slowdown of a heavy benchmark (50 percent).
pub const HEAVY_THRESHOLD: f64 = 0.50; // fixed: see HEAVY_NS
/// A noisy benchmark may be this many times its spread slower.
pub const NOISE_FACTOR: f64 = 3.0; // fixed: the audit's gate
/// The limit never exceeds this (100 percent): noisier than that proves nothing.
pub const NOISE_CAP: f64 = 1.0; // fixed: the audit's gate
/// Machine busy fraction above which a baseline is refused and a check warns.
pub const LOAD_MAX: f64 = 0.25; // fixed: the audit's gate

/// The ratio check: the time of a size may grow up to this many times the size ratio (10 times
/// the items may take 15 times the time), within one run.
pub const RATIO_SLACK: f64 = 1.5; // fixed: the performance audit's gate (AP-36)
/// The benchmarks whose last name part is a size and whose growth is checked: the name up to the
/// size. A series grows linearly by design; one that does not is a finding.
pub const SCALING_SERIES: [&str; 7] = [
    "flat/parse",
    "flat/flatten",
    "flat/spawn_propagate",
    "snapshot/restore",
    "hierarchy/propagate_tree",
    "collision/step_grid",
    "collision/step_bvh",
]; // fixed: the size series of the gated benchmarks
/// Series known to grow faster than linear, with the entry that holds the cause: reported, not
/// failed. The package that fixes the cause removes the line (AP-21 and AP-27 were fixed on
/// 2026-11-28, so none is open).
pub const KNOWN_SUPERLINEAR: [(&str, &str); 0] = []; // fixed: open findings

/// Fastest sample per full benchmark name.
pub type Run = BTreeMap<String, f64>;

/// One step of a series that grew faster than its size allows.
#[derive(Debug, Clone, PartialEq)]
pub struct Growth {
    /// The series (the name up to the size).
    pub series: String,
    /// The smaller size.
    pub from: u64,
    /// The larger size.
    pub to: u64,
    /// `to / from`.
    pub size_ratio: f64,
    /// Time at `to` over time at `from`.
    pub time_ratio: f64,
}

/// The steps of the `series` whose time grew more than `RATIO_SLACK` times their size, comparing
/// each size with the next larger one of the same run. Times under `FLOOR_NS` are not compared.
pub fn superlinear(run: &Run, series: &[&str]) -> Vec<Growth> {
    let mut found = Vec::new();
    for name in series {
        let mut points: Vec<(u64, f64)> = run
            .iter()
            .filter_map(|(key, ns)| {
                let size = key.strip_prefix(name)?.strip_prefix('/')?.parse().ok()?;
                (*ns >= FLOOR_NS).then_some((size, *ns))
            })
            .collect();
        points.sort_by_key(|(size, _)| *size);
        for pair in points.windows(2) {
            let ((from, a), (to, b)) = (pair[0], pair[1]);
            if from == 0 {
                continue;
            }
            let size_ratio = to as f64 / from as f64;
            let time_ratio = b / a;
            if time_ratio > size_ratio * RATIO_SLACK {
                found.push(Growth {
                    series: (*name).to_string(),
                    from,
                    to,
                    size_ratio,
                    time_ratio,
                });
            }
        }
    }
    found
}

/// One comparison entry: name, baseline ns, now ns, ratio, allowed slowdown.
pub type Entry = (String, f64, f64, f64, f64);

/// The comparison result.
#[derive(Debug, Default, PartialEq)]
pub struct Comparison {
    /// More than the limit slower.
    pub worse: Vec<Entry>,
    /// More than `THRESHOLD` faster.
    pub better: Vec<Entry>,
    /// Not in the baseline.
    pub new: Vec<String>,
    /// Benchmarks whose spread raised the limit above the plain threshold: name and the spread.
    pub noisy: Vec<(String, f64)>,
}

/// The plain limit for a baseline value.
pub fn limit(base_ns: f64) -> f64 {
    if base_ns >= HEAVY_NS {
        HEAVY_THRESHOLD
    } else {
        THRESHOLD
    }
}

/// Nanoseconds from divan's text (`12.2 ms`), `None` when it is not a number with a unit.
pub fn to_ns(text: &str) -> Option<f64> {
    let text = text.trim();
    let split = text
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(split);
    if number.is_empty() {
        return None;
    }
    let scale = match unit.trim() {
        "ns" => 1.0,
        "µs" | "us" => 1e3, // lang-ignore
        "ms" => 1e6,
        "s" => 1e9,
        _ => return None,
    };
    number.parse::<f64>().ok().map(|n| n * scale)
}

/// Splits at runs of two or more whitespace characters (Python's `re.split(r'\s{2,}', text)`).
fn split_wide(text: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut pending = String::new();
    for c in text.chars() {
        if c.is_whitespace() {
            pending.push(c);
        } else {
            if pending.chars().count() >= 2 {
                parts.push(std::mem::take(&mut current));
            } else {
                current.push_str(&pending);
            }
            pending.clear();
            current.push(c);
        }
    }
    if pending.chars().count() >= 2 {
        parts.push(std::mem::take(&mut current));
        parts.push(String::new());
    } else {
        current.push_str(&pending);
        parts.push(current);
    }
    parts
}

/// Fastest nanoseconds per full name from divan's tree output; `target` starts every name.
pub fn parse(output: &str, target: &str) -> Run {
    let mut results = Run::new();
    let mut stack: BTreeMap<usize, String> = BTreeMap::new();
    for line in output.lines() {
        if !line.contains(['│', '├', '╰']) {
            // lang-ignore
            continue;
        }
        let chars: Vec<char> = line.chars().collect();
        let Some(start) = chars
            .iter()
            .position(|c| c.is_ascii_alphanumeric() || *c == '_')
        else {
            continue;
        };
        let depth = start / 3; // fixed: the tree draws three characters per level
        if depth == 0 {
            continue; // the header line with the target name
        }
        let rest: String = chars[start..].iter().collect();
        let head = rest.split('│').next().unwrap_or("").trim().to_string(); // lang-ignore
        let parts = split_wide(&head);
        let name = parts.first().map_or("", |p| p.trim()).to_string();
        stack.insert(depth, name);
        stack.retain(|k, _| *k <= depth);
        let Some(fastest) = parts.get(1).and_then(|p| to_ns(p)) else {
            continue;
        };
        let names: Vec<&str> = stack.values().map(String::as_str).collect();
        results.insert(format!("{target}/{}", names.join("/")), fastest);
    }
    results
}

/// The best (minimum) sample and the spread `(max - min) / min` of every name over the runs that
/// measured it; zero samples are ignored.
pub fn merge_runs(runs: &[Run]) -> (Run, Run) {
    let names: BTreeSet<&String> = runs.iter().flat_map(BTreeMap::keys).collect();
    let (mut best, mut spread) = (Run::new(), Run::new());
    for name in names {
        let values: Vec<f64> = runs
            .iter()
            .filter_map(|r| r.get(name).copied())
            .filter(|v| *v > 0.0)
            .collect();
        let Some(min) = values.iter().copied().reduce(f64::min) else {
            continue;
        };
        let max = values.iter().copied().fold(f64::MIN, f64::max);
        best.insert(name.clone(), min);
        spread.insert(name.clone(), (max - min) / min);
    }
    (best, spread)
}

/// The allowed slowdown (0.25 is 25 percent): the larger of the plain limit and three times the
/// larger observed spread, at most `NOISE_CAP`.
pub fn allowed(base_ns: f64, spread_now: f64, spread_base: f64) -> f64 {
    let noise = NOISE_FACTOR * spread_now.max(spread_base);
    NOISE_CAP.min(limit(base_ns).max(noise))
}

/// True when the observed spread raised the limit above the plain threshold.
pub fn is_noisy(base_ns: f64, spread_now: f64, spread_base: f64) -> bool {
    NOISE_FACTOR * spread_now.max(spread_base) > limit(base_ns)
}

/// Compares this run with the baseline.
pub fn compare(current: &Run, spread_now: &Run, base: &Run, spread_base: &Run) -> Comparison {
    let mut out = Comparison::default();
    for (name, now) in current {
        let Some(&b) = base.get(name) else {
            out.new.push(name.clone());
            continue;
        };
        if b < FLOOR_NS {
            continue;
        }
        let sn = spread_now.get(name).copied().unwrap_or(0.0);
        let sb = spread_base.get(name).copied().unwrap_or(0.0);
        let lim = allowed(b, sn, sb);
        let ratio = now / b;
        if is_noisy(b, sn, sb) {
            out.noisy.push((name.clone(), sn.max(sb)));
        }
        if ratio > 1.0 + lim {
            out.worse.push((name.clone(), b, *now, ratio, lim));
        } else if ratio < 1.0 - THRESHOLD {
            out.better.push((name.clone(), b, *now, ratio, lim));
        }
    }
    out
}

/// The names that look slower than their limit.
pub fn suspects_of(
    current: &Run,
    spread_now: &Run,
    base: &Run,
    spread_base: &Run,
) -> BTreeSet<String> {
    compare(current, spread_now, base, spread_base)
        .worse
        .into_iter()
        .map(|entry| entry.0)
        .collect()
}

/// True when any known load is over `maximum` (unknown loads are ignored).
pub fn busy_too_much(loads: &[Option<f64>], maximum: f64) -> bool {
    loads.iter().flatten().any(|load| *load > maximum)
}

/// Run-to-run difference of two runs: the median and the maximum of `|a - b| / min(a, b)` over the
/// benchmarks both measured at `FLOOR_NS` or more; `None` when there are none.
pub fn self_check_report(first: &Run, second: &Run) -> Option<(f64, f64)> {
    let mut diffs: Vec<f64> = first
        .iter()
        .filter_map(|(k, a)| second.get(k).map(|b| (*a, *b)))
        .filter(|(a, b)| a.min(*b) >= FLOOR_NS)
        .map(|(a, b)| (a - b).abs() / a.min(b))
        .collect();
    diffs.sort_by(f64::total_cmp);
    Some((*diffs.get(diffs.len() / 2)?, *diffs.last()?))
}

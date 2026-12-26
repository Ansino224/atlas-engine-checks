//! `atlas-ci bench`: the benchmark regression gate (formerly `scripts/bench.py`, audit action Q1),
//! hardened against machine noise. The rules and the arithmetic are in [`crate::bench_logic`]; this
//! module runs the divan benchmarks, reads and writes `scripts/bench-baseline.json` and prints the
//! verdict.
//!
//! ```text
//! atlas-ci bench                  compare with the baseline (exit 1 on a regression)
//! atlas-ci bench --update         write the baseline from this run (do it on purpose, on the
//!                                 reference machine, and say why in the commit)
//! atlas-ci bench --only spatial   run only the targets whose name contains the text
//! atlas-ci bench --runs 5         runs per target (default 3)
//! atlas-ci bench --force          let --update write a baseline although the machine was busy
//! atlas-ci bench --priority high  process priority of the benchmark (Windows): normal, above, high
//! atlas-ci bench --self-check     run one target twice and report the run-to-run difference
//! atlas-ci bench --selftest       check the parser on a sample of divan output
//! ```
//!
//! Each target is run N times (default 3) and the per-benchmark minimum is kept, for the baseline
//! and for the check. The CPU busy fraction of the whole machine is sampled for one second before
//! and after every target; `--update` refuses to write a baseline when the machine was busier than
//! `LOAD_MAX`, and a check warns. The baseline records the machine and the load; a different machine
//! only warns, because numbers do not carry over. The unit tests of the logic are
//! `bench_logic_tests.rs`.

use std::collections::BTreeMap;
use std::io::Write;

use atlas_mcp::Json;

use crate::bench_logic::{
    busy_too_much, compare, merge_runs, parse, self_check_report, superlinear, suspects_of, to_ns,
    Run, KNOWN_SUPERLINEAR, LOAD_MAX, RATIO_SLACK, SCALING_SERIES, THRESHOLD,
};
use crate::console::say;
use crate::machine_load::{fmt, machine, sample};
use crate::pyjson::{dump_pretty, optional, round_to};
use crate::repo::Repo;
use crate::report::Report;

/// Where the baseline lives.
pub const BASELINE: &str = "scripts/bench-baseline.json";
/// Runs per target unless `--runs` says otherwise.
const DEFAULT_RUNS: usize = 3; // fixed: the audit's gate
/// The target of `--self-check` unless `--only` picks another.
const SELF_CHECK_TARGET: (&str, &str) = ("atlas-math", "kernels"); // fixed: a quick, stable target
/// The benchmark targets: package and bench name.
pub const TARGETS: [(&str, &str); 20] = [
    ("atlas-jobs", "scaling"),
    ("atlas-math", "precision"),
    ("atlas-math", "kernels"),
    ("atlas-math", "batch"),
    ("atlas-ecs", "ecs"),
    ("atlas-sim", "schedule"),
    ("atlas-collision", "collision"),
    ("atlas-spatial", "spatial"),
    ("atlas-scene", "hierarchy"),
    ("atlas-scene", "flat"),
    ("atlas-wire", "snapshot"),
    ("atlas-history", "history"),
    ("atlas-import", "import"),
    ("atlas-assets", "assets"),
    ("atlas-ui", "containers"),
    ("atlas-ui", "input"),
    ("atlas-ui", "layout"),
    ("atlas-ui", "paint"),
    ("atlas-ui", "tree"),
    ("atlas-ui", "widgets"),
]; // fixed: the benchmark targets of the repository (the divan ones; AP-36)
/// Windows process-creation flags for `--priority`.
const PRIORITIES: [(&str, u32); 3] = [
    ("normal", 0x0000_0020),
    ("above", 0x0000_8000),
    ("high", 0x0000_0080),
]; // fixed: NORMAL, ABOVE_NORMAL and HIGH_PRIORITY_CLASS of the Windows API

/// What the command does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Compare with the baseline.
    Check,
    /// `--update`: write the baseline.
    Update,
    /// `--self-check`: how quiet is the machine.
    SelfCheck,
    /// `--selftest`: check the parser.
    SelfTest,
}

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
pub struct Options {
    /// What to do.
    pub mode: Mode,
    /// `--force`.
    pub force: bool,
    /// `--only text` (empty matches every target).
    pub only: String,
    /// `--runs N`.
    pub runs: usize,
    /// `--priority`.
    pub priority: String,
}

/// Parses the arguments after `bench`.
///
/// # Errors
/// A message for an unknown argument, a missing value or a bad priority.
pub fn parse_args(rest: &[String]) -> Result<Options, String> {
    let mut o = Options {
        mode: Mode::Check,
        force: false,
        only: String::new(),
        runs: DEFAULT_RUNS,
        priority: "normal".to_string(),
    };
    let mut iter = rest.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--update" => o.mode = Mode::Update,
            "--force" => o.force = true,
            "--self-check" => o.mode = Mode::SelfCheck,
            "--selftest" => o.mode = Mode::SelfTest,
            "--only" => o.only.clone_from(iter.next().ok_or("--only needs a text")?),
            "--priority" => o
                .priority
                .clone_from(iter.next().ok_or("--priority needs a value")?),
            "--runs" => {
                let value = iter.next().ok_or("--runs needs a number")?;
                o.runs = value
                    .parse()
                    .ok()
                    .filter(|n| *n > 0)
                    .ok_or_else(|| format!("--runs needs a positive number, not '{value}'"))?;
            }
            other => return Err(format!("unknown argument '{other}'")),
        }
    }
    if !PRIORITIES.iter().any(|(name, _)| *name == o.priority) {
        let names: Vec<&str> = PRIORITIES.iter().map(|(n, _)| *n).collect();
        return Err(format!("--priority must be one of {}", names.join(", ")));
    }
    Ok(o)
}

/// The targets whose package or bench name contains `only`.
pub fn select_targets(only: &str) -> Vec<(&'static str, &'static str)> {
    TARGETS
        .iter()
        .copied()
        .filter(|(package, bench)| bench.contains(only) || package.contains(only))
        .collect()
}

/// Everything that touches the outside world, replaceable in tests.
pub struct World<'a> {
    /// Builds a bench target without timing it.
    pub build: &'a dyn Fn(&str, &str) -> Result<(), String>,
    /// Runs a target once and returns divan's standard output.
    pub run: &'a dyn Fn(&str, &str, &str) -> Result<String, String>,
    /// Busy fraction of the machine over some seconds.
    pub sample: &'a dyn Fn(f64) -> Option<f64>,
    /// The description of this machine.
    pub machine: String,
}

type Loads = (Option<f64>, Option<f64>);

fn run_target(
    world: &World<'_>,
    package: &str,
    bench: &str,
    runs: usize,
    priority: &str,
) -> Result<(Vec<Run>, Loads), String> {
    (world.build)(package, bench)?;
    let before = (world.sample)(1.0);
    let mut results = Vec::new();
    for _ in 0..runs {
        let output = (world.run)(package, bench, priority)?;
        results.push(parse(&output, bench));
    }
    let after = (world.sample)(1.0);
    Ok((results, (before, after)))
}

/// The baseline file as data.
#[derive(Debug, Default, PartialEq)]
pub struct Baseline {
    /// The machine the numbers come from.
    pub machine: Option<String>,
    /// Fastest sample per benchmark, nanoseconds.
    pub benches: Run,
    /// Spread per benchmark.
    pub spread: Run,
    /// Machine load per target: `before` and `after`.
    pub load: BTreeMap<String, BTreeMap<String, Option<f64>>>,
    /// Every other top-level field, kept as read (`threshold`, `runs`, anything future).
    pub extra: Vec<(String, Json)>,
}

#[expect(
    clippy::cast_precision_loss,
    reason = "benchmark times are far below 2^53"
)]
fn numbers(value: Option<&Json>) -> Run {
    let mut run = Run::new();
    if let Some(Json::Object(fields)) = value {
        for (key, item) in fields {
            match item {
                Json::Int(n) => run.insert(key.clone(), *n as f64),
                Json::Float(f) => run.insert(key.clone(), *f),
                _ => None,
            };
        }
    }
    run
}

impl Baseline {
    /// Reads the baseline text.
    ///
    /// # Errors
    /// A message when the text is not JSON or has no `benches` object.
    pub fn parse(text: &str) -> Result<Self, String> {
        let json =
            atlas_mcp::parse(text).map_err(|e| format!("cannot read the baseline: {e:?}"))?;
        let Json::Object(fields) = &json else {
            return Err("the baseline is not an object".to_string());
        };
        if json.get("benches").is_none() {
            return Err("the baseline has no 'benches'".to_string());
        }
        let mut load = BTreeMap::new();
        if let Some(Json::Object(targets)) = json.get("load") {
            for (target, entry) in targets {
                let mut sides = BTreeMap::new();
                if let Json::Object(pairs) = entry {
                    for (side, value) in pairs {
                        sides.insert(side.clone(), numbers_one(value));
                    }
                }
                load.insert(target.clone(), sides);
            }
        }
        let known = ["machine", "benches", "spread", "load"];
        Ok(Self {
            machine: match json.get("machine") {
                Some(Json::Str(s)) => Some(s.clone()),
                _ => None,
            },
            benches: numbers(json.get("benches")),
            spread: numbers(json.get("spread")),
            load,
            extra: fields
                .iter()
                .filter(|(k, _)| !known.contains(&k.as_str()))
                .cloned()
                .collect(),
        })
    }

    /// The baseline as JSON text in the format of the script (`json.dump(indent=1,
    /// sort_keys=True)`).
    pub fn render(&self) -> String {
        let object = |run: &Run| {
            Json::Object(
                run.iter()
                    .map(|(k, v)| (k.clone(), Json::Float(*v)))
                    .collect(),
            )
        };
        let mut fields: Vec<(String, Json)> = self.extra.clone();
        fields.push(("benches".into(), object(&self.benches)));
        // An older baseline has neither field; it is written back as it was read.
        if !self.spread.is_empty() {
            fields.push(("spread".into(), object(&self.spread)));
        }
        if !self.load.is_empty() {
            fields.push((
                "load".into(),
                Json::Object(
                    self.load
                        .iter()
                        .map(|(target, sides)| {
                            let sides = sides
                                .iter()
                                .map(|(side, v)| (side.clone(), optional(*v)))
                                .collect();
                            (target.clone(), Json::Object(sides))
                        })
                        .collect(),
                ),
            ));
        }
        if let Some(machine) = &self.machine {
            fields.push(("machine".into(), Json::Str(machine.clone())));
        }
        dump_pretty(&Json::Object(fields))
    }
}

#[expect(clippy::cast_precision_loss, reason = "loads are fractions")]
fn numbers_one(value: &Json) -> Option<f64> {
    match value {
        Json::Float(f) => Some(*f),
        Json::Int(n) => Some(*n as f64),
        _ => None,
    }
}

fn worst_of(loads: &[Option<f64>]) -> Option<f64> {
    loads.iter().flatten().copied().reduce(f64::max)
}

/// The text of the `--selftest` sample and its expected parse.
fn selftest(out: &mut dyn Write) -> Result<Report, String> {
    let sample = "Timer precision: 100 ns\n\
schedule                            fastest       │ slowest       │ median        │ mean          │ samples │ iters\n\
├─ parallel                                       │               │               │               │         │\n\
│  ├─ 10                            799.8 ns      │ 81.49 µs      │ 999.8 ns      │ 1.791 µs      │ 100     │ 100\n\
│  ╰─ 1000                          37.89 µs      │ 12.2 ms       │ 71.84 µs      │ 192.1 µs      │ 100     │ 100\n\
╰─ move_one_million_entities        1.985 ms      │ 6.239 ms      │ 2.7 ms        │ 2.896 ms      │ 100     │ 100\n"; // lang-ignore
    let got = parse(sample, "schedule");
    let want = [
        ("schedule/parallel/10", 799.8),
        ("schedule/parallel/1000", 37890.0),
        ("schedule/move_one_million_entities", 1_985_000.0),
    ];
    for (name, value) in want {
        match got.get(name) {
            Some(v) if (v - value).abs() <= 1e-6 => {}
            _ => return Err(format!("selftest failed for {name}: {got:?}")),
        }
    }
    if to_ns("12.2 ms") != Some(12.2e6) || to_ns("nonsense").is_some() {
        return Err("selftest failed on units".to_string());
    }
    say(out, "bench parser selftest OK");
    Ok(Report::new())
}

fn self_check(world: &World<'_>, options: &Options, out: &mut dyn Write) -> Result<Report, String> {
    let (mut package, mut bench) = SELF_CHECK_TARGET;
    if !options.only.is_empty() {
        if let Some(found) = TARGETS
            .iter()
            .find(|(p, b)| p.contains(&options.only) || b.contains(&options.only))
        {
            (package, bench) = *found;
        }
    }
    say(
        out,
        &format!(
            "self-check: {package}/{bench} twice (priority {})",
            options.priority
        ),
    );
    let (results, (before, after)) = run_target(world, package, bench, 2, &options.priority)?;
    say(
        out,
        &format!(
            "machine busy before {}, after {} (limit {:.0}%)",
            fmt(before),
            fmt(after),
            LOAD_MAX * 100.0
        ),
    );
    let Some((median, worst)) = self_check_report(&results[0], &results[1]) else {
        return Err("no benchmark at or above 2 microseconds to compare".to_string());
    };
    let quiet = median < 0.05 && !busy_too_much(&[before, after], LOAD_MAX); // fixed: the audit's gate
    say(
        out,
        &format!(
            "run-to-run difference of the fastest sample: median {:.1}%, worst {:.1}%",
            median * 100.0,
            worst * 100.0
        ),
    );
    say(
        out,
        if quiet {
            "verdict: quiet, a baseline taken now is trustworthy"
        } else {
            "verdict: NOT quiet, do not write a baseline now"
        },
    );
    let mut report = Report::new();
    report.exit_with(if quiet { 0 } else { 2 });
    Ok(report)
}

/// What a measurement of every selected target produced.
struct Measured {
    current: Run,
    spread: Run,
    loads: BTreeMap<String, BTreeMap<String, Option<f64>>>,
    runs_of: BTreeMap<(&'static str, &'static str), Vec<Run>>,
    targets: Vec<(&'static str, &'static str)>,
}

fn measure_all(
    world: &World<'_>,
    options: &Options,
    out: &mut dyn Write,
) -> Result<Measured, String> {
    let targets = select_targets(&options.only);
    let mut m = Measured {
        current: Run::new(),
        spread: Run::new(),
        loads: BTreeMap::new(),
        runs_of: BTreeMap::new(),
        targets: targets.clone(),
    };
    for (package, bench) in targets {
        say(
            out,
            &format!("running {package}/{bench} x{} ...", options.runs),
        );
        let (results, (before, after)) =
            run_target(world, package, bench, options.runs, &options.priority)?;
        let (best, spread) = merge_runs(&results);
        m.runs_of.insert((package, bench), results);
        m.loads.insert(
            bench.to_string(),
            BTreeMap::from([("before".to_string(), before), ("after".to_string(), after)]),
        );
        m.current.extend(best);
        m.spread.extend(spread);
    }
    Ok(m)
}

fn busy_text(worst_load: Option<f64>) -> String {
    format!("up to {}, limit {:.0}%", fmt(worst_load), LOAD_MAX * 100.0)
}

fn update_baseline(
    repo: &Repo,
    world: &World<'_>,
    options: &Options,
    m: Measured,
    worst_load: Option<f64>,
    out: &mut dyn Write,
) -> Result<Report, String> {
    let mut base = Baseline::default();
    if repo.is_file(BASELINE) && !options.only.is_empty() {
        base = Baseline::parse(&repo.read_text(BASELINE)?)?;
    }
    base.machine = Some(world.machine.clone());
    base.extra.retain(|(k, _)| k != "threshold" && k != "runs");
    base.extra
        .push(("threshold".into(), Json::Float(THRESHOLD)));
    base.extra.push((
        "runs".into(),
        Json::Int(i64::try_from(options.runs).map_err(|_| "--runs is too large")?),
    ));
    base.benches
        .extend(m.current.iter().map(|(k, v)| (k.clone(), round_to(*v, 1))));
    base.spread
        .extend(m.spread.iter().map(|(k, v)| (k.clone(), round_to(*v, 4))));
    for (target, sides) in m.loads {
        base.load.insert(
            target,
            sides
                .into_iter()
                .map(|(side, v)| (side, v.map(|v| round_to(v, 3))))
                .collect(),
        );
    }
    if let Some(folder) = repo.path(BASELINE).parent() {
        std::fs::create_dir_all(folder)
            .map_err(|e| format!("cannot create {}: {e}", folder.display()))?;
    }
    std::fs::write(repo.path(BASELINE), base.render())
        .map_err(|e| format!("cannot write {BASELINE}: {e}"))?;
    say(
        out,
        &format!(
            "baseline written: {} benchmarks, {} runs each, on {}, machine busy up to {}",
            m.current.len(),
            options.runs,
            world.machine,
            fmt(worst_load)
        ),
    );
    Ok(Report::new())
}

fn print_noisy(noisy: &[(String, f64)], out: &mut dyn Write) {
    const SHOWN: usize = 6; // fixed: six names are enough to see the pattern
    if noisy.is_empty() {
        return;
    }
    let shown: Vec<String> = noisy
        .iter()
        .take(SHOWN)
        .map(|(k, s)| format!("{k} ({:.0}%)", s * 100.0))
        .collect();
    say(
        out,
        &format!(
            "{} benchmarks were noisy (limit raised to 3x their spread): {}{}",
            noisy.len(),
            shown.join(", "),
            if noisy.len() > SHOWN { " ..." } else { "" }
        ),
    );
}

fn check_baseline(
    repo: &Repo,
    world: &World<'_>,
    options: &Options,
    mut m: Measured,
    worst_load: Option<f64>,
    out: &mut dyn Write,
) -> Result<Report, String> {
    if !repo.is_file(BASELINE) {
        return Err("no baseline: run with --update on the reference machine".to_string());
    }
    let base = Baseline::parse(&repo.read_text(BASELINE)?)?;
    if base.machine.as_deref() != Some(world.machine.as_str()) {
        say(
            out,
            &format!(
                "warning: baseline is from \"{}\", this machine is \"{}\"",
                base.machine.as_deref().unwrap_or("None"),
                world.machine
            ),
        );
    }
    let suspects = suspects_of(&m.current, &m.spread, &base.benches, &base.spread);
    if !suspects.is_empty() {
        say(
            out,
            &format!(
                "{} suspect benchmarks, running their targets {} more times ...",
                suspects.len(),
                options.runs
            ),
        );
        for (package, bench) in m.targets.clone() {
            if suspects.iter().any(|s| s.starts_with(&format!("{bench}/"))) {
                let (more, _) = run_target(world, package, bench, options.runs, &options.priority)?;
                let mut all = m.runs_of.remove(&(package, bench)).unwrap_or_default();
                all.extend(more);
                let (best, spread) = merge_runs(&all);
                m.current.extend(best);
                m.spread.extend(spread);
            }
        }
    }
    let result = compare(&m.current, &m.spread, &base.benches, &base.spread);
    for (k, b, v, r, _) in &result.better {
        say(
            out,
            &format!(
                "faster  {k}: {b:.0} ns -> {v:.0} ns ({r:.2}x); update the baseline on purpose"
            ),
        );
    }
    for k in &result.new {
        say(out, &format!("new     {k}: not in the baseline"));
    }
    for (k, b, v, r, lim) in &result.worse {
        say(
            out,
            &format!(
                "SLOWER  {k}: {b:.0} ns -> {v:.0} ns ({r:.2}x, limit {:.2}x)",
                1.0 + lim
            ),
        );
    }
    print_noisy(&result.noisy, out);
    let steep = superlinear(&m.current, &SCALING_SERIES);
    let mut failed_ratio = false;
    for g in &steep {
        let known = KNOWN_SUPERLINEAR.iter().find(|(s, _)| *s == g.series);
        failed_ratio |= known.is_none();
        say(
            out,
            &format!(
                "{} {}: {} -> {} items ({:.0}x) took {:.1}x the time (limit {:.1}x){}",
                if known.is_some() {
                    "known  "
                } else {
                    "STEEPER"
                },
                g.series,
                g.from,
                g.to,
                g.size_ratio,
                g.time_ratio,
                g.size_ratio * RATIO_SLACK,
                known.map_or(String::new(), |(_, entry)| format!(", see {entry}"))
            ),
        );
    }
    say(
        out,
        &format!(
            "{} benchmarks, {} regressions, {} improvements, {} new, machine busy up to {}",
            m.current.len(),
            result.worse.len(),
            result.better.len(),
            result.new.len(),
            fmt(worst_load)
        ),
    );
    let mut report = Report::new();
    if !result.worse.is_empty() || failed_ratio {
        report.fail();
    }
    Ok(report)
}

/// The whole command against a world.
///
/// # Errors
/// A message when a benchmark fails, the baseline is missing or damaged, or a file cannot be
/// written.
pub fn execute(
    repo: &Repo,
    world: &World<'_>,
    options: &Options,
    out: &mut dyn Write,
) -> Result<Report, String> {
    match options.mode {
        Mode::SelfTest => return selftest(out),
        Mode::SelfCheck => return self_check(world, options, out),
        Mode::Check | Mode::Update => {}
    }
    let m = measure_all(world, options, out)?;
    let all_loads: Vec<Option<f64>> = m
        .loads
        .values()
        .flat_map(|sides| sides.values().copied())
        .collect();
    let busy = busy_too_much(&all_loads, LOAD_MAX);
    let worst_load = worst_of(&all_loads);
    if busy {
        say(
            out,
            &format!(
                "warning: the machine was busy during the run ({}); numbers are inflated, results below are less trustworthy",
                busy_text(worst_load)
            ),
        );
    }
    if options.mode == Mode::Update {
        if busy && !options.force {
            return Err(format!(
                "refusing to write a baseline: the machine was busy ({}). Run again when it is quiet, or pass --force and say so in the commit.",
                busy_text(worst_load)
            ));
        }
        return update_baseline(repo, world, options, m, worst_load, out);
    }
    check_baseline(repo, world, options, m, worst_load, out)
}

fn cargo(repo: &Repo, args: &[&str], flags: u32) -> Result<std::process::Output, String> {
    let mut command = crate::quiet::command("cargo");
    command.args(args).current_dir(repo.root());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // The priority is added to the console rule of `quiet`, never put in its place.
        let on_terminal = crate::quiet::this_process_on_terminal();
        command.creation_flags(crate::quiet::flags_with_priority(flags, on_terminal));
    }
    #[cfg(not(windows))]
    let _ = flags;
    command
        .output()
        .map_err(|e| format!("cannot start cargo: {e}"))
}

fn tail(text: &str, count: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    chars[chars.len().saturating_sub(count)..].iter().collect()
}

/// The `bench` command.
///
/// # Errors
/// See [`execute`].
pub fn run(repo: &Repo, rest: &[String]) -> Result<Report, String> {
    let options = parse_args(rest)?;
    let build = |package: &str, bench: &str| {
        let output = cargo(
            repo,
            &["bench", "-q", "-p", package, "--bench", bench, "--no-run"],
            0,
        )?;
        if output.status.success() {
            Ok(())
        } else {
            Err(format!(
                "{}{}\nbuilding benchmark {package}/{bench} failed",
                tail(&String::from_utf8_lossy(&output.stdout), 2000), // fixed: the script showed 2000 characters
                tail(&String::from_utf8_lossy(&output.stderr), 2000) // fixed: the script showed 2000 characters
            ))
        }
    };
    let run_once = |package: &str, bench: &str, priority: &str| {
        let flags = PRIORITIES
            .iter()
            .find(|(name, _)| *name == priority)
            .map_or(0, |(_, flags)| *flags);
        let output = cargo(
            repo,
            &["bench", "-q", "-p", package, "--bench", bench],
            flags,
        )?;
        if output.status.success() {
            Ok(String::from_utf8_lossy(&output.stdout).into_owned())
        } else {
            Err(format!(
                "{}{}\nbenchmark {package}/{bench} failed",
                tail(&String::from_utf8_lossy(&output.stdout), 2000), // fixed: the script showed 2000 characters
                tail(&String::from_utf8_lossy(&output.stderr), 2000) // fixed: the script showed 2000 characters
            ))
        }
    };
    let world = World {
        build: &build,
        run: &run_once,
        sample: &sample,
        machine: machine(),
    };
    execute(repo, &world, &options, &mut std::io::stdout())
}

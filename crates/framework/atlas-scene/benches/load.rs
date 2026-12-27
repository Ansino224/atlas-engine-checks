//! Cost of loading a generated scene (houses of eight entities, the shape of
//! `examples/scene-load`) into a world, each stage on its own, one table per size.
//!
//! ```text
//! cargo bench -p atlas-scene --bench load
//! ```
//!
//! Each stage is the fastest of `RUNS` runs; setup (a fresh world, a cold cache) is not timed.
//! The parent process runs every size in a child process, so each working set is its own.
//! Not gated by `atlas-ci bench`: the gate lists its targets in its own code.

#[path = "load/scene.rs"]
mod scene;

use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};

use atlas_core::{AtlasError, Result};
use atlas_ecs::{Entity, World};
use atlas_scene::{
    build_flat_registered, propagate, spawn_flat_registered, Flat, FlattenCache, FlattenLimits,
    Prefab,
};

/// Runs per stage; the table gives the fastest.
const RUNS: usize = 7; // fixed: fastest of this many runs per stage
/// Houses of each size: 1 000, 10 000 and 100 000 entities.
const SIZES: [usize; 3] = [125, 1_250, 12_500]; // fixed: the three sizes of the benchmark
/// Flag of the child process that runs one size.
const HOUSES_FLAG: &str = "--houses"; // fixed: the child-process protocol of this file

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if let Some(at) = args.iter().position(|a| a == HOUSES_FLAG) {
        let houses = args.get(at + 1).and_then(|v| v.parse::<usize>().ok());
        let Some(houses) = houses else {
            eprintln!("{HOUSES_FLAG} needs a number of houses");
            return ExitCode::from(2);
        };
        return match run_size(houses) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("load benchmark failed: {error}");
                ExitCode::from(2)
            }
        };
    }
    let Ok(program) = std::env::current_exe() else {
        eprintln!("the benchmark cannot find its own program");
        return ExitCode::from(2);
    };
    println!(
        "threads: {}; processes running now: {}",
        std::thread::available_parallelism().map_or(0, usize::from),
        process_count()
    );
    for houses in SIZES {
        match Command::new(&program)
            .arg(HOUSES_FLAG)
            .arg(houses.to_string())
            .status()
        {
            Ok(status) if status.success() => {}
            _ => return ExitCode::from(2),
        }
    }
    ExitCode::SUCCESS
}

/// The fastest of `RUNS` runs; each run returns the time it measured, setup excluded.
fn fastest(mut run: impl FnMut() -> Result<Duration>) -> Result<Duration> {
    let mut best = Duration::MAX;
    for _ in 0..RUNS {
        best = best.min(run()?);
    }
    Ok(best)
}

fn need<T>(value: Option<T>, what: &str) -> Result<T> {
    value.ok_or_else(|| AtlasError::Internal(format!("the benchmark lost {what}")))
}

/// Measures one size and prints its table.
#[expect(
    clippy::too_many_lines,
    reason = "the stages are measured and printed in the order of the table"
)]
fn run_size(houses: usize) -> Result<()> {
    let entities = houses * scene::ENTITIES_PER_HOUSE;
    let text = scene::scene_text(houses);
    let registry = scene::registry()?;
    let before = working_set_mb();
    let limits = FlattenLimits::default();

    // (a) text parse of the scene and the house document.
    let mut parsed: Option<Prefab> = None;
    let parse = fastest(|| {
        let start = Instant::now();
        let scene = Prefab::from_text(scene::SCENE_FILE, &text)?;
        let _house = Prefab::from_text(scene::PREFAB_FILE, scene::HOUSE_DOCUMENT)?;
        let elapsed = start.elapsed();
        parsed = Some(scene);
        Ok(elapsed)
    })?;
    let root = need(parsed, "the parsed scene")?;
    let library = scene::house_library()?;
    // Untimed check that the generated scene has the requested number of entities.
    let checked = scene::prepare(houses)?;
    if checked.entities.len() != entities {
        return Err(AtlasError::Internal(format!(
            "the generated scene has {} entities, not {entities}",
            checked.entities.len()
        )));
    }

    // (b) flatten with a cold cache, then (c) with a hit on the same cache.
    let mut cache = FlattenCache::new();
    let cold = fastest(|| {
        cache = FlattenCache::new();
        let start = Instant::now();
        cache.flatten(&root, &library, &limits)?;
        Ok(start.elapsed())
    })?;
    if cache.misses() != 1 {
        return Err(AtlasError::Internal(
            "the cold runs missed more than once".into(),
        ));
    }
    let hit = fastest(|| {
        let start = Instant::now();
        cache.flatten(&root, &library, &limits)?;
        Ok(start.elapsed())
    })?;
    if cache.misses() != 1 {
        return Err(AtlasError::Internal("a cache hit flattened again".into()));
    }
    let flat: &Flat = cache.flatten(&root, &library, &limits)?;

    // (d) bundles through the registry, nothing spawned.
    let build = fastest(|| {
        let start = Instant::now();
        let built = build_flat_registered(flat, &registry)?;
        let elapsed = start.elapsed();
        std::hint::black_box(built);
        Ok(elapsed)
    })?;

    // (e) spawn_flat_registered into a fresh world; keep the last one for the hash.
    let mut spawned: Option<World> = None;
    let spawn = fastest(|| {
        let mut world = World::new();
        let start = Instant::now();
        spawn_flat_registered(&mut world, flat, &registry)?;
        let elapsed = start.elapsed();
        spawned = Some(world);
        Ok(elapsed)
    })?;
    drop(spawned);

    // (g) the hierarchy pass on a freshly spawned world; the last result stays for the hash.
    let mut placed: Option<World> = None;
    let place = fastest(|| {
        let mut world = World::new();
        spawn_flat_registered(&mut world, flat, &registry)?;
        let start = Instant::now();
        propagate(&mut world)?;
        let elapsed = start.elapsed();
        placed = Some(world);
        Ok(elapsed)
    })?;
    let world = need(placed, "the placed world")?;
    let after = working_set_mb();

    // (h) world hash of the placed world.
    let hash = fastest(|| {
        let start = Instant::now();
        let value = scene::world_hash(&world)?;
        let elapsed = start.elapsed();
        std::hint::black_box(value);
        Ok(elapsed)
    })?;

    // (f) lower bounds: the same components, no registry.
    let pieces = scene::pieces_only(flat);
    let pieces_registry = spawn_pieces_timed(|w| spawn_flat_registered(w, &pieces, &registry))?;
    let pieces_bundle = spawn_pieces_timed(|w| scene::spawn_pieces_with_bundles(w, &pieces))?;
    let bulk = spawn_pieces_timed(|w| scene::spawn_bulk_rows(w, flat))?;

    let load = parse + cold + spawn + place;
    let rows: [(&str, Duration); 11] = [
        ("(a) text parse, scene and house", parse),
        ("(b) flatten, cold cache", cold),
        ("(c) flatten, cache hit", hit),
        ("(d) bundles through the registry, no spawn", build),
        ("(e) spawn_flat_registered", spawn),
        ("(f) spawn_flat, pieces only, one bundle", pieces_bundle),
        ("(f) spawn_flat_registered, pieces only", pieces_registry),
        ("(f) spawn_bulk in table order (lower bound)", bulk),
        ("(g) propagate", place),
        ("(h) world_hash", hash),
        ("end to end: a + b + e + g", load),
    ];
    println!();
    println!(
        "== {houses} houses, {entities} entities; fastest of {RUNS} runs per stage, release =="
    );
    println!("{:<46} {:>14} {:>16}", "stage", "time", "entities/s");
    for (name, time) in rows {
        println!(
            "{name:<46} {:>14} {:>16.0}",
            format_ms(time),
            rate(entities, time)
        );
    }
    println!(
        "ratio (e) / (f) bulk lower bound: {:.2}; pieces registry / pieces spawn_flat: {:.2}",
        ratio(spawn, bulk),
        ratio(pieces_registry, pieces_bundle)
    );
    println!(
        "working set (MB): before load {}, after load {}",
        mb(before),
        mb(after)
    );
    Ok(())
}

/// The fastest of `RUNS` spawns of the pieces into fresh worlds, setup excluded.
fn spawn_pieces_timed(
    mut spawn: impl FnMut(&mut World) -> Result<Vec<Entity>>,
) -> Result<Duration> {
    fastest(|| {
        let mut world = World::new();
        let start = Instant::now();
        spawn(&mut world)?;
        Ok(start.elapsed())
    })
}

fn format_ms(time: Duration) -> String {
    format!("{:.3} ms", time.as_secs_f64() * 1_000.0)
}

fn rate(entities: usize, time: Duration) -> f64 {
    if time.is_zero() {
        return 0.0;
    }
    entities as f64 / time.as_secs_f64()
}

fn ratio(numerator: Duration, denominator: Duration) -> f64 {
    numerator.as_secs_f64() / denominator.as_secs_f64()
}

fn mb(value: Option<f64>) -> String {
    value.map_or_else(|| "not readable".to_owned(), |v| format!("{v:.1}"))
}

/// The working set of this process in megabytes (Windows `tasklist`), if it can be read.
fn working_set_mb() -> Option<f64> {
    let filter = format!("PID eq {}", std::process::id());
    let output = Command::new("tasklist")
        .args(["/FI", &filter, "/FO", "CSV", "/NH"])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let line = text.lines().next()?;
    let usage = line.rsplit("\",\"").next()?;
    let digits: String = usage.chars().filter(char::is_ascii_digit).collect();
    let kilobytes: f64 = digits.parse().ok()?;
    Some(kilobytes / 1024.0)
}

/// How many processes are running (Windows `tasklist`), or 0 when it cannot be read.
fn process_count() -> usize {
    Command::new("tasklist")
        .args(["/FO", "CSV", "/NH"])
        .output()
        .map_or(0, |o| String::from_utf8_lossy(&o.stdout).lines().count())
}

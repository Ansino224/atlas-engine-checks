//! Cost of loading a flat scene (entities of the document's own with their own `parent`
//! relations, no instances) at 1 000, 10 000 and 100 000 entities, stage by stage. Gated by
//! `atlas-ci bench` (group `flat`), whose ratio check compares each size with the one before.
//! The cold flatten is linear since AP-21 (a hash lookup per relation endpoint and mark and a
//! sorted key index for overrides, instead of a linear search), so parse and flatten run at all
//! three sizes and `--report` loads the million too.
//! A second table of `--report` loads the same scenes from their cooked form (TG-13, the form T-60
//! is measured on), each in a process of its own with its peak working set.
//!
//! ```text
//! cargo bench -p atlas-scene --bench flat                     the gated stages (divan)
//! cargo bench -p atlas-scene --bench flat -- --report         one load per scale step, 1 M too
//! cargo bench -p atlas-scene --bench flat -- --write N DIR    DIR/scenes/main.atl of N entities
//! ```
//!
//! `--write` makes the generated project scenes of `atlas-studio --profile --project` (create
//! the project with `atlas new DIR` first). The strict default format limit refuses the scene
//! at 100 000 entities (`ATL-FORMAT-0002`) and `Limits::project` reads it up to a million (both
//! are columns of the report); the stages read it with the measurement limits.

#[path = "scale/cooked.rs"]
mod cooked;
#[path = "scale/flat.rs"]
mod flat;
#[path = "scale/load.rs"]
mod load;

use std::process::ExitCode;
use std::time::Duration;

use atlas_format::Limits;
use atlas_scene::propagate;

/// The sizes of the gated spawn and transform pass: the first two scale steps. At 100 000 the
/// timed closure (spawn, pass and the drop of the world) grew 17x for 10x the entities on a
/// loaded machine (2026-11-28), so that size waits for the spawn package (AP-24).
const SPAWN_SIZES: [usize; 2] = [1_000, 10_000]; // fixed: see the comment above

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if let Some(at) = args.iter().position(|a| a == cooked::CHILD_FLAG) {
        return match args.get(at + 1).map(|path| cooked::child(path)) {
            Some(Ok(())) => ExitCode::SUCCESS,
            Some(Err(error)) => {
                eprintln!("the cooked load failed: {error}");
                ExitCode::from(2)
            }
            None => ExitCode::from(2),
        };
    }
    if args.iter().any(|a| a == "--report") {
        return report();
    }
    if let Some(at) = args.iter().position(|a| a == "--write") {
        return write(args.get(at + 1), args.get(at + 2));
    }
    divan::main();
    ExitCode::SUCCESS
}

fn write(entities: Option<&String>, dir: Option<&String>) -> ExitCode {
    let (Some(Ok(entities)), Some(dir)) = (entities.map(|n| n.parse::<usize>()), dir) else {
        eprintln!("--write needs a number of entities and a project folder");
        return ExitCode::from(2);
    };
    match flat::write_scene(std::path::Path::new(dir), entities, flat::SEED) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("cannot write the scene: {error}");
            ExitCode::from(2)
        }
    }
}

fn ms(time: Duration) -> String {
    format!("{:.1} ms", time.as_secs_f64() * 1_000.0)
}

/// One load per scale step, with the refusal of the default limit; one process, so a size
/// runs after the larger working set of the one before.
fn report() -> ExitCode {
    println!(
        "flat scene, seed {:#x}; one run per size; parse with the measurement limits",
        flat::SEED
    );
    println!(
        "{:>9} {:>10} {:>10} {:>12} {:>10} {:>10} {:>12}  {:<16} project limits",
        "entities", "generate", "parse", "flatten", "spawn", "propagate", "load", "default limits"
    );
    for entities in flat::SCALES {
        let text = flat::scene_text(entities, flat::SEED);
        let verdict = |limits: &Limits| {
            load::limit_refusal(&text, limits).map_or_else(|| "read".to_owned(), |m| first_word(&m))
        };
        let (strict, project) = (verdict(&Limits::default()), verdict(&Limits::project()));
        drop(text);
        match load::load_once(entities, flat::SEED) {
            Ok((s, _world)) => println!(
                "{entities:>9} {:>10} {:>10} {:>12} {:>10} {:>10} {:>12}  {strict:<16} {project}",
                ms(s.generate),
                ms(s.parse),
                ms(s.flatten),
                ms(s.spawn),
                ms(s.propagate),
                ms(s.load())
            ),
            Err(error) => {
                eprintln!("{entities}: {error}");
                return ExitCode::from(2);
            }
        }
    }
    report_cooked()
}

/// One load of the cooked form per scale step, each in a process of its own.
fn report_cooked() -> ExitCode {
    println!("the same scenes cooked; one process per size, its peak working set");
    println!(
        "{:>9} {:>10} {:>10} {:>10} {:>10} {:>12} {:>10} {:>10}",
        "entities", "read", "open", "spawn", "first pass", "load", "file", "peak"
    );
    for entities in flat::SCALES {
        match cooked::measure(entities) {
            Ok(row) => {
                let [read, open, spawn, pass] = row.stages;
                let peak = row
                    .peak
                    .map_or_else(|| "unknown".to_owned(), |mb| format!("{mb:.0} MB"));
                println!(
                    "{entities:>9} {read:>7.1} ms {open:>7.1} ms {spawn:>7.1} ms {pass:>7.1} ms {:>9.1} ms {:>7.1} MB {peak:>10}",
                    row.total(),
                    row.file
                );
            }
            Err(error) => {
                eprintln!("{entities} cooked: {error}");
                return ExitCode::from(2);
            }
        }
    }
    ExitCode::SUCCESS
}

/// The error code at the start of a message (`ATL-FORMAT-0002`), or the whole message.
fn first_word(message: &str) -> String {
    message
        .split(|c: char| c == ':' || c.is_whitespace())
        .next()
        .unwrap_or(message)
        .to_owned()
}

/// Reading the text with the measurement limits.
#[divan::bench(args = load::BENCH_SIZES, sample_count = 5, sample_size = 1)]
fn parse(bencher: divan::Bencher<'_, '_>, entities: usize) {
    let text = flat::scene_text(entities, flat::SEED);
    let limits = load::measurement_limits();
    bencher.bench_local(|| load::parse_scene(&text, &limits).map(|s| s.entities.len()));
}

/// Flattening with a cold cache (no instances, own relations).
#[divan::bench(args = load::BENCH_SIZES, sample_count = 5, sample_size = 1)]
fn flatten(bencher: divan::Bencher<'_, '_>, entities: usize) {
    let text = flat::scene_text(entities, flat::SEED);
    let Ok(scene) = load::parse_scene(&text, &load::measurement_limits()) else {
        return;
    };
    bencher.bench_local(|| load::flatten_scene(&scene).map(|f| f.entities.len()));
}

/// Spawning through the registry into a new world, then the transform pass.
#[divan::bench(args = SPAWN_SIZES, sample_count = 5, sample_size = 1)]
fn spawn_propagate(bencher: divan::Bencher<'_, '_>, entities: usize) {
    let text = flat::scene_text(entities, flat::SEED);
    let Ok(flat) =
        load::parse_scene(&text, &load::measurement_limits()).and_then(|s| load::flatten_scene(&s))
    else {
        return;
    };
    bencher.bench_local(|| {
        let mut world = load::spawn(&flat)?;
        propagate(&mut world).map(|r| r.updated)
    });
}

/// Loading the cooked form from memory: the checks, the spawn and the first transform pass.
#[divan::bench(args = SPAWN_SIZES, sample_count = 5, sample_size = 1)]
fn load_cooked(bencher: divan::Bencher<'_, '_>, entities: usize) {
    let Ok(bytes) = cooked::cooked(entities) else {
        return;
    };
    bencher.bench_local(|| cooked::load_bytes(&bytes).map(|(_, world)| world.len()));
}

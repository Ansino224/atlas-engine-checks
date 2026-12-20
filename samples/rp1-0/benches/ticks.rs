//! How long a tick of the sample takes in its first 20 seconds, while at least seven agents in
//! ten still walk, at 1, 4 and 6 threads in turn:
//! `cargo bench` for the sample itself, `cargo bench -- <folder>` for a changed copy of it.

#[path = "../src/crowd.rs"]
mod crowd;

use std::path::PathBuf;
use std::time::Instant;

const THREADS: [usize; 3] = [1, 4, 6];
const ROUNDS: usize = 5;
const TICKS: usize = 1200;

fn main() -> atlas_core::Result<()> {
    let folder = std::env::args().skip(1).find(|a| !a.starts_with('-'));
    let folder = folder.map_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")), PathBuf::from);
    println!("threads round  p50 ms  p95 ms  p99 ms  max ms  first ms  result");
    for round in 1..=ROUNDS {
        for threads in THREADS {
            let mut run = atlas_runtime::run_project(&folder, |project| {
                crowd::setup(project);
                project.threads(threads);
            })?;
            let mut times = Vec::with_capacity(TICKS);
            for _ in 0..TICKS {
                let start = Instant::now();
                run.step()?;
                times.push(start.elapsed().as_secs_f64() * 1000.0);
            }
            // The first tick makes the world; it is load, not a tick of the game.
            let first = times.remove(0);
            times.sort_by(f64::total_cmp);
            let at = |part: f64| times[(times.len() as f64 * part) as usize];
            println!(
                "{threads:7} {round:5} {:7.3} {:7.3} {:7.3} {:7.3} {first:9.3}  {}",
                at(0.5),
                at(0.95),
                at(0.99),
                times[times.len() - 1],
                run.report()?.hash
            );
        }
    }
    Ok(())
}

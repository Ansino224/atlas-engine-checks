//! Prototype of the simulation fabric ([ADR 0031](../../../docs/adr/0031-simulation-fabric-typed-fields.md)):
//! a closed water cycle (sun, evaporation, transpiration, rain, infiltration, atmosphere, surface
//! flow, soil, vegetation) as ten systems that only share typed fields. It checks that the
//! coupling graph is validated and ordered by the engine, that the result is identical on any
//! number of threads, that water is conserved, and what the fabric costs.
//!
//! ```text
//! cargo run -p example-weather-chain --release                     # 256 x 256 cells, 400 ticks
//! cargo run -p example-weather-chain --release -- --size 512 --ticks 200 --threads 8
//! ```

mod fabric;
#[cfg(test)]
mod tests;
mod weather;

use std::process::ExitCode;
use std::time::Instant;

use atlas_core::{AtlasError, Result};

use crate::fabric::Fields;
use crate::weather::{build, total_water, Params};

fn parse(flag: &str, value: Option<String>) -> Result<usize> {
    value
        .and_then(|text| text.parse().ok())
        .ok_or_else(|| AtlasError::InvalidArgument(format!("{flag} needs a number")))
}

/// Runs the scenario and returns the hash of the fields, the drift of the total water and the
/// seconds per tick (best of three runs of the same length).
fn run_once(params: &Params, threads: usize, ticks: usize) -> Result<(u64, f64, f64)> {
    let mut best = f64::MAX;
    let (mut hash, mut drift) = (0, 0.0);
    for _ in 0..3 {
        let mut sim = build(params, threads)?;
        let before = sim.resources.get::<Fields>().map_or(0.0, total_water);
        let started = Instant::now();
        for _ in 0..ticks {
            sim.step()?;
        }
        best = best.min(started.elapsed().as_secs_f64() / ticks as f64);
        if let Some(fields) = sim.resources.get::<Fields>() {
            hash = fields.hash();
            drift = (total_water(fields) - before).abs() / before;
        }
    }
    Ok((hash, drift, best))
}

fn run() -> Result<()> {
    let (mut size, mut ticks, mut threads) = (256_usize, 400_usize, 4_usize);
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--size" => size = parse(&flag, args.next())?,
            "--ticks" => ticks = parse(&flag, args.next())?,
            "--threads" => threads = parse(&flag, args.next())?,
            other => {
                return Err(AtlasError::InvalidArgument(format!(
                    "unknown option {other}"
                )))
            }
        }
    }
    let params = Params {
        width: size,
        height: size,
        seed: 2026,
    };
    let fields = crate::weather::initial_fields(&params)?;
    let units: Vec<String> = fields
        .schema()
        .iter()
        .map(|(name, unit)| format!("{name} [{unit}]"))
        .collect();
    println!("{size} x {size} cells, 9 systems, {ticks} ticks");
    println!("fields: {}", units.join(", "));
    let mut reference = None;
    for t in [1, 2, 4, 8].into_iter().filter(|&t| t <= threads.max(1)) {
        let (hash, drift, per_tick) = run_once(&params, t, ticks)?;
        let verdict = match reference {
            None => {
                reference = Some(hash);
                "reference"
            }
            Some(first) if first == hash => "same hash",
            Some(_) => "DIFFERENT HASH",
        };
        println!(
            "{t} thread(s): {:>8.3} ms/tick, {:>6.1} M cells/s, water drift {drift:.2e}, hash {hash:#018x} ({verdict})",
            per_tick * 1e3,
            (size * size) as f64 / per_tick / 1e6,
        );
        if verdict == "DIFFERENT HASH" {
            return Err(AtlasError::Internal(
                "results differ between thread counts".into(),
            ));
        }
    }
    // What the machinery costs when there is almost no work: one cell.
    let tiny = Params {
        width: 1,
        height: 1,
        seed: 2026,
    };
    let (_, _, per_tick) = run_once(&tiny, 1, 20_000)?;
    println!(
        "fixed cost of the fabric (1 cell, 9 systems): {:.2} us/tick, {:.0} ns/system",
        per_tick * 1e6,
        per_tick * 1e9 / 9.0
    );
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::from(2)
        }
    }
}

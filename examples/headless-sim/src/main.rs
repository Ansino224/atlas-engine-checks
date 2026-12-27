//! Headless simulation: agents on the Atlas ECS and scheduler, recorded once and replayed on
//! several thread counts. No window, no GPU: it runs on a build machine and fails (exit code 1)
//! when any replay stops matching the recording.
//!
//! ```text
//! cargo run -p example-headless-sim --release                      # verify on 1, 2, 4, 8 threads
//! cargo run -p example-headless-sim --release -- --agents 100000 --ticks 600
//! cargo run -p example-headless-sim --release -- --record run.recording.atl  # also save the recording
//! cargo run -p example-headless-sim --release -- --replay run.recording.atl  # replay a saved recording
//! ```
//! Options: `--agents N`, `--ticks T`, `--checkpoint-every K`, `--threads 1,2,4`, `--seed S`, `--record PATH`,
//! `--replay PATH`.

#[cfg(test)]
mod golden_tests;

use std::path::PathBuf;
use std::process::ExitCode;

use atlas_core::{AtlasError, Result};
use atlas_replay::{Recording, Replayer};
use atlas_scenarios::arena::verify::{check_header, record, replay, verify, Report, Scenario};
use atlas_scenarios::arena::world::ArenaParams;

struct Args {
    scenario: Scenario,
    threads: Vec<usize>,
    record: Option<PathBuf>,
    replay: Option<PathBuf>,
}

fn parse<T: std::str::FromStr>(flag: &str, value: Option<String>) -> Result<T> {
    value
        .and_then(|text| text.parse().ok())
        .ok_or_else(|| AtlasError::InvalidArgument(format!("{flag} needs a valid value")))
}

fn parse_args(mut args: impl Iterator<Item = String>) -> Result<Args> {
    let mut parsed = Args {
        scenario: Scenario {
            params: ArenaParams::default(),
            seed: 2026,
            ticks: 300,
            checkpoint_every: 30,
            input_every: 7,
        },
        threads: vec![1, 2, 4, 8],
        record: None,
        replay: None,
    };
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--agents" => parsed.scenario.params.agents = parse(&flag, args.next())?,
            "--ticks" => parsed.scenario.ticks = parse(&flag, args.next())?,
            "--seed" => parsed.scenario.seed = parse(&flag, args.next())?,
            "--checkpoint-every" => parsed.scenario.checkpoint_every = parse(&flag, args.next())?,
            "--threads" => {
                let text: String = parse(&flag, args.next())?;
                parsed.threads = text
                    .split(',')
                    .map(|part| part.trim().parse::<usize>().ok().filter(|&n| n > 0))
                    .collect::<Option<Vec<_>>>()
                    .filter(|list| !list.is_empty())
                    .ok_or_else(|| {
                        AtlasError::InvalidArgument("--threads needs numbers like 1,2,4".into())
                    })?;
            }
            "--record" => parsed.record = Some(PathBuf::from(parse::<String>(&flag, args.next())?)),
            "--replay" => parsed.replay = Some(PathBuf::from(parse::<String>(&flag, args.next())?)),
            other => {
                return Err(AtlasError::InvalidArgument(format!(
                    "unknown option {other}"
                )));
            }
        }
    }
    Ok(parsed)
}

fn print_report(report: &Report, ticks: u64) {
    println!(
        "recorded with {} thread(s): final hash {:#018x}",
        report.recorded_with, report.recorded_hash
    );
    for run in &report.runs {
        let seconds = run.elapsed.as_secs_f64();
        let verdict = run.divergence.map_or_else(
            || {
                if run.final_hash == report.recorded_hash {
                    "match".to_string()
                } else {
                    "FINAL HASH DIFFERS".to_string()
                }
            },
            |d| {
                format!(
                    "DIVERGED at tick {} ({:#018x} vs {:#018x})",
                    d.tick, d.expected, d.actual
                )
            },
        );
        println!(
            "  replay on {:>2} thread(s): {:>8.1} ms, {:>9.0} ticks/s, {verdict}",
            run.threads,
            seconds * 1000.0,
            ticks as f64 / seconds.max(1e-9)
        );
    }
}

fn run(args: &Args) -> Result<bool> {
    let scenario = &args.scenario;
    if let Some(path) = &args.replay {
        let recording = Recording::from_atl(&std::fs::read_to_string(path)?)?;
        let replayer = Replayer::new(recording.clone());
        let mut ok = true;
        for &threads in &args.threads {
            if let Err(error) = check_header(scenario, &recording, threads) {
                println!("replay on {threads} thread(s): REFUSED, {error}");
                ok = false;
                continue;
            }
            let hashes = replay(scenario, &recording, threads)?;
            let divergence = replayer.first_divergence(&hashes);
            ok &= divergence.is_none();
            println!(
                "replay on {threads} thread(s): {}",
                divergence.map_or_else(
                    || "match".to_string(),
                    |d| format!(
                        "DIVERGED at tick {} (last match at tick {})",
                        d.tick, d.since
                    )
                )
            );
        }
        return Ok(ok);
    }
    if let Some(path) = &args.record {
        let first = args.threads.first().copied().unwrap_or(1);
        std::fs::write(path, record(scenario, first)?.to_atl()?)?;
        println!("recording saved to {}", path.display());
    }
    let report = verify(scenario, &args.threads)?;
    print_report(&report, scenario.ticks);
    Ok(report.passed())
}

fn main() -> ExitCode {
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(2);
        }
    };
    match run(&args) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => {
            eprintln!("determinism check FAILED");
            ExitCode::from(1)
        }
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::from(2)
        }
    }
}

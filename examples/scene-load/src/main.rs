//! Loads a `.atl` scene into a world, steps it and prints the world hash on every thread count.
//! With `--window` (build with `--features window`) it instead runs the town in a window, one
//! cube per entity.
//!
//! ```text
//! cargo run -p example-scene-load --release                       # 1, 2, 4 and 8 threads
//! cargo run -p example-scene-load --release -- --threads 1,4 --ticks 600
//! cargo run -p example-scene-load --features window -- --window   # until closed or Escape
//! cargo run -p example-scene-load --features window -- --window --hidden   # never shown
//! ```

mod load;
#[cfg_attr(
    not(any(feature = "window", test)),
    expect(dead_code, reason = "the town is drawn only by the window build")
)]
mod town;

use std::process::ExitCode;

use atlas_core::{AtlasError, Result};

/// What the command line asked for.
#[derive(Debug)]
struct Options {
    threads: Vec<usize>,
    ticks: u32,
    window: bool,
    hidden: bool,
}

fn threads_of(text: &str) -> Option<Vec<usize>> {
    let list: Option<Vec<usize>> = text
        .split(',')
        .map(|part| part.trim().parse::<usize>().ok().filter(|&n| n > 0))
        .collect();
    list.filter(|l| !l.is_empty())
}

fn parse_args(mut args: impl Iterator<Item = String>) -> Result<Options> {
    let mut options = Options {
        threads: vec![1, 2, 4, 8],
        ticks: 120,
        window: false,
        hidden: false,
    };
    while let Some(flag) = args.next() {
        if flag == "--window" {
            options.window = true;
            continue;
        }
        if flag == "--hidden" {
            options.hidden = true;
            continue;
        }
        let value = args.next();
        let bad = || AtlasError::InvalidArgument(format!("{flag} needs a valid value"));
        match flag.as_str() {
            "--ticks" => options.ticks = value.and_then(|v| v.parse().ok()).ok_or_else(bad)?,
            "--threads" => options.threads = value.and_then(|v| threads_of(&v)).ok_or_else(bad)?,
            other => {
                return Err(AtlasError::InvalidArgument(format!(
                    "unknown option {other}"
                )));
            }
        }
    }
    if options.hidden && !options.window {
        return Err(AtlasError::InvalidArgument(
            "--hidden needs --window".to_string(),
        ));
    }
    Ok(options)
}

fn run_headless(options: &Options) -> Result<bool> {
    let mut first = None;
    let mut same = true;
    for &count in &options.threads {
        let ticks = options.ticks;
        let (entities, hash) = load::run(count, ticks)?;
        println!("threads={count} entities={entities} ticks={ticks} world_hash={hash:#018x}");
        same &= *first.get_or_insert(hash) == hash;
    }
    Ok(same)
}

#[cfg(feature = "window")]
fn run_window(options: &Options) -> Result<bool> {
    use atlas_runtime::{LoopOptions, SimThread, WindowConfig, WindowRun};

    // fixed: the step rate of the example (the headless run uses the same)
    const RATE_HZ: u32 = 60;
    let town = town::TownSim::new(options.threads.first().copied().unwrap_or(1))?;
    let mut window = WindowConfig {
        title: "Atlas: scene load".to_owned(),
        ..WindowConfig::default()
    };
    if options.hidden {
        window = window.hidden();
    }
    let run = WindowRun {
        window,
        options: LoopOptions {
            exit_on_escape: true,
            ..LoopOptions::default()
        },
        meshes: town.meshes(),
        textures: Vec::new(),
        materials: Vec::new(),
    };
    let sim = SimThread::spawn(town, RATE_HZ, None)?;
    let stats = atlas_runtime::run_window(run, sim)?;
    println!(
        "{} frames presented, {} skipped, closed {}",
        stats.presented, stats.skipped, stats.closed
    );
    Ok(true)
}

#[cfg(not(feature = "window"))]
fn run_window(_: &Options) -> Result<bool> {
    Err(AtlasError::InvalidArgument(
        "--window needs the window feature: build with --features window".into(),
    ))
}

fn main() -> ExitCode {
    let result = parse_args(std::env::args().skip(1)).and_then(|options| {
        if options.window {
            run_window(&options)
        } else {
            run_headless(&options)
        }
    });
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => {
            eprintln!("the world hash differs between thread counts");
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
#[path = "args_tests.rs"]
mod args_tests;

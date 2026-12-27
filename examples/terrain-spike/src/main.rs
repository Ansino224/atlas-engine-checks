//! TER-1: two ways to draw the same terrain, measured. A spike: nothing depends on it.
//!
//! One generated height field is drawn off screen as (a) a CDLOD grid that morphs and (b) tiles
//! of baked triangles with a bounded error. Both are first set to the same error on screen
//! against a ray cast of the field, then measured. The report goes to the standard output.
//!
//! ```text
//! cargo run -p example-terrain-spike             # 4 by 4 km, the card and WARP
//! cargo run -p example-terrain-spike -- --cells 512 --walk 20
//! ```

#![expect(
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::cast_possible_wrap,
    reason = "corners, axes and small whole numbers of a triangulation"
)]

mod bake;
mod bench;
mod cli;
mod draw;
mod field;
mod grid;
mod reference;
mod report;
mod score;
#[cfg(test)]
mod spike_tests;
mod view;

use std::path::Path;
use std::process::ExitCode;
use std::time::Instant;

use atlas_core::Result;
use atlas_jobs::JobSystem;
use atlas_rhi::{DeviceKind, Gpu};

use crate::bench::{millis, Bench, Settings, Way};
use crate::cli::{parse, Args, USAGE};
use crate::field::Field;
use crate::report::{name, Figures, Report, Totals};
use crate::view::{views, View};

fn main() -> ExitCode {
    let args = match parse(std::env::args().skip(1)) {
        Ok(Some(args)) => args,
        Ok(None) => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(error) => {
            eprintln!("error: {error}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &Args) -> Result<()> {
    let jobs = JobSystem::new(args.threads)?;
    let field = Field::generate(args.cells, args.seed, &jobs);
    let views = views(&field, args.size);
    let started = Instant::now();
    let truth: Vec<Vec<f32>> = views
        .iter()
        .map(|(_, view)| reference::picture(&field, view, &jobs))
        .collect();
    eprintln!("the reference took {:.0} ms", millis(started));
    let gpu = Gpu::headless()?;
    let settings = measure(&gpu, &field, &views, &truth, None, args, &jobs)?;
    if gpu.adapter_info().kind != DeviceKind::Software && !args.no_software {
        drop(gpu);
        let gpu = Gpu::headless_software()?;
        measure(&gpu, &field, &views, &truth, Some(settings), args, &jobs)?;
    }
    Ok(())
}

/// Measures one device and prints its report. Without settings it looks for them.
fn measure(
    gpu: &Gpu,
    field: &Field,
    views: &[(String, View)],
    truth: &[Vec<f32>],
    settings: Option<Settings>,
    args: &Args,
    jobs: &JobSystem,
) -> Result<Settings> {
    let info = gpu.adapter_info();
    eprintln!("{} ({})", info.name, info.backend);
    let ground = field.clone();
    let mut bench = match settings {
        Some(s) => Bench::with_levels(gpu, ground, args.size, jobs, s.finest)?,
        None => Bench::new(gpu, ground, args.size, jobs)?,
    };
    let levels = bench.tiles().table.clone();
    let settings = if let Some(settings) = settings {
        settings
    } else {
        let found = bench.calibrate(views, args.error)?;
        bench.bake_again()?;
        found
    };
    bench.set_grid(settings.range);
    bench.set_tiles(settings.finest, settings.pixels);
    eprintln!("{settings:?}");

    let mut totals = Way::BOTH.map(|way| Totals {
        way: name(way),
        ..Totals::default()
    });
    let mut figures = Vec::new();
    for ((view_name, view), truth) in views.iter().zip(truth) {
        let times = bench.time(view, args.repeats)?;
        for ((way, times), total) in Way::BOTH.into_iter().zip(times).zip(&mut totals) {
            let score = bench.look_against(way, view, truth)?;
            let (picture, drawn) = bench.picture(way, view)?;
            if let Some(folder) = &args.pictures {
                let file = format!("{:?} {view_name} {}.ppm", info.kind, name(way));
                save(&folder.join(file), view.size, &picture)?;
            }
            total.error = [
                total.error[0].max(score.error),
                total.error[1].max(score.worst),
            ];
            figures.push(Figures {
                view: view_name.clone(),
                way: name(way),
                drawn,
                times,
                score,
            });
        }
    }
    for (way, total) in Way::BOTH.into_iter().zip(&mut totals) {
        total.walk = bench.walk(way, args.walk, args.size)?;
    }
    let megabytes = |bytes: u64| bytes as f64 / 1.0e6;
    let [heights, blocks] = field.bytes().map(|b| megabytes(b as u64));
    let tiles = bench.tiles();
    totals[0].setting = format!("level 0 to {:.0} m", settings.range);
    totals[0].gpu = megabytes(bench.grid_bytes());
    totals[0].cpu = [blocks, blocks + heights];
    let [vertices, indices] = tiles.bytes();
    totals[1].setting = format!(
        "errors from {} m, {:.2} px",
        bake::ERRORS[settings.finest],
        settings.pixels
    );
    totals[1].gpu = megabytes(vertices + indices);
    totals[1].cpu = [blocks, blocks + heights];
    totals[1].bake = tiles.took.map(|t| t.as_secs_f64());
    // The grid bakes nothing but the lowest and highest height of each block.
    let started = Instant::now();
    field.clone().refresh([0, 0], [field.cells(); 2]);
    totals[0].bake = [millis(started) / 1000.0, bench.upload_grid()?];
    // Last, because it changes the ground.
    let craters = bench.craters(&views[0].1, 9)?;
    for (total, crater) in totals.iter_mut().zip(craters) {
        total.crater = crater;
    }
    let problems = gpu.take_errors();
    if !problems.is_empty() {
        eprintln!("GPU validation: {}", problems.join("; "));
    }
    let report = Report {
        machine: format!("{} ({}, {:?})", info.name, info.backend, info.kind),
        setup: format!(
            "{} by {} m at 1 m, seed {}, {} by {} pixels, {} threads, {} pictures a time, {} steps of a walk; both set to {} px",
            args.cells,
            args.cells,
            args.seed,
            args.size.0,
            args.size.1,
            args.threads,
            args.repeats,
            args.walk,
            args.error
        ),
        totals: totals.to_vec(),
        views: figures,
        levels,
    };
    println!("{report}");
    Ok(settings)
}

/// Writes a picture as a PPM file.
fn save(path: &Path, (width, height): (u32, u32), picture: &[u8]) -> Result<()> {
    let mut bytes = format!("P6 {width} {height} 255\n").into_bytes();
    bytes.extend(picture.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]));
    Ok(std::fs::write(path, bytes)?)
}

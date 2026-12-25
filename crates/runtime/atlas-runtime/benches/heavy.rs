//! The heavy scene (SCL-1 of the scale plan): one generated scene, with no streaming, that
//! measures every axis at two sizes and prints the baselines of the goals T-195 to T-199. `small`
//! is 1 000 awake bodies in a pile, 8 lights and 10 000 static instances; `full` is 10 000, 500
//! and 100 000. In both a run spawns a model of 4 MiB with four pictures of 2048 by 2048. The
//! frames are drawn off screen at 2560 by 1440 on the graphics card (`ATLAS_TEST_GPU=software`:
//! the software adapter) and read back; without a card the rows of its frames are missing.
//!
//! Run with `cargo bench -p atlas-runtime --bench heavy`, one size with `-- small` or `-- full`.
//! The sizes, the scene and the figures are the files of `heavy/`, which the test
//! `heavy_scene_reports_each_axis` runs at a small size.

#[path = "heavy/axes.rs"]
mod axes;
#[path = "heavy/card.rs"]
mod card;
#[path = "heavy/scene.rs"]
mod scene;

use std::time::{Duration, Instant};

use atlas_core::Result;
use atlas_rhi::Gpu;

use axes::{measure, Row, Value};
use card::Card;
use scene::{Folder, Sizes};

const SEED: u64 = 1;

const SMALL: Sizes = Sizes {
    bodies: 1_000,
    lights: 8,
    instances: 10_000,
    // Two parts share a buffer of 72 bytes a triangle: 4 MiB.
    triangles: (4 << 20) / 72,
    picture: 2048,
    settle: 30,
    ticks: 100,
    samples: 100,
    frame: (2560, 1440),
    // A frame at 60 Hz.
    budget: Duration::from_micros(16_667),
};

const FULL: Sizes = Sizes {
    bodies: 10_000,
    lights: 500,
    instances: 100_000,
    // A tick takes half a second on a busy machine, and the whole bench stays under three minutes.
    ticks: 50,
    ..SMALL
};

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    // `cargo test --benches` runs this too, without the flag: there is nothing to check here.
    if !arguments.iter().any(|a| a == "--bench") {
        return;
    }
    let asked: Vec<&String> = arguments.iter().filter(|a| !a.starts_with('-')).collect();
    let card = card();
    for (name, sizes) in [("small", SMALL), ("full", FULL)] {
        if !asked.is_empty() && !asked.iter().any(|a| name.contains(a.as_str())) {
            continue;
        }
        let start = Instant::now();
        println!(
            "\n{}: {} bodies, {} lights, {} instances, seed {SEED}",
            name, sizes.bodies, sizes.lights, sizes.instances
        );
        match table(&sizes, card.as_ref()) {
            Ok(rows) => rows.iter().for_each(print),
            Err(error) => {
                eprintln!("{name} does not run: {error}");
                std::process::exit(1);
            }
        }
        println!("{} took {:.0} s", name, start.elapsed().as_secs_f64());
    }
}

fn table(sizes: &Sizes, card: Option<&Card>) -> Result<Vec<Row>> {
    measure(&Folder::new(sizes, SEED)?, sizes, card)
}

fn card() -> Option<Card> {
    let software = std::env::var("ATLAS_TEST_GPU").is_ok_and(|v| v == "software");
    let gpu = if software {
        Gpu::headless_software()
    } else {
        Gpu::headless()
    };
    match gpu {
        Ok(gpu) => {
            let card = Card::new(gpu);
            println!("card: {}", card.name());
            Some(card)
        }
        Err(error) => {
            println!("no card, no frames of it: {error}");
            None
        }
    }
}

fn print(row: &Row) {
    print!("{}  {:<36}", row.goal, row.what);
    match &row.value {
        Value::Times(t) => {
            let ms = |d: Duration| d.as_secs_f64() * 1.0e3;
            println!(
                "fastest {:>9.3}  median {:>9.3}  p99 {:>9.3}  worst {:>9.3} ms, {} samples",
                ms(t.fastest),
                ms(t.median),
                ms(t.p99),
                ms(t.worst),
                t.samples
            );
        }
        Value::Count(n) => println!("{n}"),
        Value::Text(text) => println!("{}", text.trim_end().replace('\n', "\n       ")),
    }
}

//! Boids: a flock of thousands of agents on the Atlas ECS, spatial grid and instanced renderer.
//!
//! ```text
//! cargo run -p example-boids-10k --release                       # window, 10 000 boids
//! cargo run -p example-boids-10k --release -- --frames 600       # window, stop after 600 frames
//! cargo run -p example-boids-10k --release -- --bench --ticks 300 --threads 4
//! cargo run -p example-boids-10k --release -- --snapshot a.png   # no window, picture after 300 ticks
//! ```
//! Options: `--boids N`, `--ticks T`, `--threads K`, `--size WxH`, `--seed S`, `--no-vsync`, `--help`.
//! An unknown option, a missing value or an invalid value prints the usage text and exits with 2.

mod cli;
#[cfg(test)]
mod cli_tests;
mod flock;
mod view;

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use atlas_core::{AtlasError, Result};
use atlas_jobs::JobSystem;
use atlas_platform::{
    run_window, App, Flow, FrameContext, InputState, Key, NextFrame, PlatformEvent, Window,
    WindowApp, WindowConfig,
};
use atlas_render::{encode_png, DrawItem, MeshData, Renderer};
use atlas_rhi::{Gpu, PresentMode, Surface, TextureFormat, TextureUsage};

use crate::cli::{Args, Command, USAGE};
use crate::flock::{Flock, FlockParams, StepTimings};

/// Cone dimensions of one boid: radius, length, sides.
const BOID_SHAPE: (f32, f32, u32) = (0.22, 1.0, 6);

fn params(args: &Args) -> FlockParams {
    FlockParams {
        count: args.boids,
        ..FlockParams::default()
    }
}

fn millis(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn io_error(message: String) -> AtlasError {
    AtlasError::from(std::io::Error::other(message))
}

// ---- headless benchmark -----------------------------------------------------------------

fn run_bench(args: &Args) -> Result<()> {
    let jobs = JobSystem::new(args.threads)?;
    let mut flock = Flock::new(&params(args), args.seed)?;
    for _ in 0..20 {
        flock.step(&jobs)?; // warm-up
    }
    let mut sum = StepTimings::default();
    let mut worst = Duration::ZERO;
    let started = Instant::now();
    for _ in 0..args.ticks {
        let t = flock.step(&jobs)?;
        sum.gather += t.gather;
        sum.grid += t.grid;
        sum.query += t.query;
        sum.steer += t.steer;
        sum.integrate += t.integrate;
        worst = worst.max(t.total());
    }
    let wall = started.elapsed();
    let n = args.ticks.max(1) as f64;
    println!(
        "{} boids, {} threads, {} ticks, state hash {:016x}",
        flock.len(),
        args.threads,
        args.ticks,
        flock.state_hash()
    );
    println!(
        "per tick (ms): gather {:.3}, grid {:.3}, query {:.3}, steer {:.3}, integrate {:.3}, total {:.3} (worst {:.3})",
        millis(sum.gather) / n,
        millis(sum.grid) / n,
        millis(sum.query) / n,
        millis(sum.steer) / n,
        millis(sum.integrate) / n,
        millis(sum.total()) / n,
        millis(worst)
    );
    println!(
        "wall {:.3} ms per tick; alignment {:.3}",
        millis(wall) / n,
        flock.alignment()
    );
    Ok(())
}

// ---- snapshot ---------------------------------------------------------------------------

fn render_picture(
    gpu: &Gpu,
    renderer: &mut Renderer,
    target: &atlas_rhi::Texture,
    flock: &Flock,
    mesh: usize,
    items: &mut Vec<DrawItem>,
) -> Result<()> {
    view::draw_items(flock, mesh, items);
    let turn = flock.ticks() as f64 * 0.004;
    renderer.render(
        gpu,
        target,
        &view::camera(flock.params().world_half, turn),
        &view::light(),
        items,
        view::CLEAR,
    )
}

fn run_snapshot(args: &Args, path: &PathBuf) -> Result<()> {
    let jobs = JobSystem::new(args.threads)?;
    let mut flock = Flock::new(&params(args), args.seed)?;
    for _ in 0..args.ticks {
        flock.step(&jobs)?;
    }
    let gpu = Gpu::headless()?;
    let format = TextureFormat::Rgba8UnormSrgb;
    let mut renderer = Renderer::new(&gpu, format)?;
    let (radius, length, sides) = BOID_SHAPE;
    let mesh = renderer.add_mesh(&gpu, &MeshData::cone(radius, length, sides))?;
    let target = gpu.create_texture(
        "snapshot",
        args.size.0,
        args.size.1,
        format,
        TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
    )?;
    let mut items = Vec::new();
    render_picture(&gpu, &mut renderer, &target, &flock, mesh, &mut items)?;
    let pixels = gpu.read_texture(&target)?;
    std::fs::write(path, encode_png(args.size.0, args.size.1, &pixels)?)?;
    println!(
        "wrote {} ({} boids after {} ticks, alignment {:.3})",
        path.display(),
        flock.len(),
        flock.ticks(),
        flock.alignment()
    );
    let errors = gpu.take_errors();
    if errors.is_empty() {
        Ok(())
    } else {
        Err(io_error(errors.join("; ")))
    }
}

// ---- window -----------------------------------------------------------------------------

struct Graphics {
    gpu: Gpu,
    surface: Surface,
    renderer: Renderer,
    mesh: usize,
}

struct Demo {
    present: PresentMode,
    flock: Flock,
    jobs: JobSystem,
    graphics: Option<Graphics>,
    items: Vec<DrawItem>,
    accumulator: f64,
    frames_left: Option<u64>,
    frames: u64,
    skipped: u64,
    steps: u64,
    sim_time: Duration,
    render_time: Duration,
    frame_time: Duration,
    failure: Option<AtlasError>,
}

impl Demo {
    fn init(window: &Window, present: PresentMode) -> Result<Graphics> {
        let (gpu, surface) = Gpu::for_window(window.clone(), window.size(), present)?;
        let mut renderer = Renderer::new(&gpu, surface.format())?;
        let (radius, length, sides) = BOID_SHAPE;
        let mesh = renderer.add_mesh(&gpu, &MeshData::cone(radius, length, sides))?;
        let info = gpu.adapter_info();
        println!("adapter: {} ({})", info.name, info.backend);
        Ok(Graphics {
            gpu,
            surface,
            renderer,
            mesh,
        })
    }

    fn simulate(&mut self, delta: Duration) -> Result<()> {
        // Fixed steps at the simulation rate, at most four per frame so a hiccup cannot snowball.
        self.accumulator += delta.as_secs_f64().min(0.1);
        let dt = self.flock.params().dt;
        let mut taken = 0;
        while self.accumulator >= dt && taken < 4 {
            let timings = self.flock.step(&self.jobs)?;
            self.sim_time += timings.total();
            self.steps += 1;
            self.accumulator -= dt;
            taken += 1;
        }
        Ok(())
    }

    fn draw(&mut self, size: (u32, u32)) -> Result<bool> {
        let Some(g) = self.graphics.as_mut() else {
            return Ok(false);
        };
        if g.surface.size() != size {
            g.surface.resize(&g.gpu, size.0, size.1);
        }
        let Some(frame) = g.surface.acquire(&g.gpu)? else {
            return Ok(false);
        };
        render_picture(
            &g.gpu,
            &mut g.renderer,
            frame.texture(),
            &self.flock,
            g.mesh,
            &mut self.items,
        )?;
        g.gpu.present(frame);
        Ok(true)
    }
}

impl App for Demo {
    fn frame(&mut self, ctx: &FrameContext<'_>, input: &InputState) -> Flow {
        let closing = ctx
            .events
            .iter()
            .any(|e| matches!(e, PlatformEvent::CloseRequested));
        if self.failure.is_some() || closing || input.key_just_pressed(Key::Escape) {
            return Flow::Exit;
        }
        if let Err(error) = self.simulate(ctx.delta) {
            self.failure = Some(error);
            return Flow::Exit;
        }
        let drawn_at = Instant::now();
        match self.draw(ctx.size) {
            Ok(true) => {
                self.frames += 1;
                self.render_time += drawn_at.elapsed();
                if self.frames > 1 {
                    self.frame_time += ctx.delta;
                }
            }
            Ok(false) => self.skipped += 1,
            Err(error) => {
                self.failure = Some(error);
                return Flow::Exit;
            }
        }
        if let Some(left) = self.frames_left.as_mut() {
            *left = left.saturating_sub(1);
            if *left == 0 {
                return Flow::Exit;
            }
        }
        Flow::Continue
    }
}

impl WindowApp for Demo {
    fn window_ready(&mut self, window: &Window) {
        match Self::init(window, self.present) {
            Ok(graphics) => self.graphics = Some(graphics),
            Err(error) => self.failure = Some(error),
        }
    }

    fn next_frame(&mut self) -> NextFrame {
        NextFrame::Now
    }
}

/// Lends the demo to the window loop so its statistics survive the run.
struct Borrowed<'a>(&'a mut Demo);

impl App for Borrowed<'_> {
    fn frame(&mut self, ctx: &FrameContext<'_>, input: &InputState) -> Flow {
        self.0.frame(ctx, input)
    }
}

impl WindowApp for Borrowed<'_> {
    fn window_ready(&mut self, window: &Window) {
        self.0.window_ready(window);
    }

    fn next_frame(&mut self) -> NextFrame {
        self.0.next_frame()
    }
}

fn run_window_mode(args: &Args) -> Result<()> {
    let mut demo = Demo {
        present: args.present,
        flock: Flock::new(&params(args), args.seed)?,
        jobs: JobSystem::new(args.threads)?,
        graphics: None,
        items: Vec::new(),
        accumulator: 0.0,
        frames_left: args.frames,
        frames: 0,
        skipped: 0,
        steps: 0,
        sim_time: Duration::ZERO,
        render_time: Duration::ZERO,
        frame_time: Duration::ZERO,
        failure: None,
    };
    let mut config = WindowConfig {
        title: format!("Atlas: {} boids", args.boids),
        size: args.size,
        ..WindowConfig::default()
    };
    if args.hidden {
        config = config.hidden();
    }
    let result = run_window(&config, Borrowed(&mut demo));
    if demo.frames > 1 && demo.steps > 0 {
        let frames = (demo.frames - 1) as f64;
        println!(
            "{} frames presented, {} skipped, {} simulation steps",
            demo.frames, demo.skipped, demo.steps
        );
        println!(
            "average frame {:.2} ms ({:.0} fps); simulation {:.3} ms per step; draw submission {:.3} ms per frame (CPU)",
            millis(demo.frame_time) / frames,
            frames / demo.frame_time.as_secs_f64(),
            millis(demo.sim_time) / demo.steps as f64,
            millis(demo.render_time) / demo.frames as f64
        );
    }
    if let Some(g) = &demo.graphics {
        let errors = g.gpu.take_errors();
        if !errors.is_empty() {
            return Err(io_error(errors.join("; ")));
        }
        println!("GPU validation clean");
    }
    result?;
    match demo.failure.take() {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

fn main() -> ExitCode {
    let args = match cli::parse(std::env::args().skip(1)) {
        Ok(Command::Run(args)) => args,
        Ok(Command::Help) => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(error) => {
            eprintln!(
                "error: {error}
{USAGE}"
            );
            return ExitCode::from(2);
        }
    };
    let result = if args.bench {
        run_bench(&args)
    } else if let Some(path) = &args.snapshot {
        run_snapshot(&args, path)
    } else {
        run_window_mode(&args)
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

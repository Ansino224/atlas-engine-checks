//! A pile of cubes that falls and comes to rest on our own physics engine, beside Rapier.
//!
//! ```text
//! cargo run -p example-physics-pile --release                      # window, 1 000 cubes
//! cargo run -p example-physics-pile --release -- --cubes 5000
//! cargo run -p example-physics-pile --release -- --frames 600      # never shown, prints figures
//! cargo run -p example-physics-pile --release -- --frames 600 --capture a.png   # no window
//! ```
//! Space drops a layer of cubes, R starts again, B starts the same pile on the other engine (the
//! title bar says which). The mouse turns the camera with the right button held, the wheel zooms.
//! Only the window's own X closes it.

mod cli;
#[cfg(test)]
mod cli_tests;
mod scene;
#[cfg(test)]
mod scene_tests;
mod view;
#[cfg(test)]
mod view_tests;

use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use atlas_core::{AtlasError, Result};
use atlas_platform::{
    run_window, App, Flow, FrameContext, InputState, NextFrame, PlatformEvent, Window, WindowApp,
    WindowConfig,
};
use atlas_render::encode_png;
use atlas_rhi::{Gpu, PresentMode, Surface, TextureFormat};

use crate::cli::{Args, Command, USAGE};
use crate::scene::{Engine, Scene};
use crate::view::{title, Orbit, Picture};

/// The time a frame of a run without a window stands for.
const FRAME: Duration = Duration::from_nanos(16_666_667);
/// How often the title bar changes: often enough to follow, slow enough to read.
const TITLE_EVERY: Duration = Duration::from_millis(250);

/// The errors the graphics interface reported, as one.
fn check_gpu(gpu: &Gpu) -> Result<()> {
    let errors = gpu.take_errors();
    if !errors.is_empty() {
        return Err(std::io::Error::other(errors.join("; ")).into());
    }
    println!("GPU validation clean");
    Ok(())
}

/// Steps `frames` frames and writes the picture after them, without a window.
fn run_capture(args: &Args, frames: u32, path: &Path) -> Result<()> {
    let mut scene = Scene::new(Engine::Own, args.cubes, args.threads)?;
    for _ in 0..frames {
        scene.advance(FRAME)?;
    }
    println!(
        "{frames} frames: {}",
        title(scene.engine(), scene.figures())
    );
    let gpu = Gpu::headless()?;
    let camera = Orbit::around(scene.side()).camera();
    let pixels = Picture::new(&gpu, TextureFormat::Rgba8UnormSrgb)?
        .pixels(&gpu, &scene, &camera, args.size)?;
    std::fs::write(path, encode_png(args.size.0, args.size.1, &pixels)?)?;
    println!("wrote {}", path.display());
    check_gpu(&gpu)
}

/// Everything created once the window exists.
struct Graphics {
    window: Window,
    gpu: Gpu,
    surface: Surface,
    picture: Picture,
}

impl Graphics {
    fn new(window: &Window) -> Result<Self> {
        let (gpu, surface) = Gpu::for_window(window.clone(), window.size(), PresentMode::Vsync)?;
        let picture = Picture::new(&gpu, surface.format())?;
        Ok(Self {
            window: window.clone(),
            gpu,
            surface,
            picture,
        })
    }

    fn draw(&mut self, scene: &Scene, orbit: &Orbit, size: (u32, u32)) -> Result<()> {
        if self.surface.size() != size {
            self.surface.resize(size.0, size.1);
        }
        // No frame while the window is minimised or changes.
        if let Some(frame) = self.surface.acquire(&self.gpu)? {
            self.picture
                .draw(&self.gpu, frame.texture(), scene, &orbit.camera())?;
            self.gpu.present(frame);
        }
        Ok(())
    }
}

struct Demo {
    scene: Scene,
    orbit: Orbit,
    graphics: Option<Graphics>,
    /// The frames of a run that ends by itself.
    frames: Option<u32>,
    drawn: u32,
    since_title: Duration,
    failure: Option<AtlasError>,
}

impl Demo {
    fn next(&mut self, ctx: &FrameContext<'_>, input: &InputState) -> Result<()> {
        let engine = self.scene.engine();
        self.scene.press(input)?;
        if self.scene.engine() != engine {
            self.since_title = TITLE_EVERY; // the title says the engine at once
        }
        self.orbit.steer(input);
        self.scene.advance(ctx.delta)?;
        let Some(graphics) = &mut self.graphics else {
            return Ok(());
        };
        self.since_title += ctx.delta;
        if self.since_title >= TITLE_EVERY {
            self.since_title = Duration::ZERO;
            let text = title(self.scene.engine(), self.scene.figures());
            graphics.window.set_title(&text);
        }
        graphics.draw(&self.scene, &self.orbit, ctx.size)
    }
}

/// Lent to the window loop, so what it holds outlives the loop.
struct Lent<'a>(&'a mut Demo);

impl App for Lent<'_> {
    fn frame(&mut self, ctx: &FrameContext<'_>, input: &InputState) -> Flow {
        let closed = ctx
            .events
            .iter()
            .any(|e| matches!(e, PlatformEvent::CloseRequested));
        // The loop runs one frame more after an exit.
        let done = self.0.frames.is_some_and(|frames| self.0.drawn >= frames);
        if closed || done || self.0.failure.is_some() {
            return Flow::Exit;
        }
        if let Err(error) = self.0.next(ctx, input) {
            self.0.failure = Some(error);
            return Flow::Exit;
        }
        self.0.drawn = self.0.drawn.saturating_add(1);
        if self.0.frames.is_some_and(|frames| self.0.drawn >= frames) {
            return Flow::Exit;
        }
        Flow::Continue
    }
}

impl WindowApp for Lent<'_> {
    fn window_ready(&mut self, window: &Window) {
        match Graphics::new(window) {
            Ok(graphics) => self.0.graphics = Some(graphics),
            Err(error) => self.0.failure = Some(error),
        }
    }

    fn next_frame(&mut self) -> NextFrame {
        NextFrame::Now
    }
}

fn run_in_window(args: &Args) -> Result<()> {
    let scene = Scene::new(Engine::Own, args.cubes, args.threads)?;
    let mut config = WindowConfig {
        title: title(scene.engine(), scene.figures()),
        size: args.size,
        ..WindowConfig::default()
    };
    if args.frames.is_some() {
        config = config.hidden();
    }
    let mut demo = Demo {
        orbit: Orbit::around(scene.side()),
        scene,
        graphics: None,
        frames: args.frames,
        drawn: 0,
        since_title: Duration::ZERO,
        failure: None,
    };
    run_window(&config, Lent(&mut demo))?;
    if let Some(error) = demo.failure {
        return Err(error);
    }
    let figures = title(demo.scene.engine(), demo.scene.figures());
    println!("{} frames: {figures}", demo.drawn);
    demo.graphics.map_or(Ok(()), |g| check_gpu(&g.gpu))
}

fn main() -> ExitCode {
    let args = match cli::parse(std::env::args().skip(1)) {
        Ok(Command::Run(args)) => args,
        Ok(Command::Help) => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(error) => {
            eprintln!("error: {error}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let result = match (&args.capture, args.frames) {
        (Some(path), Some(frames)) => run_capture(&args, frames, path),
        _ => run_in_window(&args),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

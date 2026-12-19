//! Spinning cube: the first picture of Atlas in a real window.
//!
//! ```text
//! cargo run -p example-spinning-cube                       # window until closed or Escape
//! cargo run -p example-spinning-cube -- --frames 300       # window, stop after 300 frames
//! cargo run -p example-spinning-cube -- --snapshot a.png   # no window: one frame to a PNG
//! cargo run -p example-spinning-cube -- --stress-window    # resize, minimise and restore itself
//! cargo run -p example-spinning-cube -- --hidden --frames 30   # window never shown, no focus
//! ```

mod scene;

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use atlas_core::{AtlasError, Result};
use atlas_platform::{
    run_window, App, Flow, FrameContext, InputState, Key, NextFrame, PlatformEvent, Window,
    WindowApp, WindowConfig,
};
use atlas_render::{encode_png, Renderer};
use atlas_rhi::{Gpu, PresentMode, Surface};

use crate::scene::Scene;

/// Radians per second of the animation.
const SPEED: f64 = 0.8;

struct Args {
    stress: bool,
    hidden: bool,
    frames: Option<u64>,
    snapshot: Option<PathBuf>,
    size: (u32, u32),
}

fn parse_args() -> Args {
    let mut args = Args {
        stress: false,
        hidden: false,
        frames: None,
        snapshot: None,
        size: (1280, 720),
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--stress-window" => args.stress = true,
            "--hidden" => args.hidden = true,
            "--frames" => args.frames = it.next().and_then(|v| v.parse().ok()),
            "--snapshot" => args.snapshot = it.next().map(PathBuf::from),
            "--size" => {
                if let Some((w, h)) = it
                    .next()
                    .and_then(|v| v.split_once('x').map(|(w, h)| (w.to_owned(), h.to_owned())))
                {
                    if let (Ok(w), Ok(h)) = (w.parse(), h.parse()) {
                        args.size = (w, h);
                    }
                }
            }
            _ => {}
        }
    }
    args
}

/// Everything created once the window exists.
struct Graphics {
    gpu: Gpu,
    surface: Surface,
    renderer: Renderer,
    scene: Scene,
}

/// What the window stress run saw: it passes only if the window really changed size, was
/// minimised (zero size) and came back.
#[derive(Default)]
struct Stress {
    window: Option<Window>,
    sizes: Vec<(u32, u32)>,
    minimised: bool,
    restored: bool,
}

impl Stress {
    /// Drives the window from the frame counter and records what the frames report.
    fn step(&mut self, ctx: &FrameContext<'_>) {
        if !self.sizes.contains(&ctx.size) && ctx.size.0 > 0 {
            self.sizes.push(ctx.size);
        }
        if ctx.size.0 == 0 || ctx.size.1 == 0 {
            self.minimised = true;
        } else if self.minimised {
            self.restored = true;
        }
        let Some(window) = &self.window else { return };
        match ctx.frame {
            20 => window.request_size(800, 500),
            40 => window.request_size(1000, 600),
            60 => window.set_minimized(true),
            90 => window.set_minimized(false),
            110 => window.request_size(640, 360),
            _ => {}
        }
    }

    /// The verdict: sizes changed, a zero size was seen, and drawing resumed afterwards.
    fn verdict(&self, skipped: u64) -> Result<()> {
        println!(
            "window stress: sizes {:?}, minimised {}, restored {}, {} frames skipped",
            self.sizes, self.minimised, self.restored, skipped
        );
        if self.sizes.len() >= 3 && self.minimised && self.restored && skipped > 0 {
            Ok(())
        } else {
            Err(AtlasError::from(std::io::Error::other(
                "the window did not resize, minimise and restore as asked",
            )))
        }
    }
}

struct Demo {
    stress: Option<Stress>,
    graphics: Option<Graphics>,
    angle: f64,
    frames_left: Option<u64>,
    frames: u64,
    skipped: u64,
    total_time: Duration,
    failure: Option<AtlasError>,
}

impl Demo {
    fn new(frames: Option<u64>, stress: bool) -> Self {
        Self {
            stress: stress.then(Stress::default),
            graphics: None,
            angle: 0.0,
            frames_left: frames,
            frames: 0,
            skipped: 0,
            total_time: Duration::ZERO,
            failure: None,
        }
    }

    fn init(window: &Window) -> Result<Graphics> {
        let (gpu, surface) = Gpu::for_window(window.clone(), window.size(), PresentMode::Vsync)?;
        let mut renderer = Renderer::new(&gpu, surface.format())?;
        let scene = Scene::new(&mut renderer, &gpu)?;
        let info = gpu.adapter_info();
        println!("adapter: {} ({})", info.name, info.backend);
        Ok(Graphics {
            gpu,
            surface,
            renderer,
            scene,
        })
    }

    /// Draws and presents one frame; returns whether a frame was actually presented.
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
        g.renderer.render(
            &g.gpu,
            frame.texture(),
            &scene::camera(),
            &scene::light(),
            &g.scene.items(self.angle),
            scene::CLEAR,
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
        self.angle += ctx.delta.as_secs_f64() * SPEED;
        if let Some(stress) = self.stress.as_mut() {
            stress.step(ctx);
        }
        match self.draw(ctx.size) {
            Ok(true) => {
                self.frames += 1;
                if self.frames > 1 {
                    self.total_time += ctx.delta;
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
        match Self::init(window) {
            Ok(graphics) => self.graphics = Some(graphics),
            Err(error) => self.failure = Some(error),
        }
        if let Some(stress) = self.stress.as_mut() {
            stress.window = Some(window.clone());
        }
    }

    fn next_frame(&mut self) -> NextFrame {
        NextFrame::Now
    }
}

fn run_snapshot(path: &PathBuf, size: (u32, u32)) -> Result<()> {
    let gpu = Gpu::headless()?;
    let pixels = scene::snapshot(&gpu, size, 0.9)?;
    let png = encode_png(size.0, size.1, &pixels)?;
    std::fs::write(path, png)?;
    println!("wrote {} ({}x{})", path.display(), size.0, size.1);
    let errors = gpu.take_errors();
    if errors.is_empty() {
        Ok(())
    } else {
        Err(AtlasError::from(std::io::Error::other(errors.join("; "))))
    }
}

fn run_window_mode(args: &Args) -> Result<()> {
    let mut config = WindowConfig {
        title: "Atlas: spinning cube".to_owned(),
        size: args.size,
        ..WindowConfig::default()
    };
    if args.hidden {
        config = config.hidden();
    }
    let frames = args.frames.or(args.stress.then_some(150));
    let mut demo = Demo::new(frames, args.stress);
    let result = run_window_with(&config, &mut demo);
    if demo.frames > 1 {
        let average = demo.total_time.as_secs_f64() / (demo.frames - 1) as f64;
        println!(
            "{} frames presented, {} skipped, average {:.2} ms ({:.0} fps)",
            demo.frames,
            demo.skipped,
            average * 1000.0,
            1.0 / average
        );
    }
    if let Some(g) = &demo.graphics {
        let errors = g.gpu.take_errors();
        if !errors.is_empty() {
            return Err(AtlasError::from(std::io::Error::other(errors.join("; "))));
        }
        println!("GPU validation clean");
    }
    if let Some(stress) = &demo.stress {
        stress.verdict(demo.skipped)?;
    }
    result?;
    match demo.failure.take() {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

/// Runs the window loop with a borrowed demo so its statistics survive the run.
fn run_window_with(config: &WindowConfig, demo: &mut Demo) -> Result<()> {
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
    run_window(config, Borrowed(demo))
}

fn main() -> ExitCode {
    let args = parse_args();
    let result = match &args.snapshot {
        Some(path) => run_snapshot(path, args.size),
        None => run_window_mode(&args),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

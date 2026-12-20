//! The real window: events from `atlas-platform` into the session, the software surface shown
//! through the presenter of `atlas-ui-host`, with the viewport's 3D pass (drawn only when its
//! model or size changed) as a presenter layer **under** the interface: the interface image
//! carries a transparent hole over the viewport, so menus and popups stay on top. The only
//! place of the Studio that opens a window; the tests never reach it.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::{Duration, Instant};

use atlas_core::Result;
use atlas_platform::{
    run_window, App, CursorShape, Flow, FrameContext, InputState, NextFrame, PlatformEvent,
    VsyncMode, Window, WindowApp, WindowConfig,
};
use atlas_rhi::{Gpu, PresentMode, Surface as WindowSurface};
use atlas_ui_host::script::frames;
use atlas_ui_host::{Layer, PresentStats, Presenter};
use atlas_ui_text::TextBridge;

use crate::cli::WindowOptions;
use crate::session::Session;
use crate::shell::Studio;
use crate::viewport::composite::HoledImage;
use crate::viewport::render::ViewportRenderer;

/// Frames that are not counted in the statistics (the first full paint and the settling).
const WARMUP_FRAMES: u64 = 2; // fixed: the first frame paints everything and the list needs a second layout

/// The rest of the loop while nothing changes: how late the Studio sees what nothing wakes it for
/// (an agent's edit, a line of a run, a clock on the screen).
const REST: Duration = Duration::from_millis(100); // fixed: ten looks a second, below what a person notices
/// The pace while something moves that no event brings (a caret, a tooltip on its way).
const PACE: Duration = Duration::from_millis(16); // fixed: 60 looks a second
/// How long after an input the loop keeps [`PACE`].
const ACTIVE: Duration = Duration::from_secs(1); // fixed: longer than any hover or chord wait

struct Gfx {
    gpu: Gpu,
    surface: WindowSurface,
    presenter: Presenter,
    viewport: ViewportRenderer,
    /// The Game panel's last frame on the GPU, and its generation.
    game: Option<(atlas_rhi::Texture, u64)>,
}

/// Uploads the run's newest frame for the Game panel's layer when its generation moved; `true`
/// when it uploaded one (the window presents again).
fn upload_game(gfx: &mut Gfx, frame: &crate::play::Frame, generation: u64) -> Result<bool> {
    if gfx.game.as_ref().is_some_and(|(_, g)| *g == generation) {
        return Ok(false);
    }
    let fits = gfx
        .game
        .as_ref()
        .is_some_and(|(t, _)| (t.width(), t.height()) == (frame.width, frame.height));
    if !fits {
        let texture = gfx.gpu.create_texture(
            "game view",
            frame.width,
            frame.height,
            crate::viewport::render::FORMAT,
            atlas_rhi::TextureUsage::SAMPLED,
        )?;
        gfx.game = Some((texture, generation));
    }
    if let Some((texture, g)) = gfx.game.as_mut() {
        gfx.gpu.write_texture(texture, &frame.pixels)?;
        *g = generation;
    }
    Ok(true)
}

fn open(window: &Window, mode: PresentMode, gpu_timing: bool) -> Result<Gfx> {
    let (gpu, surface) = Gpu::for_window(window.clone(), window.size(), mode)?;
    let presenter = Presenter::new(&gpu, &surface)?;
    let mut viewport = ViewportRenderer::new(&gpu)?;
    if gpu_timing {
        // An adapter without timestamp queries measures nothing; the view still draws.
        let _ = viewport.renderer_mut().set_gpu_timing(&gpu, true);
    }
    Ok(Gfx {
        gpu,
        surface,
        presenter,
        viewport,
        game: None,
    })
}

/// What the 3D pass of one frame cost.
#[derive(Default)]
struct View3d {
    cpu: Duration,
    gpu_ms: f64,
    drawn: bool,
    /// Items the device refused (drawn as markers), by entity, for the console.
    problems: Vec<(String, atlas_core::AtlasError)>,
}

#[derive(Default)]
struct Stats {
    frames: u64,
    ui: Duration,
    paint: Duration,
    upload: Duration,
    present: Duration,
    view_cpu: Duration,
    view_gpu_ms: f64,
    view_passes: u64,
    /// The frames that declared the interface.
    declares: u64,
    total: Duration,
    worst: Duration,
    pixels: u64,
    uploaded: u64,
    first: Duration,
}

impl Stats {
    fn line(&self) -> String {
        let n = u32::try_from(self.frames.max(1)).unwrap_or(u32::MAX);
        let ms = |d: Duration| (d / n).as_secs_f64() * 1000.0;
        format!(
            "frames {} (first {:.2} ms, {} declared): ui {:.3} ms, paint {:.3} ms, upload {:.3} ms, present {:.3} ms, 3d passes {} (cpu {:.3} ms, gpu {:.3} ms per pass), total {:.3} ms (worst {:.3} ms), painted {} px and uploaded {} px per frame",
            self.frames,
            self.first.as_secs_f64() * 1000.0,
            self.declares,
            ms(self.ui),
            ms(self.paint),
            ms(self.upload),
            ms(self.present),
            self.view_passes,
            per_pass(self.view_cpu.as_secs_f64() * 1000.0, self.view_passes),
            per_pass(self.view_gpu_ms, self.view_passes),
            ms(self.total),
            self.worst.as_secs_f64() * 1000.0,
            self.pixels / self.frames.max(1),
            self.uploaded / self.frames.max(1),
        )
    }
}

#[expect(clippy::cast_precision_loss, reason = "a frame count")]
fn per_pass(total: f64, passes: u64) -> f64 {
    total / passes.max(1) as f64
}

struct StudioWindow {
    session: Session<Studio>,
    options: WindowOptions,
    gfx: Option<Gfx>,
    window: Option<Window>,
    script: VecDeque<String>,
    /// When the script's next statement runs (after a `wait`), and when it ended.
    script_at: Option<Instant>,
    script_ended: Option<Instant>,
    redraw: bool,
    /// When the last input came.
    input_at: Option<Instant>,
    /// What the last frame asked of the loop.
    next: NextFrame,
    frame: u64,
    stats: Stats,
    printed: bool,
    failure: Rc<RefCell<Option<String>>>,
    holed: HoledImage,
    /// The title last given to the window (the open scene, `*` while unsaved).
    title: String,
    /// The pointer's shape last given to the window.
    cursor: CursorShape,
    /// The window was last asked to hold the pointer.
    holding: bool,
    /// The scale last given to the session: the screen's times the interface scale.
    scale: f64,
}

impl StudioWindow {
    /// The app of a window not open yet.
    fn new(
        session: Session<Studio>,
        options: WindowOptions,
        failure: Rc<RefCell<Option<String>>>,
    ) -> Self {
        Self {
            session,
            options,
            gfx: None,
            window: None,
            script: VecDeque::new(),
            script_at: None,
            script_ended: None,
            redraw: true,
            input_at: None,
            next: NextFrame::Now,
            frame: 0,
            stats: Stats::default(),
            printed: false,
            failure,
            holed: HoledImage::default(),
            title: crate::chrome::PRODUCT.to_owned(),
            cursor: CursorShape::default(),
            holding: false,
            scale: 0.0,
        }
    }

    /// The script's next statement when its time came (a `wait` holds the next one in real
    /// time); notes when the script ended, and measures from there.
    fn next_statement(&mut self, now: Instant) -> Option<String> {
        if self.script_at.is_some_and(|at| now < at) {
            return None;
        }
        let statement = self.script.pop_front();
        if statement.is_none() && self.script_ended.is_none() {
            self.script_ended = Some(now);
            if self.options.seconds.is_some() {
                self.stats = Stats {
                    first: self.stats.first,
                    ..Stats::default()
                };
            }
        }
        statement
    }

    /// The time of `--seconds` is over.
    fn time_over(&self, now: Instant) -> bool {
        let span = self.options.seconds.map(Duration::from_secs);
        span.zip(self.script_ended)
            .is_some_and(|(span, ended)| now.saturating_duration_since(ended) >= span)
    }

    /// The events of a frame: the window's, the scale when it moved, and the script's next ones.
    fn frame_events(&mut self, ctx: &FrameContext<'_>, started: Instant) -> Vec<PlatformEvent> {
        // The interface scale (the person's preference, CU-2) multiplies the screen's own or
        // the forced one; a zoom key changes it, so the scale is given again when it moved.
        let ui = self.session.app().ui_scale();
        let scale = self.options.scale.unwrap_or(ctx.scale_factor) * ui;
        let mut events: Vec<PlatformEvent> = ctx
            .events
            .iter()
            .filter(|e| !matches!(e, PlatformEvent::ScaleChanged(_)))
            .cloned()
            .collect();
        if self.frame == 0 || (scale - self.scale).abs() > 1e-9 {
            events.insert(0, PlatformEvent::ScaleChanged(scale));
            self.scale = scale;
        }
        if let Some(statement) = self.next_statement(started) {
            // Converted now: the scale of the window is known only once it exists.
            if let Ok(steps) = frames(&statement, scale) {
                for step in steps {
                    events.extend(step.events);
                    self.script_at = Some(started + Duration::from_millis(step.wait_ms));
                }
            }
        }
        events
    }

    /// What the loop does after a frame: the next one at once while the picture moves (the
    /// display's sync paces it), [`PACE`] while something is on its way, else [`REST`]. A frame of
    /// a run and an input end a rest.
    fn after(&self, minimised: bool, view_drawn: bool) -> NextFrame {
        let app = self.session.app();
        let recent = self.input_at.is_some_and(|at| at.elapsed() < ACTIVE);
        let scripted = !self.script.is_empty();
        // The window could not take the last picture: it is offered again soon.
        let offered = self.redraw && self.gfx.is_some();
        if self.options.stats && !self.options.paced {
            NextFrame::Now
        } else if minimised && !scripted {
            NextFrame::After(REST)
        } else if app.unsettled() || (view_drawn && !offered) {
            NextFrame::Now
        } else if recent || scripted || offered || app.restless(self.session.host().router()) {
            NextFrame::After(PACE)
        } else {
            NextFrame::After(REST)
        }
    }

    fn mode(&self) -> PresentMode {
        if self.options.stats && !self.options.paced {
            PresentMode::Immediate
        } else {
            PresentMode::Vsync
        }
    }

    fn fail(&mut self, message: String) -> Flow {
        *self.failure.borrow_mut() = Some(message);
        Flow::Exit
    }

    /// Writes the thumbnail of the project saved in `root` from the viewport's last picture
    /// (the start screen shows it); a failure is a console line, never a stop.
    fn write_thumbnail(&mut self, root: &std::path::Path) {
        let host = self.session.host();
        let (Some(rect), Some(gfx)) = (self.session.app().viewport_rect(host.tree()), &self.gfx)
        else {
            return;
        };
        let (w, h) = (
            u32::try_from(rect.w).unwrap_or(0),
            u32::try_from(rect.h).unwrap_or(0),
        );
        let written = gfx
            .viewport
            .read(&gfx.gpu)
            .and_then(|rgba| crate::start::thumbnail::write(root, &rgba, w, h));
        if let Err(e) = written {
            let shared = self.session.app_mut().shared_mut();
            shared.report(crate::panel::Diagnostic::of(&e, None));
        }
    }

    /// Gives the window the title and the pointer's shape when they changed, and the pointer to
    /// hold while the view is looked around.
    fn dress(&mut self) {
        let title = self.session.app().window_title();
        if title != self.title {
            if let Some(window) = &self.window {
                window.set_title(&title);
            }
            self.title = title;
        }
        let cursor = self.session.app().cursor();
        if cursor != self.cursor {
            if let Some(window) = &self.window {
                window.set_cursor(cursor);
            }
            self.cursor = cursor;
        }
        // A hidden window never touches the person's pointer.
        let hold = self.session.app().wants_pointer() && !self.options.hidden;
        if hold != self.holding {
            let caught = self.window.as_ref().is_some_and(|w| w.hold_pointer(hold));
            self.session.app_mut().set_pointer_held(caught);
            self.holding = hold;
        }
    }

    fn present(
        &mut self,
        ctx: &FrameContext<'_>,
        damage: &[atlas_ui::layout::PhysRect],
        view3d: &mut View3d,
    ) -> Result<(Duration, Duration, u64)> {
        let mode = self.mode();
        let Some(window) = self.window.clone() else {
            return Ok((Duration::ZERO, Duration::ZERO, 0));
        };
        let host = self.session.host();
        let app = self.session.app();
        let rect = app.viewport_rect(host.tree());
        // The Game panel in front instead of the viewport: the run's frame is the layer.
        let game = rect
            .is_none()
            .then(|| app.game_picture(host.tree()))
            .flatten();
        // No hole before the run's first frame: the panel shows its background.
        let hole = rect.or_else(|| game.map(|(r, _)| r));
        self.holed.set_frame(app.play_frame());
        // The UI image goes over the 3D layer with a transparent hole where the view is.
        let (image, damage) = match hole {
            Some(r) => self.holed.update(host.surface(), damage, host.tree(), r),
            None if self.holed.reset() => (host.surface(), vec![host.surface().bounds()]),
            None => (host.surface(), damage.to_vec()),
        };
        let view = &self.session.app().shared().view;
        let mut shown: Result<PresentStats> = Ok(PresentStats::default());
        let mut uploaded = Vec::new();
        if let Some(gfx) = self.gfx.as_mut() {
            if gfx.surface.size() != ctx.size {
                gfx.surface.resize(&gfx.gpu, ctx.size.0, ctx.size.1);
                self.redraw = true;
            }
            if let Some(r) = rect {
                let size = (
                    u32::try_from(r.w).unwrap_or(0),
                    u32::try_from(r.h).unwrap_or(0),
                );
                let started = Instant::now();
                view3d.drawn = gfx.viewport.draw(&gfx.gpu, view, size)?;
                view3d.cpu = started.elapsed();
                view3d.problems = gfx.viewport.take_problems();
                uploaded = gfx.viewport.take_uploaded();
                if view3d.drawn {
                    view3d.gpu_ms = gfx
                        .viewport
                        .renderer_mut()
                        .gpu_timings()
                        .iter()
                        .map(|t| t.1)
                        .sum();
                }
            }
            let mut fresh = false;
            if let Some((_, frame)) = game {
                fresh = upload_game(gfx, frame, app.game_generation())?;
            }
            let game_layer = game
                .zip(gfx.game.as_ref())
                .map(|((rect, _), (texture, _))| Layer { texture, rect });
            let layers: Vec<Layer<'_>> = rect
                .zip(gfx.viewport.texture())
                .map(|(rect, texture)| Layer { texture, rect })
                .into_iter()
                .chain(game_layer)
                .collect();
            shown = gfx.presenter.present_layers(
                &gfx.gpu,
                &mut gfx.surface,
                image,
                &damage,
                self.redraw || view3d.drawn || fresh,
                &layers,
            );
        }
        // The GPU holds what the pass uploaded: the decoded pixels are not kept (L-scene-render-06).
        if !uploaded.is_empty() {
            self.session.app_mut().release_pixels(&uploaded);
        }
        let Ok(stats) = shown else {
            // The surface was lost: recreate the device, the surface and the presenter, with
            // the released pixels read again for the new renderer's uploads.
            self.gfx = Some(open(&window, mode, self.options.stats)?);
            self.session.app_mut().restore_pixels();
            self.redraw = true;
            return Ok((Duration::ZERO, Duration::ZERO, 0));
        };
        if stats.presented {
            self.redraw = false;
        } else if stats.retry {
            self.redraw = true;
        }
        Ok((stats.upload, stats.present, stats.uploaded_px))
    }
}

/// Gives the status bar the editor's own frame rate (L-studio-58): `interval` since the frame
/// before, `work` the time this frame took.
fn feed_frame_rate(session: &mut Session<Studio>, interval: Duration, work: Duration) {
    let rate = crate::chrome::FrameRate::of(interval, work);
    session.app_mut().set_frame_rate(rate);
}

impl App for StudioWindow {
    fn frame(&mut self, ctx: &FrameContext<'_>, _input: &InputState) -> Flow {
        let started = Instant::now();
        let events = self.frame_events(ctx, started);
        // The wall clock names the time of a saved version; nothing else reads it.
        let clock = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        self.session.app_mut().set_clock(clock);
        self.session.sync_images();
        let minimised = ctx.size.0 == 0 || ctx.size.1 == 0;
        self.session.app_mut().set_minimised(minimised);
        // What a rest ends with starts now: the rest passes first, so nothing begins in its past.
        let rested = self.next == NextFrame::After(REST);
        let mut dt = ctx.delta;
        let mut before = Vec::new();
        if rested && !events.is_empty() {
            before = self.session.frame(&[], dt).damage;
            dt = Duration::ZERO;
        }
        let mut report = self.session.frame(&events, dt);
        report.damage.extend(before);
        if self.frame > 0 && !events.is_empty() {
            self.input_at = Some(started);
        }
        if let Some(message) = &report.error {
            return self.fail(message.clone());
        }
        if events.iter().any(|e| {
            matches!(
                e,
                PlatformEvent::Resized { .. } | PlatformEvent::ScaleChanged(_)
            )
        }) || report.resized
        {
            self.redraw = true;
        }
        let mut view3d = View3d::default();
        let (upload, present, uploaded) = match self.present(ctx, &report.damage, &mut view3d) {
            Ok(times) => times,
            Err(e) => return self.fail(e.to_string()),
        };
        self.dress();
        if let Some(root) = self.session.app_mut().take_saved() {
            self.write_thumbnail(&root);
        }
        if !view3d.problems.is_empty() {
            let shared = self.session.app_mut().shared_mut();
            for (entity, error) in view3d.problems.drain(..) {
                shared.report(crate::panel::Diagnostic::of(&error, Some(&entity)));
            }
            shared.changed = true;
        }
        self.frame += 1;
        let total = started.elapsed();
        if !rested {
            feed_frame_rate(&mut self.session, ctx.delta, total);
        }
        if self.frame == 1 {
            self.stats.first = total;
        } else if self.frame > WARMUP_FRAMES && !report.minimised {
            let s = &mut self.stats;
            s.frames += 1;
            s.ui += report.ui_time;
            s.paint += report.paint_time;
            s.upload += upload;
            s.present += present;
            if view3d.drawn {
                s.view_passes += 1;
                s.view_cpu += view3d.cpu;
                s.view_gpu_ms += view3d.gpu_ms;
            }
            s.declares += u64::from(report.declared > 0);
            s.total += total;
            s.worst = s.worst.max(total);
            s.pixels += report.paint.pixels_written;
            s.uploaded += uploaded;
        }
        let done = report.close_requested
            || self.time_over(started)
            || self.options.frames.is_some_and(|n| self.frame >= n);
        if done && self.options.stats && !self.printed {
            self.printed = true;
            eprintln!("{}", self.stats.line()); // api-style: allow(print) the documented --stats output
        }
        self.next = self.after(minimised, view3d.drawn);
        if done {
            Flow::Exit
        } else {
            Flow::Continue
        }
    }
}

impl WindowApp for StudioWindow {
    fn window_ready(&mut self, window: &Window) {
        if let Some((w, h)) = self.options.size {
            window.request_size(w, h);
        }
        match open(window, self.mode(), self.options.stats) {
            Ok(gfx) => self.gfx = Some(gfx),
            Err(e) => *self.failure.borrow_mut() = Some(e.to_string()),
        }
        self.window = Some(window.clone());
        let waker = window.waker();
        let wake = crate::wake::Wake::new(move || waker.wake());
        self.session.app_mut().set_wake(&wake);
        // A dialog of a hidden window would be the only thing a person sees of it.
        if !self.options.hidden {
            if let Some(dialogs) = atlas_platform::system_dialogs(window) {
                self.session.app_mut().set_dialogs(dialogs);
            }
        }
    }

    fn next_frame(&mut self) -> NextFrame {
        self.next
    }
}

/// Opens the window and runs until it closes.
///
/// # Errors
/// The window or the event loop cannot be created, a script statement is not valid, or the
/// graphics layer failed for good.
pub fn run(options: &WindowOptions, text: TextBridge) -> std::result::Result<(), String> {
    let script: VecDeque<String> = match &options.script {
        Some(s) => {
            frames(s, 1.0).map_err(|e| e.to_string())?;
            s.split([';', '\n'])
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(str::to_owned)
                .collect()
        }
        None => VecDeque::new(),
    };
    let failure = Rc::new(RefCell::new(None));
    let mut session = crate::cli::studio_session(
        text,
        &options.session,
        options.project.as_deref(),
        options.state.as_deref(),
    )?;
    session.app_mut().shared_mut().play.set_background(true);
    if let Some(exe) = &options.runner {
        session
            .app_mut()
            .set_launcher(Box::new(crate::play::ProcessLauncher::new(exe.clone())));
    }
    // `--ui-scale` wins over the saved scale for this run (not saved).
    if (options.ui_scale - 1.0).abs() > 1e-9 {
        session
            .app_mut()
            .set_ui_scale((options.ui_scale * 100.0).round() as u32);
    }
    // The desktop's clipboard; without one (no session) copies stay in the Studio.
    match atlas_platform::SystemClipboard::open() {
        Ok(c) => session.app_mut().set_clipboard(Box::new(c)),
        Err(e) => session
            .app_mut()
            .shared_mut()
            .report(crate::panel::Diagnostic::of(&e, None)),
    }
    let mut app = StudioWindow::new(session, options.clone(), Rc::clone(&failure));
    app.script = script;
    let config = WindowConfig {
        title: crate::chrome::PRODUCT.to_owned(),
        vsync: if options.stats && !options.paced {
            VsyncMode::Off
        } else {
            VsyncMode::On
        },
        ..WindowConfig::default()
    };
    let config = if options.hidden {
        config.hidden()
    } else {
        config
    };
    run_window(&config, app).map_err(|e| e.to_string())?;
    let failed = failure.borrow_mut().take();
    failed.map_or(Ok(()), Err)
}

#[cfg(test)]
#[path = "window_tests.rs"]
mod tests;

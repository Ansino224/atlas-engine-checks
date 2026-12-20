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
    run_window, App, CursorShape, Flow, FrameContext, IconPicture, InputState, NextFrame,
    PlatformEvent, VsyncMode, Window, WindowApp, WindowConfig, WindowIcon,
};
use atlas_rhi::{Gpu, GpuErrors, PresentMode, Surface as WindowSurface};
use atlas_ui_host::script::frames;
use atlas_ui_host::{Layer, PresentStats, Presenter};
use atlas_ui_text::TextBridge;

use crate::cli::WindowOptions;
use crate::frame_stats::{PlayWatch, Stats};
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

fn open(window: &Window, mode: PresentMode, timing: bool, errors: &GpuErrors) -> Result<Gfx> {
    let (mut gpu, surface) = Gpu::for_window(window.clone(), window.size(), mode)?;
    gpu.send_errors_to(errors);
    let presenter = Presenter::new(&gpu, &surface)?;
    let mut viewport = ViewportRenderer::new(&gpu)?;
    if timing {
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
    problems: crate::viewport::render::Problems,
    /// What the pass drew, for the stats plate (only after a pass).
    stats: Option<atlas_render::FrameStats>,
}

struct StudioWindow {
    session: Session<Studio>,
    options: WindowOptions,
    gfx: Option<Gfx>,
    errors: GpuErrors, // of every device the window had
    window: Option<Window>,
    script: VecDeque<String>,
    /// When the script's next statement runs (after a `wait`), and when it ended.
    script_at: Option<Instant>,
    script_ended: Option<Instant>,
    /// When the input of this frame's script statement was due (its `wait` ended).
    due: Option<Instant>,
    /// When the frame before started and ended (its work and present done).
    began: Option<Instant>,
    ended: Option<Instant>,
    /// A run between its ask and its first picture (for `--stats`).
    play_watch: PlayWatch,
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
    /// The project folder whose picture is drawn on the next frame (not on the frame of the
    /// save, which has its own work).
    queued: Option<std::path::PathBuf>,
    /// The project picture drawn on an earlier frame, read back on a later one.
    shot: Option<Shot>,
    /// The tries to make a lost device again, and why it was lost while they last (L-rhi-08).
    recovery: atlas_rhi::DeviceRecovery,
    lost: Option<atlas_core::AtlasError>,
}

/// A project picture on its way (`hub.md` section 11.2): drawn on the GPU on frame `frame`, read
/// back on a later frame, when the pass has finished, so the read does not wait for it.
struct Shot {
    root: std::path::PathBuf,
    texture: atlas_rhi::Texture,
    frame: u64,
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
            errors: GpuErrors::default(),
            window: None,
            script: VecDeque::new(),
            script_at: None,
            script_ended: None,
            due: None,
            began: None,
            ended: None,
            play_watch: PlayWatch::Idle,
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
            queued: None,
            shot: None,
            recovery: atlas_rhi::DeviceRecovery::new(),
            lost: None,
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
            // The averages count the time after the script; the spread keeps the script's
            // frames, the inputs it measures.
            if self.options.seconds.is_some() {
                self.stats = std::mem::take(&mut self.stats).keep_spread();
            }
        }
        statement
    }

    /// Notes when a run is asked for (its copy starts or its process starts) and when the Game
    /// view first shows one of its pictures, for `--stats`.
    fn watch_play(&mut self, started: Instant) {
        use crate::play::PlayState;
        let app = self.session.app();
        let play = &app.shared().play;
        let generation = app.game_generation();
        let asked = play.copying().is_some()
            || !matches!(
                play.state(),
                PlayState::Stopped | PlayState::Crashed | PlayState::Unavailable
            );
        let due = self.due.unwrap_or(started);
        if let Some(took) = self.play_watch.step(asked, generation, due, Instant::now()) {
            self.stats.play.push(took);
        }
    }

    /// The spread of a counted frame: its work, its interval (a rest is the loop asking for
    /// nothing, so its interval is no late frame) and its input's latency.
    fn time(&mut self, started: Instant, total: Duration, rested: bool) {
        let s = &mut self.stats;
        s.work.push(total);
        if let (false, Some(began)) = (rested, self.began) {
            s.interval.push(started.saturating_duration_since(began));
        }
        if let Some(due) = self.due {
            s.latency
                .push(Instant::now().saturating_duration_since(due));
        }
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
        // The statement was due when its wait ended, and never before the loop was free again
        // (an input that came during the frame before is the earliest this one could see).
        let due = self
            .script_at
            .max(self.ended)
            .unwrap_or(started)
            .min(started);
        if let Some(statement) = self.next_statement(started) {
            // A script may lose the device or the surface, as a driver reset or a display
            // change would (L-rhi-08).
            if let Some(gfx) = self.gfx.as_mut() {
                match statement.trim() {
                    "lose-device" => {
                        let _ = gfx.gpu.inject_loss();
                    }
                    "lose-surface" => gfx.surface.inject_lost(),
                    _ => {}
                }
            }
            // Converted now: the scale of the window is known only once it exists.
            if let Ok(steps) = frames(&statement, scale) {
                if steps.iter().any(|s| !s.events.is_empty()) {
                    self.due = Some(due);
                }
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
            // A script's next input comes when its wait ends, as a person's would: the rest
            // ends then, not at the next pace.
            let wait = self
                .script_at
                .filter(|_| scripted)
                .map_or(PACE, |at| at.saturating_duration_since(Instant::now()));
            NextFrame::After(wait.min(PACE))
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

    /// The project picture, one step a frame so no frame carries two: a picture the Studio
    /// asks for (`drawn`: the viewport drew this frame) is queued; on the next frame it is drawn
    /// clean at 1920 by 1080; on the one after it is read back, when the GPU pass has ended, and
    /// given to the Studio's writer (encoded and written on its thread). A failure is a console
    /// line, never a stop.
    fn picture(&mut self, drawn: bool) {
        let Some(gfx) = self.gfx.as_mut() else {
            return;
        };
        let problem = if let Some(shot) = self.shot.take() {
            if shot.frame == self.frame {
                self.shot = Some(shot);
                return;
            }
            let (width, height) = (shot.texture.width(), shot.texture.height());
            match gfx.gpu.read_texture(&shot.texture) {
                Ok(rgba) => {
                    let picture = crate::start::thumbnail::Picture {
                        width,
                        height,
                        rgba,
                    };
                    self.session.app_mut().write_picture(shot.root, picture);
                    None
                }
                Err(e) => Some(e),
            }
        } else {
            let Some(root) = self.queued.take() else {
                self.queued = self.session.app_mut().take_picture(drawn);
                return;
            };
            let view = &self.session.app().shared().view;
            let size = crate::start::thumbnail::PICTURE_SIZE;
            match gfx.viewport.draw_picture(&gfx.gpu, view, size) {
                Ok(texture) => {
                    let frame = self.frame;
                    self.shot = Some(Shot {
                        root,
                        texture,
                        frame,
                    });
                    None
                }
                Err(e) => Some(e),
            }
        };
        if let Some(e) = problem {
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
        // A lost device is made again before anything draws on it (L-rhi-08).
        if let Some(Err(error)) = self.gfx.as_ref().map(|g| g.gpu.check_device()) {
            self.gfx = None;
            self.reopen(&window, mode, Some(error))?;
            return Ok((Duration::ZERO, Duration::ZERO, 0));
        }
        if self.gfx.is_none() && self.lost.is_some() {
            self.reopen(&window, mode, None)?;
            return Ok((Duration::ZERO, Duration::ZERO, 0));
        }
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
                    view3d.stats = Some(gfx.viewport.renderer_mut().last_stats());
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
        let stats = match shown {
            Ok(stats) => stats,
            Err(error) => {
                self.gfx = None;
                self.reopen(&window, mode, Some(error))?;
                return Ok((Duration::ZERO, Duration::ZERO, 0));
            }
        };
        if stats.presented {
            self.redraw = false;
        } else if stats.retry {
            self.redraw = true;
        }
        Ok((stats.upload, stats.present, stats.uploaded_px))
    }

    /// The device or the surface was lost (`error`; `None`: a try again after a failed one):
    /// make the device, the surface and the presenter again, with the released pixels read
    /// again for the new renderer's uploads, within the budget of [`DeviceRecovery`]; one line
    /// in the console (L-rhi-08).
    ///
    /// # Errors
    /// `ATL-RHI-0010` when the device was lost too often or cannot be made again.
    fn reopen(
        &mut self,
        window: &Window,
        mode: PresentMode,
        error: Option<atlas_core::AtlasError>,
    ) -> Result<()> {
        let now = Instant::now();
        if let Some(error) = error {
            self.recovery.lost(now, &error.to_string())?;
            self.lost = Some(error);
        }
        self.redraw = true;
        if !self.recovery.may_try(now) {
            return Ok(());
        }
        self.session.app_mut().set_device(None); // a lost device closes with its last user
        match open(window, mode, self.options.stats, &self.errors) {
            Ok(gfx) => {
                self.session.app_mut().set_device(Some(&gfx.gpu));
                self.gfx = Some(gfx);
                self.recovery.recovered();
                self.session.app_mut().restore_pixels();
                if let Some(error) = self.lost.take() {
                    let shared = self.session.app_mut().shared_mut();
                    shared.report(crate::panel::Diagnostic::of(&error, None));
                    shared.changed = true;
                }
                Ok(())
            }
            Err(e) => self.recovery.failed(now, &e),
        }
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
        self.picture(view3d.drawn);
        if let Some(stats) = view3d.stats.take() {
            self.session.app_mut().set_scene_stats(stats);
        }
        let app = self.session.app_mut();
        crate::gpu_errors::report(app, &mut view3d.problems, &self.errors);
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
            self.time(started, total, rested);
        }
        self.watch_play(started);
        self.due = None;
        self.began = Some(started);
        self.ended = Some(Instant::now());
        let done = report.close_requested
            || self.time_over(started)
            || self.options.frames.is_some_and(|n| self.frame >= n);
        if done && self.options.stats && !self.printed {
            self.printed = true;
            eprintln!("{}", self.stats.line()); // api-style: allow(print) the documented --stats output
            eprintln!("{}", self.stats.spread(PACE)); // api-style: allow(print) the documented --stats output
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
        crate::shell::mark_window(window, self.options.project.as_deref()); // the taskbar menu (WID-3)
        if let Some((w, h)) = self.options.size {
            window.request_size(w, h);
        }
        match open(window, self.mode(), self.options.stats, &self.errors) {
            Ok(gfx) => self.gfx = Some(gfx),
            Err(e) => *self.failure.borrow_mut() = Some(e.to_string()),
        }
        self.window = Some(window.clone());
        let waker = window.waker();
        let wake = crate::wake::Wake::new(move || waker.wake());
        self.session.app_mut().set_wake(&wake);
        let gpu = self.gfx.as_ref().map(|g| &g.gpu);
        self.session.app_mut().set_device(gpu);
        // A dialog of a hidden window would be the only thing a person sees of it.
        if !self.options.hidden {
            if let Some(dialogs) = atlas_platform::system_dialogs(window) {
                self.session.app_mut().set_dialogs(dialogs);
            }
            // Delete in Files moves files to the system's Recycle Bin; without one it offers none.
            if atlas_platform_glue::has_recycle_bin() {
                let bin = crate::panels::files::edit::SystemBin;
                self.session.app_mut().shared_mut().bin = Some(Box::new(bin));
            }
        }
    }

    fn next_frame(&mut self) -> NextFrame {
        self.next
    }
}

/// The script statements that lose the device or the surface, as a driver reset or a display
/// change would (L-rhi-08).
const LOSSES: [&str; 2] = ["lose-device", "lose-surface"]; // fixed: the statement names of the loss checks

/// Opens the window and runs until it closes.
///
/// # Errors
/// The window or the event loop cannot be created, a script statement is not valid, or the
/// graphics layer failed for good.
pub fn run(options: &WindowOptions, text: TextBridge) -> std::result::Result<(), String> {
    let script: VecDeque<String> = match &options.script {
        Some(s) => {
            let statements: VecDeque<String> = s
                .split([';', '\n'])
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(str::to_owned)
                .collect();
            // The loss statements are the window's own; the rest are input.
            let input: Vec<&str> = statements
                .iter()
                .map(String::as_str)
                .filter(|t| !LOSSES.contains(t))
                .collect();
            frames(&input.join(";"), 1.0).map_err(|e| e.to_string())?;
            statements
        }
        None => VecDeque::new(),
    };
    let failure = Rc::new(RefCell::new(None));
    let mut session = crate::cli::window_session(text, options)?;
    session.app_mut().set_background(true);
    crate::child::wire(session.app_mut(), options);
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
    let title = session.app().window_title();
    let mut app = StudioWindow::new(session, options.clone(), Rc::clone(&failure));
    app.script = script;
    run_window(&window_config(options, title), app).map_err(|e| e.to_string())?;
    let failed = failure.borrow_mut().take();
    failed.map_or(Ok(()), Err)
}

/// The engine's app icon (`atlas_image::brand::app_icon`) at the window's two sizes; `None`, the
/// system's icon, only if it cannot be drawn.
pub(crate) fn app_icon() -> Option<WindowIcon> {
    let picture = |side| {
        let image = atlas_image::brand::app_icon(side).ok()?;
        IconPicture::new(side, image.rgba().to_vec()).ok()
    };
    Some(WindowIcon {
        small: picture(WindowIcon::SMALL)?,
        large: picture(WindowIcon::LARGE)?,
    })
}

/// The window the Studio opens for `options`, titled `title` from its first frame.
fn window_config(options: &WindowOptions, title: String) -> WindowConfig {
    let config = WindowConfig {
        title,
        vsync: if options.stats && !options.paced {
            VsyncMode::Off
        } else {
            VsyncMode::On
        },
        icon: app_icon(),
        ..WindowConfig::default()
    };
    if options.hidden {
        config.hidden()
    } else {
        config
    }
}

#[cfg(test)]
#[path = "window_tests.rs"]
mod tests;

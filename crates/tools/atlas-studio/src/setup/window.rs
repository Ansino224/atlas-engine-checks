//! The real window of the setup and of the uninstaller: fixed in size, the software surface shown
//! through the presenter. No test reaches it.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use atlas_core::Result;
use atlas_platform::{
    run_window, App, Flow, FrameContext, InputState, NextFrame, PlatformEvent, Window, WindowApp,
    WindowConfig,
};
use atlas_rhi::{Gpu, PresentMode, Surface};
use atlas_ui::layout::PhysRect;
use atlas_ui_host::Presenter;

use super::{view, SetupApp};
use crate::cli::SetupOptions;
use crate::session::Session;

const PACE: Duration = Duration::from_millis(16); // fixed: 60 looks a second, for a bar that moves
const MOST_LOST: u32 = 120; // fixed: losses with no picture between them before it gives up, two seconds at PACE

struct Gfx {
    gpu: Gpu,
    surface: Surface,
    presenter: Presenter,
}

fn open(window: &Window) -> Result<Gfx> {
    let (gpu, surface) = Gpu::for_window(window.clone(), window.size(), PresentMode::Vsync)?;
    let presenter = Presenter::new(&gpu, &surface)?;
    Ok(Gfx {
        gpu,
        surface,
        presenter,
    })
}

/// How the window ended: the exit code, or why it could not be shown.
type Ended = Rc<RefCell<std::result::Result<u8, String>>>;

struct SetupWindow {
    session: Session<SetupApp>,
    /// The scale of `--scale`, else the screen's.
    forced: Option<f64>,
    scale: f64,
    frames: Option<u64>,
    frame: u64,
    hidden: bool,
    window: Option<Window>,
    gfx: Option<Gfx>,
    redraw: bool,
    lost: u32,
    ended: Ended,
}

impl SetupWindow {
    /// Shows the frame; a lost device or surface is made again on the next one. A picture that
    /// was shown ends the row of lost ones.
    fn present(&mut self, size: (u32, u32), damage: &[PhysRect]) -> Result<()> {
        if self.gfx.is_none() {
            self.gfx = self.window.as_ref().map(open).transpose()?;
            self.redraw = true;
        }
        let Some(gfx) = self.gfx.as_mut() else {
            return Ok(());
        };
        if gfx.surface.size() != size {
            gfx.surface.resize(size.0, size.1);
            self.redraw = true;
        }
        let image = self.session.host().surface();
        let shown =
            gfx.presenter
                .present(&gfx.gpu, &mut gfx.surface, image, damage, self.redraw)?;
        if shown.presented || shown.retry {
            self.redraw = shown.retry;
        }
        if shown.presented {
            self.lost = 0;
        }
        Ok(())
    }
}

impl App for SetupWindow {
    fn frame(&mut self, ctx: &FrameContext<'_>, _: &InputState) -> Flow {
        let scale = self.forced.unwrap_or(ctx.scale_factor);
        let working = self.session.app().working();
        // The work is never cut in the middle: a close is not heard while it runs.
        let mut events: Vec<PlatformEvent> = ctx
            .events
            .iter()
            .filter(|e| !matches!(e, PlatformEvent::ScaleChanged(_)))
            .filter(|e| !(working && matches!(e, PlatformEvent::CloseRequested)))
            .cloned()
            .collect();
        if (scale - self.scale).abs() > 1e-9 {
            events.insert(0, PlatformEvent::ScaleChanged(scale));
            self.scale = scale;
        }
        let report = self.session.frame(&events, ctx.delta);
        self.redraw |= report.resized;
        self.frame += 1;
        let mut failure = report.error;
        if ctx.size.0 > 0 && ctx.size.1 > 0 {
            if let Err(error) = self.present(ctx.size, &report.damage) {
                self.gfx = None;
                self.lost += 1;
                failure = failure.or((self.lost > MOST_LOST).then(|| error.to_string()));
            }
        }
        let app = self.session.app();
        let over = self.frames.is_some_and(|n| self.frame >= n);
        let ends = failure.is_some() || report.close_requested || over;
        if app.working() || !ends {
            return Flow::Continue;
        }
        *self.ended.borrow_mut() = failure.map_or(Ok(app.exit_code()), Err);
        Flow::Exit
    }
}

impl WindowApp for SetupWindow {
    fn window_ready(&mut self, window: &Window) {
        self.window = Some(window.clone());
        let waker = window.waker();
        let wake = crate::wake::Wake::new(move || waker.wake());
        self.session.app_mut().set_wake(&wake);
        // A dialog of a hidden window would be the only thing a person sees of it.
        if !self.hidden {
            if let Some(dialogs) = atlas_platform::system_dialogs(window) {
                self.session.app_mut().set_dialogs(dialogs);
            }
        }
    }

    fn next_frame(&mut self) -> NextFrame {
        NextFrame::After(PACE)
    }
}

/// Opens the window of `session` and runs until it closes; returns the exit code.
///
/// # Errors
/// The window cannot be created or shown.
pub(super) fn run(
    session: Session<SetupApp>,
    options: &SetupOptions,
) -> std::result::Result<u8, String> {
    let config = WindowConfig {
        title: session.app().title(),
        size: view::window_size(session.app().task()),
        resizable: false,
        icon: crate::window::app_icon(),
        ..WindowConfig::default()
    };
    let config = if options.hidden {
        config.hidden()
    } else {
        config
    };
    let ended: Ended = Rc::new(RefCell::new(Ok(0)));
    let app = SetupWindow {
        session,
        forced: options.scale,
        scale: 0.0,
        frames: options.frames,
        frame: 0,
        hidden: options.hidden,
        window: None,
        gfx: None,
        redraw: true,
        lost: 0,
        ended: Rc::clone(&ended),
    };
    run_window(&config, app).map_err(|error| error.to_string())?;
    let code = ended.borrow().clone();
    code
}

//! The window of a game whose surface or device is lost, through the presenter and the loop a real
//! window has (runtime robustness RR-4 and RR-5): the frame is skipped, what was lost is made
//! again and the game goes on with its state. The window is `atlas_rhi::TestWindow`, whose faults
//! are the test's; each device is a software one of the test's own, because a loss ends it.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::time::Duration;

use atlas_core::AtlasError;
use atlas_platform::{Flow, FrameDriver, PlatformEvent};
use atlas_rhi::{Gpu, SurfaceFault, TestWindow};

use crate::project::run_project;
use crate::window::{project_window, GpuPresenter, WindowSource};
use crate::window_recovery::Reload;
use crate::window_recovery_tests::Folder;
use crate::{LoopOptions, ProjectSource, WindowLoop};

/// The window: small, so the software adapter draws it fast.
const SIZE: (u32, u32) = (64, 36);

/// The frames after which a test calls a run that should end endless.
const ENDLESS: usize = 200;

/// A game in a window of the test.
pub(crate) struct Game {
    pub(crate) window: TestWindow,
    looped: WindowLoop<WindowSource, GpuPresenter>,
    driver: FrameDriver,
    reload: Reload,
    _folder: Folder,
}

impl Game {
    /// The game after its first frames; `None` with a message on a machine without the adapter.
    pub(crate) fn new() -> Option<Self> {
        let mut game = Self::with(|_| {}).inspect_err(|e| {
            assert_eq!(e.code().to_string(), "ATL-RHI-0001", "{e}");
            eprintln!("skipping the GPU test: {e}"); // api-style: allow(print) a skipped test says so
        });
        if let Ok(game) = &mut game {
            assert_eq!(game.frames(3), Flow::Continue);
            assert_eq!(game.looped.stats().presented, 3);
        }
        game.ok()
    }

    /// The game before its first frame, each of its devices given to `device` first.
    fn with(device: fn(&Gpu)) -> Result<Self, AtlasError> {
        let folder = Folder::new();
        let run = run_project(folder.path(), |_| {}).unwrap();
        let (source, mut presenter) = project_window(run, ProjectSource::new).unwrap();
        let window = TestWindow::new();
        let opened = window.clone();
        presenter.start(Box::new(move || {
            let gpu = Gpu::headless_software()?;
            device(&gpu);
            Ok((gpu, opened.surface(SIZE)))
        }))?;
        Ok(Self {
            window,
            reload: presenter.reload(),
            looped: WindowLoop::new(source, presenter, LoopOptions::default()),
            driver: FrameDriver::new(SIZE, 1.0),
            _folder: folder,
        })
    }

    /// `n` frames, 20 ms apart; what the last one said.
    pub(crate) fn frames(&mut self, n: usize) -> Flow {
        let mut flow = Flow::Continue;
        for _ in 0..n {
            self.looped.source_mut().serve(&self.reload);
            flow = self
                .driver
                .step(&mut self.looped, Duration::from_millis(20));
            if flow == Flow::Exit {
                break;
            }
        }
        flow
    }

    pub(crate) fn resize(&mut self, width: u32, height: u32) {
        self.driver.push(PlatformEvent::Resized { width, height });
    }

    /// The pixels the window shows.
    pub(crate) fn picture(&self) -> Vec<u8> {
        let gpu = self.looped.presenter().gpu().unwrap();
        self.window.picture(gpu).unwrap()
    }

    fn presented(&self) -> u64 {
        self.looped.stats().presented
    }

    pub(crate) fn made_again(&self) -> u64 {
        self.looped.presenter().recoveries()
    }

    /// The run ends within [`ENDLESS`] frames; its error.
    fn ends(&mut self) -> AtlasError {
        assert_eq!(self.frames(ENDLESS), Flow::Exit, "the run goes on for ever");
        self.looped.take_failure().unwrap()
    }
}

#[test]
fn a_lost_surface_is_made_again_and_the_run_goes_on() {
    let Some(mut game) = Game::new() else { return };
    let (before, ticks) = (game.picture(), game.looped.stats().ticks);
    for (fault, skips) in [
        (SurfaceFault::Lost, 1),
        (SurfaceFault::Refused, 1),
        (SurfaceFault::Outdated, 0),
        (SurfaceFault::Timeout, 1),
    ] {
        let shown = game.presented();
        game.window.fault(fault);
        assert_eq!(game.frames(2), Flow::Continue);
        let expected = shown + 2 - skips;
        assert_eq!(game.presented(), expected, "{fault:?} skips {skips}");
        assert!(game.picture() == before, "{fault:?}: the same picture");
    }
    assert!(game.looped.stats().ticks > ticks, "the game went on");
    assert_eq!(game.made_again(), 0, "the device is the same");
    assert_eq!(game.window.most_alive(), 1);
    assert!(game.looped.presenter().take_gpu_errors().is_empty());
}

#[test]
fn three_lost_surfaces_in_a_row_make_the_device_again() {
    let Some(mut game) = Game::new() else { return };
    let before = game.picture();
    for _ in 0..atlas_rhi::SURFACE_LOSSES_IN_A_ROW {
        game.window.fault(SurfaceFault::Lost);
    }
    assert_eq!(game.frames(6), Flow::Continue);
    assert_eq!(game.made_again(), 1);
    assert!(
        game.picture() == before,
        "the same picture on the new device"
    );
    assert_eq!(game.window.most_alive(), 1, "one surface at a time");
    assert!(game.looped.presenter().take_gpu_errors().is_empty());
}

#[test]
fn three_lost_surfaces_in_a_row_end_with_the_graphics_message() {
    let Some(mut game) = Game::new() else { return };
    let shown = game.presented();
    game.window.always(Some(SurfaceFault::Lost));
    let error = game.ends();
    assert_eq!(error.code().to_string(), "ATL-RHI-0010", "{error}");
    // The sentence and the exit code of it are tests of `shown_failure`.
    assert_eq!(crate::shown_failure::exit_code(&error, true), 1);
    assert_eq!(game.presented(), shown);
    assert_eq!(game.window.most_alive(), 1);
}

/// A window whose size is refused for good: the graphics library panics when it is asked for an
/// image of a surface it could never make ready.
#[test]
fn a_surface_that_refuses_every_size_ends_the_run_and_never_panics() {
    let Some(mut game) = Game::new() else { return };
    game.window.always(Some(SurfaceFault::RefusedSize));
    game.resize(80, 40);
    let error = game.ends();
    assert_eq!(error.code().to_string(), "ATL-RHI-0010", "{error}");
    assert_eq!(game.window.unready(), 0);
}

#[test]
fn a_loss_during_a_resize_goes_on_at_the_new_size() {
    let Some(mut game) = Game::new() else { return };
    for step in 1..5 {
        game.resize(64 + step, 36 + step);
        game.window.fault(if step % 2 == 0 {
            SurfaceFault::Lost
        } else {
            SurfaceFault::RefusedSize
        });
        assert_eq!(game.frames(1), Flow::Continue);
        game.resize(80 + step, 40 + step);
        assert_eq!(game.frames(1), Flow::Continue);
        let pixels = (80 + step) * (40 + step) * 4;
        assert_eq!(game.picture().len(), pixels as usize);
    }
    assert_eq!(game.made_again(), 0);
}

#[test]
fn a_loss_while_minimised_waits_for_the_window() {
    let Some(mut game) = Game::new() else { return };
    let before = game.picture();
    game.resize(0, 0);
    game.window.fault(SurfaceFault::Lost);
    let ticks = game.looped.stats().ticks;
    assert_eq!(game.frames(10), Flow::Continue);
    assert!(game.looped.stats().ticks > ticks, "the game goes on");
    // The device goes too, as in a sleep.
    let presenter = game.looped.presenter();
    presenter.gpu().unwrap().inject_loss().unwrap();
    assert_eq!(game.frames(10), Flow::Continue);
    game.resize(SIZE.0, SIZE.1);
    assert_eq!(game.frames(5), Flow::Continue);
    assert_eq!(game.made_again(), 1);
    assert!(game.picture() == before, "the same picture");
}

#[test]
fn a_lost_device_of_the_window_is_made_again_with_the_same_picture() {
    let Some(mut game) = Game::new() else { return };
    let (before, shown) = (game.picture(), game.presented());
    let presenter = game.looped.presenter();
    presenter.gpu().unwrap().inject_loss().unwrap();
    assert_eq!(game.frames(3), Flow::Continue);
    assert_eq!((game.made_again(), game.presented()), (1, shown + 2));
    assert!(game.picture() == before, "the same picture");
    assert_eq!(game.window.most_alive(), 1);
}

/// What a lost device leaves unsaid does not end the game when the person closes it.
#[test]
fn a_game_that_got_over_a_loss_ends_well() {
    let Some(mut game) = Game::new() else { return };
    let presenter = game.looped.presenter();
    let gpu = presenter.gpu().unwrap();
    gpu.inject_loss().unwrap();
    let buffer = gpu.create_buffer_with("probe", atlas_rhi::BufferUsage::UNIFORM, &[0; 16]);
    gpu.write_buffer(&buffer, 2, &[1, 2, 3, 4]);
    assert_eq!(game.frames(3), Flow::Continue);
    game.driver.push(PlatformEvent::CloseRequested);
    assert_eq!(game.frames(1), Flow::Exit);
    assert!(game.looped.take_failure().is_none());
    assert!(game.looped.presenter().take_gpu_errors().is_empty());
}

#[test]
fn a_required_pipeline_that_fails_is_a_start_that_failed() {
    let error = match Game::with(Gpu::inject_pipeline_failure) {
        Ok(_) => panic!("the renderer was made without its pipelines"),
        Err(error) if error.code().to_string() == "ATL-RHI-0001" => return,
        Err(error) => error,
    };
    assert_eq!(error.code().to_string(), "ATL-RHI-0011", "{error}");
    assert_eq!(crate::shown_failure::exit_code(&error, true), 2);
}

/// A pass the device refuses is off: the game is drawn, and its log says it once.
#[test]
fn a_refused_optional_pass_is_one_line_of_the_log() {
    let made = Game::with(|gpu| gpu.inject_pipeline_failure_of("atlas-render shadow", u32::MAX));
    let Ok(mut game) = made.inspect_err(|e| {
        assert_eq!(e.code().to_string(), "ATL-RHI-0001", "{e}");
        eprintln!("skipping the GPU test: {e}"); // api-style: allow(print) a skipped test says so
    }) else {
        return;
    };
    let mut lines = Vec::new();
    for _ in 0..5 {
        assert_eq!(game.frames(1), Flow::Continue);
        lines.extend(game.reload.take_lines());
    }
    assert_eq!(game.presented(), 5);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].starts_with("atlas run: warning: ATL-RENDER-0020: "),
        "{lines:?}"
    );
}

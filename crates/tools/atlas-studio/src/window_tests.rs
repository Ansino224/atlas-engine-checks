//! The window feeds the editor's own frame rate to the status bar every frame (L-studio-58), and
//! its frame code with no window carries a press on Stop to the run's process (SA-17).

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use atlas_platform::{ButtonState, FrameDriver, Key, NextFrame, PlatformEvent, WindowApp};

use crate::chrome::FrameRate;
use crate::cli::{parse, Command};
use crate::play::tests::{FakeLauncher, Shared as FakeState};
use crate::play::view::{Frame, LatestSlot};
use crate::session::{Session, ThemeChoice};
use crate::strings::Lang;
use crate::studio_support::{Folder, Rig};
use crate::wake::Wake;

/// How long a test waits for the run before it calls it hung: a guard against a hang only,
/// never a speed claim (three agents' builds stretched short guards past, 2026-12-06).
const HANG: Duration = Duration::from_mins(5);

#[test]
fn window_feeds_the_frame_rate_every_frame() {
    let mut s = Session::studio(
        crate::tests::bridge(),
        &crate::studio_support::options((640, 360), Lang::En, ThemeChoice::Dark),
    );
    assert_eq!(*s.app().shared().frame, None, "no rate before a frame");
    let (interval, work) = (Duration::from_millis(16), Duration::from_millis(4));
    super::feed_frame_rate(&mut s, interval, work);
    assert_eq!(*s.app().shared().frame, Some(FrameRate::of(interval, work)));
    // The next frame replaces it: the rate of the last interval, not the first.
    super::feed_frame_rate(&mut s, Duration::from_millis(8), Duration::from_millis(3));
    assert_eq!(
        *s.app().shared().frame,
        Some(FrameRate { fps: 125, ms: 3.0 })
    );
}

/// Drives the window's own frame code with no window, as the event loop does, in real time: the
/// first frame gets `events`; `true` once `done`, `false` after `bound`.
fn drive(
    (app, driver): (&mut super::StudioWindow, &mut atlas_platform::FrameDriver),
    events: Vec<PlatformEvent>,
    bound: Duration,
    done: impl Fn(&super::StudioWindow) -> bool,
) -> bool {
    let start = Instant::now();
    let mut last = start;
    for e in events {
        driver.push(e);
    }
    loop {
        let now = Instant::now();
        assert_eq!(driver.step(app, now - last), atlas_platform::Flow::Continue);
        last = now;
        if done(app) {
            return true;
        }
        if start.elapsed() > bound {
            return false;
        }
        std::thread::sleep(Duration::from_millis(4));
    }
}

#[test]
fn a_press_on_stop_in_the_window_path_stops_the_run() {
    use crate::play::stop_tests::{button, ends, state, studio};
    use crate::play::PlayState;
    use atlas_platform::MouseButton;
    let (session, _dir, life) = studio("stop-window", "run", true);
    let failure = Rc::new(RefCell::new(None));
    let Ok(Command::Window(options)) = parse(&[]) else {
        panic!("no arguments open the window");
    };
    let mut app = super::StudioWindow::new(session, options, Rc::clone(&failure));
    let mut driver = atlas_platform::FrameDriver::new((1280, 720), 1.0);
    let f5 = |state| PlatformEvent::Key {
        key: Key::F(5),
        state,
        repeat: false,
    };
    let play = vec![f5(ButtonState::Pressed), f5(ButtonState::Released)];
    let shown = |w: &super::StudioWindow| {
        let app = w.session.app();
        state(&w.session) == PlayState::Running
            && app.game_picture(w.session.host().tree()).is_some()
    };
    assert!(drive((&mut app, &mut driver), play, HANG, shown));
    let mut run = life.of_run();
    let mut click = |app: &mut super::StudioWindow, (x, y): (f64, f64)| {
        // As a hand does: the move, the press and the release frames apart.
        let button = |state| PlatformEvent::MouseButton {
            button: MouseButton::Left,
            state,
        };
        for e in [
            PlatformEvent::MouseMove { x, y },
            button(ButtonState::Pressed),
            button(ButtonState::Released),
        ] {
            drive((&mut *app, &mut driver), vec![e], HANG, |_| true);
        }
    };
    // The person plays: a click on the picture, then one on Stop.
    let r = app
        .session
        .app()
        .game_rect(app.session.host().tree())
        .unwrap();
    click(
        &mut app,
        (f64::from(r.x + r.w / 2), f64::from(r.y + r.h / 2)),
    );
    assert!(app.session.app().game_has_input());
    let at = button(&app.session, "stop");
    click(&mut app, at);
    let bound = crate::play::GRACE + Duration::from_secs(8);
    let ended = |w: &super::StudioWindow| state(&w.session) == PlayState::Stopped;
    assert!(
        drive((&mut app, &mut driver), Vec::new(), bound, ended),
        "still {:?}",
        state(&app.session)
    );
    assert!(ends(&mut run, bound), "the process is gone");
    assert!(failure.borrow().is_none(), "{:?}", failure.borrow());
}

/// The window's app over `session`, with no window, and its driver.
pub(super) fn windowless(session: Session<crate::shell::Studio>) -> super::StudioWindow {
    let Ok(Command::Window(options)) = parse(&[]) else {
        panic!("no arguments open the window");
    };
    super::StudioWindow::new(session, options, Rc::new(RefCell::new(None)))
}

/// Runs `n` frames 16 ms apart, the first with `events`; gives what each asked of the loop.
pub(super) fn step(
    app: &mut super::StudioWindow,
    driver: &mut FrameDriver,
    events: &[PlatformEvent],
    n: usize,
) -> Vec<NextFrame> {
    events.iter().cloned().for_each(|e| driver.push(e));
    let mut asked = Vec::new();
    for _ in 0..n {
        driver.step(app, Duration::from_millis(16));
        asked.push(app.next_frame());
    }
    asked
}

fn rested(asked: &[NextFrame]) -> bool {
    asked.iter().all(|n| *n == NextFrame::After(super::REST))
}

/// SA-18: an idle Studio declared, painted and presented its whole interface every frame, because
/// the frame rate it feeds the status bar marked the interface changed, and its loop never slept.
#[test]
fn the_studio_rests_when_nothing_changes() {
    let r = Rig::new("rests");
    let mut app = windowless(r.s);
    let mut driver = FrameDriver::new((1280, 720), 1.0);
    step(&mut app, &mut driver, &[], 10);
    let (declares, pixels) = (app.stats.declares, app.stats.pixels);
    let asked = step(&mut app, &mut driver, &[], 20);
    assert_eq!(app.stats.declares, declares, "an idle frame declares");
    assert_eq!(app.stats.pixels, pixels, "an idle frame paints");
    assert!(rested(&asked), "{asked:?}");
    // An input is followed at the pace of the display, then the loop rests again.
    let wheel = [
        PlatformEvent::MouseMove { x: 116.0, y: 286.0 },
        PlatformEvent::Scroll { dx: 0.0, dy: -1.0 },
    ];
    let asked = step(&mut app, &mut driver, &wheel, 1);
    assert!(app.stats.declares > declares, "a wheel turn is shown");
    assert_eq!(asked, [NextFrame::Now], "the list settles at once");
    let asked = step(&mut app, &mut driver, &[], 5);
    assert_eq!(asked.last(), Some(&NextFrame::After(super::PACE)));
    app.input_at = Instant::now().checked_sub(super::ACTIVE);
    assert!(rested(&step(&mut app, &mut driver, &[], 3)));
    // A minimised window rests whatever moves.
    app.input_at = Some(Instant::now());
    let gone = [PlatformEvent::Resized {
        width: 0,
        height: 0,
    }];
    assert!(rested(&step(&mut app, &mut driver, &gone, 3)));
}

/// GI-15: an error of the window's device is in the Console on the frame that made it, and a
/// quiet device leaves the Studio at rest (the test above).
#[test]
fn a_frame_of_the_window_reports_its_gpu_errors() {
    let Ok(gpu) = atlas_rhi::Gpu::shared_headless_software() else {
        eprintln!("skipping GPU test: no software adapter");
        return;
    };
    let mut app = windowless(Rig::new("window-gpu-errors").s);
    app.errors = gpu.errors();
    let mut driver = FrameDriver::new((1280, 720), 1.0);
    step(&mut app, &mut driver, &[], 3);
    assert!(app.session.app().shared().diagnostics.is_empty());
    let buffer = gpu.create_buffer_with("probe", atlas_rhi::BufferUsage::UNIFORM, &[0; 16]);
    gpu.write_buffer(&buffer, 2, &[1, 2, 3, 4]);
    step(&mut app, &mut driver, &[], 1);
    let kept = &app.session.app().shared().diagnostics;
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(kept[0].code, "ATL-RHI-0005");
}

/// What a rest ends with starts after it: the move to the framed scene asked for after a rest of
/// 5 s is not over in its first frame.
#[test]
fn a_rest_passes_before_the_event_that_ends_it() {
    let scene = crate::viewport::bridge_tests::SCENE;
    let mut r = Rig::with("rest-time", scene, (1280, 720), Lang::En, ThemeChoice::Dark);
    r.click_row("ent_sphere", &[]);
    let mut app = windowless(r.s);
    let mut driver = FrameDriver::new((1280, 720), 1.0);
    assert!(rested(&step(&mut app, &mut driver, &[], 10)[8..]));
    driver.push(PlatformEvent::Key {
        key: Key::Char('F'),
        state: ButtonState::Pressed,
        repeat: false,
    });
    driver.step(&mut app, Duration::from_secs(5));
    let view = &app.session.app().shared().view;
    assert_ne!(view.shown_camera(), *view.camera(), "on its way");
}

/// A run of the fake launcher in the window's own frame code, with its first frame shown.
fn game(name: &str) -> (super::StudioWindow, FrameDriver, FakeState, Folder) {
    let mut r = Rig::new(name);
    let fake = FakeState::default();
    r.s.app_mut()
        .set_launcher(Box::new(FakeLauncher(fake.clone())));
    let mut app = windowless(r.s);
    let mut driver = FrameDriver::new((1280, 720), 1.0);
    let f5 = |state| PlatformEvent::Key {
        key: Key::F(5),
        state,
        repeat: false,
    };
    let press = [f5(ButtonState::Pressed), f5(ButtonState::Released)];
    step(&mut app, &mut driver, &press, 3);
    fake.borrow_mut()
        .pending
        .push("atlas run: started fixture scene scenes/main.atl entities 4".into());
    step(&mut app, &mut driver, &[], 3);
    send(&fake, 1);
    step(&mut app, &mut driver, &[], 5);
    app.input_at = None;
    (app, driver, fake, r.dir)
}

/// The run draws a frame at the size it was last asked for.
fn send(fake: &FakeState, tick: u64) {
    let (width, height) = *fake.borrow().sizes.last().expect("a size was asked");
    let pixels = vec![120; usize::try_from(width * height * 4).unwrap()];
    fake.borrow_mut().frames.push(Frame {
        width,
        height,
        tick,
        pixels,
        pointer: false,
    });
}

#[test]
fn a_game_frame_repaints_only_the_game_panel() {
    let (mut app, mut driver, fake, _dir) = game("game-work");
    assert!(app
        .session
        .app()
        .game_picture(app.session.host().tree())
        .is_some());
    let (declares, pixels) = (app.stats.declares, app.stats.pixels);
    for tick in 2..30 {
        send(&fake, tick);
        let before = app.session.app().game_generation();
        let asked = step(&mut app, &mut driver, &[], 1);
        assert_eq!(app.session.app().game_generation(), before + 1);
        assert!(rested(&asked), "the run's next frame wakes the loop");
    }
    // The picture is the presenter's layer: no node of the interface is declared or painted.
    assert_eq!(app.stats.declares, declares);
    assert_eq!(app.stats.pixels, pixels);
    // A new reading of the rate repaints the stats bar of the panel and the status bar.
    fake.borrow_mut().fps = Some(60);
    let tree = app.session.host().tree();
    let picture = app.session.app().game_rect(tree).unwrap();
    let report = app.session.frame(&[], Duration::from_millis(16));
    assert!(!report.damage.is_empty(), "the reading shows");
    for d in &report.damage {
        let panel = d.x >= picture.x
            && d.x + d.w <= picture.x + picture.w
            && d.y >= picture.y + picture.h
            && d.y + d.h <= picture.y + picture.h + 24;
        // The editor's own rate at the right of the status bar shows with it.
        let editor = d.y >= 690;
        assert!(panel || editor, "{d:?} under {picture:?}");
    }
}

#[test]
fn a_hidden_game_panel_asks_for_no_frames() {
    let (mut app, mut driver, fake, _dir) = game("game-hidden");
    let shown = *fake.borrow().sizes.last().unwrap();
    assert_ne!(shown, (0, 0));
    let asks = fake.borrow().sizes.len();
    let panels = crate::panels::game::ID;
    app.session
        .app_mut()
        .panels_for_tests()
        .toggle(panels)
        .unwrap();
    app.session.app_mut().shared_mut();
    step(&mut app, &mut driver, &[], 4);
    assert_eq!(
        fake.borrow().sizes[asks..],
        [(0, 0)],
        "asked for none, once"
    );
    assert!(rested(&step(&mut app, &mut driver, &[], 2)));
    let beside = crate::viewport::panel::ID;
    let host = app.session.app_mut();
    host.panels_for_tests().show_tab(panels, beside).unwrap();
    host.shared_mut();
    step(&mut app, &mut driver, &[], 4);
    assert_eq!(fake.borrow().sizes.last(), Some(&shown), "shown again");
    // So does a minimised window, whose layout stays.
    let size = |width, height| [PlatformEvent::Resized { width, height }];
    step(&mut app, &mut driver, &size(0, 0), 3);
    assert_eq!(fake.borrow().sizes.last(), Some(&(0, 0)));
    step(&mut app, &mut driver, &size(1280, 720), 3);
    assert_eq!(fake.borrow().sizes.last(), Some(&shown));
}

#[test]
fn a_frame_of_a_run_wakes_the_loop() {
    let woken = Arc::new(AtomicU32::new(0));
    let count = Arc::clone(&woken);
    let slot = LatestSlot::default();
    slot.wake_with(Wake::new(move || {
        count.fetch_add(1, Ordering::SeqCst);
    }));
    let frame = Frame {
        width: 1,
        height: 1,
        tick: 1,
        pixels: vec![0; 4],
        pointer: false,
    };
    slot.put(frame, Instant::now());
    assert_eq!(woken.load(Ordering::SeqCst), 1);
    assert!(slot.take().is_some(), "kept before the wake");
}

/// LOGO-3: the Studio window and its taskbar button show the engine's app icon (LOGO-2) at 32
/// and 256 pixels, shown or hidden.
#[test]
fn studio_window_uses_the_engine_icon() {
    let Ok(Command::Window(options)) = parse(&[]) else {
        panic!("no arguments open the window");
    };
    for hidden in [false, true] {
        let options = crate::cli::WindowOptions {
            hidden,
            ..options.clone()
        };
        let config = super::window_config(&options, "Atlas Hub".to_owned());
        assert_eq!(config.visible, !hidden);
        assert_eq!(config.title, "Atlas Hub", "titled from the first frame");
        let icon = config.icon.expect("the Studio window has an icon");
        for (picture, side) in [(&icon.small, 32), (&icon.large, 256)] {
            let drawn = atlas_image::brand::app_icon(side).unwrap();
            assert_eq!(picture.side(), side);
            assert!(picture.rgba() == drawn.rgba(), "the app icon at {side}");
        }
    }
}

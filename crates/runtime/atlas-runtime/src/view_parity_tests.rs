//! The window and the Studio's Game view show the same game (owner, 2026-12-06): the
//! `tests/parity_project` fixture (a lit scene under a translucent HUD panel with text, a
//! button and the view texture of a map camera, the debug overlay off) run through the window path (`project_window`, drawn into a
//! texture instead of a window) and through the view path (`project_view`) at the same size on
//! the shared software device gives the same pixels, the interface included, before and after a
//! click on the button at the same point; a captured picture of the run is the window's frame.
//! Skipped with a message without a software adapter.

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a test may unwrap and fail"
)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use atlas_platform::{ButtonState, FrameDriver, MouseButton, PlatformEvent};
use atlas_rhi::{Gpu, TextureFormat};

use crate::project::{run_project, ProjectRun};
use crate::view_channel::{FrameHeader, ViewMessage};
use crate::view_input::ViewInput;
use crate::window::{project_view, project_window};
use crate::{FrameChannel, LoopOptions, ProjectSource, ViewOptions, WindowLoop};

/// The size of both frames: not the documents' reference size, so the interface is scaled.
const SIZE: (u32, u32) = (480, 270);
/// Frames drawn by each path.
const FRAMES: usize = 14;
/// The frame compared before the click (the interface settled) and the frames of the click.
const BEFORE: usize = 2;
const MOVE: usize = 3;
const PRESS: usize = 4;
const RELEASE: usize = 5;

const PROJECT: [(&str, &str); 5] = [
    (
        "project.atl",
        include_str!("../tests/parity_project/project.atl"),
    ),
    (
        "settings.atl",
        include_str!("../tests/parity_project/settings.atl"),
    ),
    (
        "scenes/main.atl",
        include_str!("../tests/parity_project/scenes/main.atl"),
    ),
    (
        "ui/hud.atl",
        include_str!("../tests/parity_project/ui/hud.atl"),
    ),
    (
        "scripts/push.as",
        include_str!("../tests/parity_project/scripts/push.as"),
    ),
];

/// A copy of the fixture, removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        Self::with("{}")
    }

    /// The fixture with the settings `settings`.
    fn with(settings: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("atlas-runtime-parity-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (path, text) in PROJECT {
            let path = dir.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let settings = format!("//! atlas settings 1\n{settings}\n");
        std::fs::write(dir.join("settings.atl"), settings).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn run(&self) -> ProjectRun {
        run_project(self.path(), |_| {}).unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The shared software device, or `None` with a message on a machine without one.
fn gpu() -> Option<Gpu> {
    match Gpu::shared_headless_software() {
        Ok(gpu) => Some(gpu),
        Err(e) => {
            eprintln!("skipping GPU test: {e}"); // api-style: allow(print) a skipped test says so
            None
        }
    }
}

/// The centre of the HUD's Push button in a picture of `size`.
fn button(folder: &Folder, size: (u32, u32)) -> (f64, f64) {
    let run = folder.run();
    let mut view = run.ui_view().unwrap().unwrap();
    let out = view.frame(&run.ui_state().unwrap(), size, &[]);
    assert_eq!(out.error, None);
    let r = view.rect("hud", &["veil", "push"]).unwrap();
    // The panel is translucent: the test is about those pixels.
    let translucent = view
        .surface()
        .data
        .chunks_exact(4)
        .filter(|p| (1..255).contains(&p[3]))
        .count();
    let enough = if size == SIZE { 10_000 } else { 1_000 };
    assert!(translucent > enough, "{translucent} translucent pixels");
    (
        f64::from(r.x) + f64::from(r.w) / 2.0,
        f64::from(r.y) + f64::from(r.h) / 2.0,
    )
}

/// The input of the click, as both paths give it to the run: window events.
fn click(at: (f64, f64)) -> [(usize, PlatformEvent); 3] {
    let press = |state| PlatformEvent::MouseButton {
        button: MouseButton::Left,
        state,
    };
    [
        (MOVE, PlatformEvent::MouseMove { x: at.0, y: at.1 }),
        (PRESS, press(ButtonState::Pressed)),
        (RELEASE, press(ButtonState::Released)),
    ]
}

/// [`click`] as the Studio sends it to a view.
fn clicked(at: (f64, f64)) -> Vec<(usize, ViewMessage)> {
    vec![
        (
            MOVE,
            ViewMessage::Input(ViewInput::Move { x: at.0, y: at.1 }),
        ),
        (
            PRESS,
            ViewMessage::Input(ViewInput::Button {
                button: MouseButton::Left,
                state: ButtonState::Pressed,
            }),
        ),
        (
            RELEASE,
            ViewMessage::Input(ViewInput::Button {
                button: MouseButton::Left,
                state: ButtonState::Released,
            }),
        ),
    ]
}

/// The frames of the window path: the project's window source and presenter, the presenter
/// drawing into a texture, driven as the window drives them with `input` before its frame.
fn window_frames(gpu: Gpu, folder: &Folder, input: &[(usize, PlatformEvent)]) -> Vec<Vec<u8>> {
    let (source, mut presenter) = project_window(folder.run(), ProjectSource::new).unwrap();
    presenter
        .offscreen(gpu, TextureFormat::Rgba8UnormSrgb)
        .unwrap();
    let options = LoopOptions { max_frames: None };
    let mut window_loop = WindowLoop::new(source, presenter, options);
    let mut driver = FrameDriver::new(SIZE, 1.0);
    let mut frames = Vec::new();
    for i in 0..FRAMES {
        for (_, event) in input.iter().filter(|(at, _)| *at == i) {
            driver.push(event.clone());
        }
        driver.step(&mut window_loop, Duration::from_millis(16));
        if let Some(error) = window_loop.take_failure() {
            panic!("frame {i}: {error}");
        }
        frames.push(window_loop.presenter().last_frame().unwrap());
    }
    frames
}

/// How long a view may run before the test calls it hung.
const HANG: Duration = Duration::from_mins(5);

/// The Studio's side of a view: sends each message once its frame count is reached, keeps the
/// frames and closes the view after [`FRAMES`] (or [`HANG`], a guard against a hang only: three
/// agents' builds once slowed 14 frames past 30 s, 2026-12-06).
struct Studio {
    frames: Arc<Mutex<Vec<Vec<u8>>>>,
    script: Vec<(usize, ViewMessage)>,
    deadline: Instant,
}

impl FrameChannel for Studio {
    fn send(&mut self, header: FrameHeader, pixels: Vec<u8>) -> atlas_core::Result<()> {
        assert_eq!((header.width, header.height), SIZE);
        self.frames.lock().unwrap().push(pixels);
        Ok(())
    }

    fn poll(&mut self) -> Option<ViewMessage> {
        let count = self.frames.lock().unwrap().len();
        if count >= FRAMES || Instant::now() > self.deadline {
            return Some(ViewMessage::Closed);
        }
        let due = self
            .script
            .first()
            .is_some_and(|(after, _)| *after <= count);
        due.then(|| self.script.remove(0).1)
    }
}

/// The frames of the view path on `gpu`, with `script` sent by the Studio; the run's source
/// made by `source_of`.
fn view_frames(
    gpu: Gpu,
    run: ProjectRun,
    source_of: impl FnOnce(ProjectRun) -> atlas_core::Result<ProjectSource>,
    mut script: Vec<(usize, ViewMessage)>,
) -> Vec<Vec<u8>> {
    script.insert(0, (0, ViewMessage::Size(SIZE.0, SIZE.1)));
    let frames = Arc::new(Mutex::new(Vec::new()));
    let studio = Studio {
        frames: Arc::clone(&frames),
        script,
        deadline: Instant::now() + HANG,
    };
    let options = ViewOptions {
        max_frames: None,
        fps: Some(60.0),
    };
    project_view(
        run,
        Arc::new(gpu),
        source_of,
        Box::new(studio),
        (options, None),
    )
    .unwrap();
    let frames = std::mem::take(&mut *frames.lock().unwrap());
    assert_eq!(
        frames.len(),
        FRAMES,
        "the view sent every frame before the {HANG:?} hang guard"
    );
    frames
}

/// Fails with the number of differing pixels and the first of them.
fn same(what: &str, window: &[u8], view: &[u8]) {
    assert_eq!(window.len(), view.len(), "{what}: sizes");
    let differ: Vec<(usize, &[u8], &[u8])> = window
        .chunks_exact(4)
        .zip(view.chunks_exact(4))
        .enumerate()
        .filter(|(_, (a, b))| a != b)
        .map(|(i, (a, b))| (i, a, b))
        .collect();
    assert!(
        differ.is_empty(),
        "{what}: {} of {} pixels differ between the window and the view, first (pixel, \
         window, view): {:?}",
        differ.len(),
        window.len() / 4,
        &differ[..differ.len().min(4)]
    );
}

#[test]
fn the_window_and_the_view_show_the_same_pixels_and_take_the_same_click() {
    let Some(gpu) = gpu() else { return };
    let folder = Folder::new();
    let at = button(&folder, SIZE);
    let input = click(at);
    let window = window_frames(gpu, &folder, &input);
    let Some(gpu) = self::gpu() else { return };
    let script = clicked(at);
    let view = view_frames(gpu, folder.run(), ProjectSource::new, script);
    // `ATLAS_PARITY_PICTURES=<folder>` keeps the four frames compared, to look at.
    if let Some(dir) = std::env::var_os("ATLAS_PARITY_PICTURES") {
        let dir = PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (name, frames) in [("window", &window), ("view", &view)] {
            for (when, i) in [("before", BEFORE), ("after", FRAMES - 1)] {
                let image = atlas_image::Image::new(SIZE.0, SIZE.1, frames[i].clone()).unwrap();
                let file = dir.join(format!("{name}-{when}.png"));
                std::fs::write(file, image.to_png().unwrap()).unwrap();
            }
        }
    }
    same("before the click", &window[BEFORE], &view[BEFORE]);
    // The crate under the map camera, in the middle of the image (x 212 to 260, y 56 to 104 of
    // the 320 by 180 reference) and opaque in both.
    let middle = ((80 * 3 / 2) * SIZE.0 + 236 * 3 / 2) as usize * 4;
    let map = &window[BEFORE][middle..middle + 4];
    assert!(map[0] > 200 && map[0] > map[2] + 80, "the crate: {map:?}");
    let last = FRAMES - 1;
    same("after the click", &window[last], &view[last]);
    assert_ne!(
        window[BEFORE], window[last],
        "the click moved the scene and changed the label"
    );
}

/// The bytes of the middle 270 by 270 pixels of a frame, and whether every other is black.
fn between_bars(frame: &[u8]) -> (Vec<u8>, bool) {
    let (bar, side) = (105 * 4, 270 * 4);
    let mut middle = Vec::new();
    let mut black = true;
    for row in frame.chunks_exact(SIZE.0 as usize * 4) {
        middle.extend_from_slice(&row[bar..bar + side]);
        let bars = row[..bar].chunks(4).chain(row[bar + side..].chunks(4));
        black &= bars.into_iter().all(|p| *p == [0, 0, 0, 255]);
    }
    (middle, black)
}

#[test]
fn a_window_wider_than_the_project_allows_shows_bars_and_takes_the_click_between_them() {
    let Some(gpu) = gpu() else { return };
    let folder = Folder::with("{ display: { aspect_max: 1.0 } }");
    // The button as the picture between the bars has it, 105 pixels into the window.
    let (x, y) = button(&folder, (270, 270));
    let at = (x + 105.0, y);
    let window = window_frames(gpu, &folder, &click(at));
    let Some(gpu) = self::gpu() else { return };
    let view = view_frames(gpu, folder.run(), ProjectSource::new, clicked(at));
    let last = FRAMES - 1;
    same("before the click", &window[BEFORE], &view[BEFORE]);
    same("after the click", &window[last], &view[last]);
    let (before, after) = (between_bars(&window[BEFORE]), between_bars(&window[last]));
    assert!(before.1 && after.1, "the bars are black");
    assert_ne!(before.0, after.0, "the click reached the button");
    // The captured picture has the bars too, and between them it is the picture of the project
    // without them in a window of that shape, the interface included.
    #[cfg(feature = "capture")]
    {
        let Some(gpu) = self::gpu() else { return };
        let gpu = Arc::new(gpu);
        let captured = |folder: &Folder, size| {
            let mut run = folder.run();
            for _ in 0..3 {
                run.step().unwrap();
            }
            let mut capturer = crate::capture::Capturer::new(&run, Arc::clone(&gpu)).unwrap();
            capturer.picture(&run, size).unwrap().rgba().to_vec()
        };
        same("captured", &window[BEFORE], &captured(&folder, SIZE));
        let plain = captured(&Folder::new(), (270, 270));
        same("between the bars", &before.0, &plain);
    }
}

/// The drawn frame follows `camera.fov_fit`: a tall window shows more with `fit`, a wide one
/// the same as without it.
#[cfg(feature = "capture")]
#[test]
fn a_tall_window_shows_more_with_fit_and_a_wide_one_the_same() {
    let Some(gpu) = gpu() else { return };
    let gpu = Arc::new(gpu);
    let picture = |settings: &str, size| {
        let mut run = Folder::with(settings).run();
        run.step().unwrap();
        let mut capturer = crate::capture::Capturer::new(&run, Arc::clone(&gpu)).unwrap();
        capturer.picture(&run, size).unwrap().rgba().to_vec()
    };
    let fit = "{ camera: { fov_fit: \"fit\" } }";
    let (tall, wide) = ((120, 240), (480, 270));
    assert_ne!(picture(fit, tall), picture("{}", tall), "tall");
    same("wide", &picture(fit, wide), &picture("{}", wide));
}

/// A captured picture of the run (feature `capture`) is the window's frame of the same state:
/// the interface is in it, laid by the same rule.
#[cfg(feature = "capture")]
#[test]
fn a_captured_picture_is_the_window_frame() {
    let Some(gpu) = gpu() else { return };
    let folder = Folder::new();
    let window = window_frames(gpu, &folder, &[]);
    let Some(gpu) = self::gpu() else { return };
    // A run has its world matrices from its first tick on (L-runtime-10); the scene is still.
    let mut run = folder.run();
    for _ in 0..3 {
        run.step().unwrap();
    }
    let mut capturer = crate::capture::Capturer::new(&run, Arc::new(gpu)).unwrap();
    let picture = capturer.picture(&run, SIZE).unwrap();
    same("the captured picture", &window[BEFORE], picture.rgba());
}

/// The debug overlay of a view copies its console to the clipboard the run's source was given,
/// the system clipboard from `desktop_source` as in a window, not a copy in memory of its own.
#[cfg(feature = "debug-overlay")]
#[test]
fn the_view_overlay_copies_to_the_run_clipboard() {
    use atlas_platform::{Clipboard, Key};

    /// A clipboard whose text the test reads afterwards.
    struct Seen(Arc<Mutex<Option<String>>>);

    impl Clipboard for Seen {
        fn read(&mut self) -> Option<String> {
            self.0.lock().unwrap().clone()
        }

        fn write(&mut self, text: &str) -> atlas_core::Result<()> {
            *self.0.lock().unwrap() = Some(text.to_owned());
            Ok(())
        }
    }

    let Some(gpu) = gpu() else { return };
    let folder = Folder::new();
    let seen = Arc::new(Mutex::new(None));
    let clipboard = Seen(Arc::clone(&seen));
    let source_of = move |run| {
        let mut source = ProjectSource::new(run)?;
        source.set_clipboard(Box::new(clipboard));
        Ok(source)
    };
    let key = |key, state| {
        ViewMessage::Input(ViewInput::Key {
            key,
            state,
            repeat: false,
        })
    };
    let script = vec![
        (1, ViewMessage::Overlay(true)),
        (3, key(Key::Control, ButtonState::Pressed)),
        (4, key(Key::Char('C'), ButtonState::Pressed)),
        (5, key(Key::Char('C'), ButtonState::Released)),
        (5, key(Key::Control, ButtonState::Released)),
    ];
    view_frames(gpu, folder.run(), source_of, script);
    assert!(
        seen.lock().unwrap().is_some(),
        "Ctrl+C in the view put the console on the run's clipboard"
    );
}

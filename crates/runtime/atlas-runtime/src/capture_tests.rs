//! The picture of a headless run (feature `capture`): the same twice and at any thread count, the
//! same as the frame the view path (which shares the window's renderer side) draws, and the
//! options of `--capture`. The GPU tests draw small pictures on the test binary's shared software
//! device and are skipped with a message without one.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::Duration;

use atlas_image::Image;
use atlas_platform::InputState;

use crate::capture::{adapter_key, Adapter, CaptureArgs, Capturer, Gpu, Shot, Shots, DEFAULT_SIZE};
use crate::frames::GpuFrames;
use crate::project::{run_project, ProjectRun};
use crate::report::Reports;
use crate::watchdog::{Heartbeat, Limits, Watchdog};
use crate::{FrameRenderer as _, ProjectSource, RunArgs, ViewSource as _};

/// How long a test waits for the watchdog before it calls it hung: a guard against a hang only,
/// never a speed claim (three agents' builds stretched short guards past, 2026-12-06).
const HANG: Duration = Duration::from_mins(5);

const RIG: &str = include_str!("../tests/data/rig.gltf");
/// A picture of a test: small, so the software adapter draws it fast.
const SIZE: (u32, u32) = (96, 54);

/// A skinned model playing its walk and a lamp, seen by a camera, under a sky.
const SCENE: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_hero1\", transform: { position: [0.0, 0.0, 0.0] },
      Mesh: { path: \"models/rig.gltf\", texture: \"\", color: [] },
      Animator: { skeleton: \"models/rig.gltf\", clip: \"Walk\", speed: 1.0, time: 0.0, playing: true, looping: true, pose_hash: 0 } },
    { id: \"ent_floor\", transform: { position: [0.0, -0.6, 0.0] }, Look: { r: 0.8, g: 0.3, b: 0.2, sx: 4.0, sy: 0.2, sz: 4.0 } },
    { id: \"ent_lamp1\", transform: { position: [1.0, 1.0, 1.0] }, Light: {} },
    { id: \"ent_skyone\", Environment: {} },
    { id: \"ent_camera\", transform: { position: [0.0, 1.0, 4.0] }, Camera: { priority: 1, fov_y: 60.0, near: 0.1, far: 100.0, ortho_height: 0.0 } },
  ],
}
";

struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("atlas-runtime-capture-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        std::fs::create_dir_all(dir.join("models")).unwrap();
        std::fs::write(
            dir.join("project.atl"),
            "//! atlas project 1\n{ name: \"dancer\", engine_api: \"0.1..0.2\", trust: \"full\", \
             entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
        )
        .unwrap();
        std::fs::write(dir.join("settings.atl"), "//! atlas settings 1\n{}\n").unwrap();
        std::fs::write(dir.join("models/rig.gltf"), RIG).unwrap();
        std::fs::write(dir.join("scenes/main.atl"), SCENE).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The shared software device, or `None` with a message on a machine without one.
fn gpu() -> Option<Arc<Gpu>> {
    match Gpu::shared_headless_software() {
        Ok(gpu) => Some(Arc::new(gpu)),
        Err(e) => {
            eprintln!("skipping the GPU half: {e}"); // api-style: allow(print) a skipped test says so
            None
        }
    }
}

/// `run` after `ticks` more ticks.
fn stepped(mut run: ProjectRun, ticks: u64) -> ProjectRun {
    for _ in 0..ticks {
        run.step().unwrap();
    }
    run
}

/// The picture of a run of `threads` threads at tick `ticks`, on a capturer of its own.
fn picture(gpu: &Arc<Gpu>, folder: &Folder, threads: usize, ticks: u64) -> Image {
    let run = run_project(folder.path(), |p| {
        p.threads(threads);
    })
    .unwrap();
    let run = stepped(run, ticks);
    let mut capturer = Capturer::new(&run, Arc::clone(gpu)).unwrap();
    capturer.picture(&run, SIZE).unwrap()
}

/// The number of different colours of a picture.
fn colours(image: &Image) -> usize {
    let set: std::collections::BTreeSet<&[u8]> = image.rgba().chunks_exact(4).collect();
    set.len()
}

/// A GPU error fails the picture with its own code and count, and the next picture is clean.
#[test]
fn a_gpu_error_fails_the_picture_once_with_its_count() {
    let Some(gpu) = gpu() else { return };
    let folder = Folder::new();
    let run = run_project(folder.path(), |_| {}).unwrap();
    let mut capturer = Capturer::new(&run, Arc::clone(&gpu)).unwrap();
    let buffer = gpu.create_buffer_with("probe", atlas_rhi::BufferUsage::UNIFORM, &[0; 16]);
    for _ in 0..5 {
        gpu.write_buffer(&buffer, 2, &[1, 2, 3, 4]);
    }
    let error = capturer.picture(&run, SIZE).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-RHI-0005");
    assert!(error.to_string().contains("(5 times)"), "{error}");
    capturer.picture(&run, SIZE).unwrap();
}

#[test]
fn a_run_draws_the_same_picture_twice() {
    let Some(gpu) = gpu() else { return };
    let folder = Folder::new();
    let first = picture(&gpu, &folder, 1, 20);
    assert!(colours(&first) > 50, "a scene, not one flat colour");
    assert!(first == picture(&gpu, &folder, 1, 20), "another run");
    // The same capturer draws a run as it moves on, whatever it drew before: the pose changed,
    // and the picture is the one of a run whose first picture it is.
    let run = stepped(run_project(folder.path(), |_| {}).unwrap(), 5);
    let mut capturer = Capturer::new(&run, Arc::clone(&gpu)).unwrap();
    let early = capturer.picture(&run, SIZE).unwrap();
    assert!(early != first, "the model walks");
    let run = stepped(run, 15);
    assert!(
        capturer.picture(&run, SIZE).unwrap() == first,
        "tick 20 again"
    );
    // A picture is of any size the device draws, and no other.
    assert_eq!(capturer.picture(&run, (16, 9)).unwrap().width(), 16);
    for bad in [(0, 9), (16, 0), (4097, 9), (16, 4097)] {
        assert!(capturer.picture(&run, bad).is_err(), "{bad:?}");
    }
}

#[test]
fn a_capture_at_1_and_4_threads_is_the_same_picture() {
    let Some(gpu) = gpu() else { return };
    let folder = Folder::new();
    let one = picture(&gpu, &folder, 1, 20);
    assert!(colours(&one) > 50, "a scene, not one flat colour");
    assert!(one == picture(&gpu, &folder, 4, 20), "four threads");
}

#[test]
fn the_capture_equals_the_window_path() {
    let Some(gpu) = gpu() else { return };
    let folder = Folder::new();
    // The frame of the window loop's source (`ProjectSource`) drawn by the renderer of the view.
    let run = run_project(folder.path(), |_| {}).unwrap();
    let mut frames = GpuFrames::of(&run, Arc::clone(&gpu)).unwrap();
    let mut source = ProjectSource::new(run).unwrap();
    let mut frame = Vec::new();
    for _ in 0..20 {
        let view = source
            .paused_view(Duration::from_millis(16), 1, &InputState::default())
            .unwrap()
            .unwrap();
        frame = frames.render(&view, SIZE).unwrap();
    }
    assert_eq!(source.run().ticks(), 20);
    let captured = picture(&gpu, &folder, 1, 20);
    assert!(colours(&captured) > 50, "a scene, not one flat colour");
    assert!(
        captured.rgba() == frame,
        "the capture is the window's frame"
    );
}

#[test]
fn a_run_writes_the_pictures_it_is_asked_for() {
    let folder = Folder::new();
    let args = |list: &[&str]| {
        let mut all = vec![folder.path().display().to_string()];
        all.extend(list.iter().map(|s| (*s).to_owned()));
        crate::parse_run_args(&all)
    };
    let file = folder.path().join("out/walk.png");
    let shot = format!("20:{}", file.display());
    let run = args(&[
        "--capture",
        &shot,
        "--capture",
        "0:a.png",
        "--capture-size",
        "96x54",
    ])
    .unwrap();
    assert_eq!(
        run.captures,
        CaptureArgs {
            shots: vec![
                Shot {
                    tick: 20,
                    file: file.clone()
                },
                Shot {
                    tick: 0,
                    file: PathBuf::from("a.png")
                },
            ],
            size: SIZE,
            adapter: Adapter::Software,
        }
    );
    assert_eq!(args(&[]).unwrap().captures.size, DEFAULT_SIZE);
    assert_eq!(
        args(&["--capture-adapter", "card"])
            .unwrap()
            .captures
            .adapter,
        Adapter::Card
    );
    for bad in [
        &["--capture"][..],
        &["--capture", "walk.png"],
        &["--capture", "x:walk.png"],
        &["--capture", "3:"],
        &["--capture", "3:walk.jpg"],
        &["--capture-size", "96"],
        &["--capture-size", "0x54"],
        &["--capture-size", "96x5000"],
        &["--capture-adapter", "both"],
        &["--capture", "3:a.png", "--frames", "2"],
        &["--capture", "3:a.png", "--window"],
        &["--capture", "3:a.png", "--control"],
    ] {
        assert!(args(bad).is_err(), "{bad:?}");
    }
    let Some(gpu) = gpu() else { return };
    // The run ends at its last picture; the line says what was drawn.
    let one = RunArgs {
        captures: CaptureArgs {
            shots: vec![
                Shot {
                    tick: 5,
                    file: file.with_file_name("early.png"),
                },
                Shot {
                    tick: 20,
                    file: file.clone(),
                },
            ],
            size: SIZE,
            adapter: Adapter::Software,
        },
        ..RunArgs::default()
    };
    let run = run_project(folder.path(), |_| {}).unwrap();
    let mut lines = Vec::new();
    crate::run_loaded(run, &one, &mut || None, &mut |_| {}, &mut |l| lines.push(l)).unwrap();
    let key = adapter_key(&gpu);
    let line = format!(
        "atlas run: captured tick 20 to {} (96x54, {key})",
        file.display()
    );
    assert!(lines.contains(&line), "{lines:?}");
    let taken = lines.iter().filter(|l| l.contains(" captured ")).count();
    assert_eq!(taken, 2, "each picture once: {lines:?}");
    // The summary is the last line: the end of a run is known work, not a hang (2026-12-11).
    assert!(
        lines.last().unwrap().starts_with("atlas run: 20 ticks,"),
        "{lines:?}"
    );
    let written = Image::from_png(&std::fs::read(&file).unwrap()).unwrap();
    assert!(written == picture(&gpu, &folder, 1, 20), "the file");
}

/// The reports the watchdog writes while a run takes its first picture and its device is opened
/// by `open`, which may wait for the first report; with the text of each.
fn watched_set_up(
    limits: Limits,
    open: impl FnOnce(&mpsc::Receiver<()>) + Send + 'static,
) -> Vec<String> {
    let folder = Folder::new();
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    let heart = Arc::new(Heartbeat::new(Vec::new()));
    run.heart = Some(Arc::clone(&heart));
    let reports = Arc::new(Reports::new(
        folder.path(),
        20,
        Arc::new(atlas_core::LogTail::new(8)),
    ));
    let (send, noticed) = mpsc::channel();
    let notice = Box::new(move |_: &Path| {
        let _ = send.send(());
    });
    let watchdog = Watchdog::start(heart, limits, reports, notice).unwrap();
    let args = CaptureArgs {
        shots: vec![Shot {
            tick: 0,
            file: folder.path().join("a.png"),
        }],
        ..CaptureArgs::default()
    };
    let open = Box::new(move |_: Adapter| {
        open(&noticed);
        Err(atlas_core::AtlasError::InvalidArgument("no device".into()))
    });
    let error = Shots::opened_by(args, open)
        .take(&run, &mut |_| {})
        .unwrap_err();
    assert!(error.to_string().contains("no device"), "{error}");
    let text = |f: &PathBuf| std::fs::read_to_string(f.join("report.txt")).unwrap();
    watchdog.stop().iter().map(text).collect()
}

#[test]
fn a_slow_capture_set_up_is_not_a_hang() {
    // Three times the limit of a loop that stands still.
    let limits = Limits {
        still: Duration::from_millis(400),
        work: Duration::from_mins(2),
    };
    let reports = watched_set_up(limits, |_| std::thread::sleep(Duration::from_millis(1200)));
    assert_eq!(reports, Vec::<String>::new());
}

#[test]
fn a_capture_set_up_that_never_ends_is_reported() {
    let limits = Limits {
        still: Duration::from_millis(20),
        work: Duration::from_millis(300),
    };
    // Waits until the report is written, or a generous deadline.
    let reports = watched_set_up(limits, |noticed| {
        let _ = noticed.recv_timeout(HANG);
    });
    assert_eq!(reports.len(), 1, "once for a stall: {reports:?}");
    assert!(
        reports[0].contains("the main loop did not beat for 0.3 s"),
        "{reports:?}"
    );
    assert!(
        reports[0].contains("place: capture.set-up at tick 0"),
        "{reports:?}"
    );
}

#[test]
fn each_picture_of_a_capture_is_known_work_of_its_own() {
    if gpu().is_none() {
        return;
    }
    let folder = Folder::new();
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    let heart = Arc::new(Heartbeat::new(Vec::new()));
    run.heart = Some(Arc::clone(&heart));
    let shot = |file: &str| Shot {
        tick: 0,
        file: folder.path().join(file),
    };
    let args = CaptureArgs {
        shots: vec![shot("a.png"), shot("b.png")],
        size: SIZE,
        ..CaptureArgs::default()
    };
    let open = Box::new(|_: Adapter| Gpu::shared_headless_software());
    let before = heart.place();
    Shots::opened_by(args, open)
        .take(&run, &mut |_| {})
        .unwrap();
    // A beat when each begins and one when it ends: the set-up and two pictures.
    assert_eq!((heart.beats(), heart.place()), ((6, false), before));
}

//! A lost device or surface does not end the run (L-rhi-08): the frame is skipped, the run's
//! source hands its loaded scene again, the presenter makes the device and the renderer again,
//! the next frame is the same picture, and one warning line says so. Only a device that cannot
//! be made again, or one lost too often, ends the run with `ATL-RHI-0010`. The GPU test loses a
//! software device of its own (the shared one serves every other test) and is skipped with a
//! message without one.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use atlas_core::{err, AtlasError};
use atlas_platform::InputState;
use atlas_rhi::errors::{DEVICE_LOST, DEVICE_REQUEST_FAILED, SURFACE_FAILED, VALIDATION};
use atlas_rhi::{Gpu, RECREATE_TRIES};

use crate::frames::GpuFrames;
use crate::project::run_project;
use crate::window_recovery::{Guard, Reload, Uploads};
use crate::{FrameRenderer as _, ProjectSource, ViewSource as _};

/// A picture of a test: small, so the software adapter draws it fast.
const SIZE: (u32, u32) = (64, 36);
/// Longer than the tries to make a device again take on a busy machine.
const HANG: Duration = Duration::from_mins(1);

/// Two coloured boxes, a lamp and a camera.
const SCENE: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_floor\", transform: { position: [0.0, -0.6, 0.0] }, Look: { r: 0.8, g: 0.3, b: 0.2, sx: 4.0, sy: 0.2, sz: 4.0 } },
    { id: \"ent_crate1\", transform: { position: [0.3, 0.0, 0.0] }, Look: { r: 0.1, g: 0.6, b: 0.9, sx: 0.8, sy: 0.8, sz: 0.8 } },
    { id: \"ent_lamp1\", transform: { position: [1.0, 1.0, 1.0] }, Light: {} },
    { id: \"ent_camera\", transform: { position: [0.0, 1.0, 4.0] }, Camera: { priority: 1, fov_y: 60.0, near: 0.1, far: 100.0, ortho_height: 0.0 } },
  ],
}
";

pub(crate) struct Folder(PathBuf);

impl Folder {
    pub(crate) fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("atlas-runtime-recovery-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        std::fs::write(
            dir.join("project.atl"),
            "//! atlas project 1\n{ name: \"boxes\", engine_api: \"0.1..0.2\", trust: \"full\", \
             entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
        )
        .unwrap();
        std::fs::write(dir.join("settings.atl"), "//! atlas settings 1\n{}\n").unwrap();
        std::fs::write(dir.join("scenes/main.atl"), SCENE).unwrap();
        Self(dir)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn code(error: &AtlasError) -> String {
    error.code().to_string()
}

/// The picture of the paused run (no tick: every frame is the same picture).
fn frame(frames: &mut GpuFrames, source: &mut ProjectSource) -> Vec<u8> {
    let view = source
        .paused_view(Duration::ZERO, 0, &InputState::default())
        .unwrap()
        .unwrap();
    frames.render(&view, SIZE).unwrap()
}

/// The first picture after a loss. A device may not be made at the first try, and then the frame is
/// skipped as in a game; the last failed try ends with its error.
fn frame_after_loss(frames: &mut GpuFrames, source: &mut ProjectSource) -> Vec<u8> {
    let start = Instant::now();
    loop {
        let pixels = frame(frames, source);
        if !pixels.is_empty() {
            return pixels;
        }
        assert!(start.elapsed() < HANG, "no picture after the loss");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A software device that is refused at the first try, as by a driver that is still resetting.
fn refused_once() -> atlas_core::Result<Gpu> {
    static TRIES: AtomicU64 = AtomicU64::new(0);
    if TRIES.fetch_add(1, Ordering::Relaxed) == 0 {
        return Err(err!(DEVICE_REQUEST_FAILED, reason = "still resetting"));
    }
    Gpu::headless_software()
}

#[test]
fn device_loss_rebuilds_and_the_picture_matches() {
    let gpu = match Gpu::headless_software() {
        Ok(gpu) => gpu,
        Err(e) => {
            eprintln!("skipping the GPU test: {e}"); // api-style: allow(print) a skipped test says so
            return;
        }
    };
    let folder = Folder::new();
    let run = run_project(folder.path(), |_| {}).unwrap();
    let reload = Reload::default();
    let mut frames = GpuFrames::of(&run, Arc::new(gpu))
        .unwrap()
        .recovering(refused_once, reload.clone());
    let mut source = ProjectSource::new(run).unwrap();
    let before = frame(&mut frames, &mut source);
    assert!(!before.is_empty());
    frames.inject_loss().unwrap();
    // The frame of the loss is skipped, not an error.
    assert!(
        frame(&mut frames, &mut source).is_empty(),
        "the lost frame is skipped"
    );
    // The source hands its scene again on its next frame; the frame after it is drawn.
    reload.serve_run(source.run_mut());
    assert!(
        frame(&mut frames, &mut source).is_empty(),
        "the first try is refused"
    );
    let after = frame_after_loss(&mut frames, &mut source);
    assert_eq!(after.len(), before.len());
    assert!(after == before, "the same picture on the new device");
    assert_eq!(frames.recoveries(), 1);
    assert!(frames.take_errors().is_empty(), "the new device is clean");
    // One warning line, with the code, in the run's output.
    reload.serve_run(source.run_mut());
    let lines: Vec<_> = source
        .run()
        .pending
        .iter()
        .filter(|l| l.contains("ATL-RHI-0010"))
        .cloned()
        .collect();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].starts_with("atlas run: warning:"), "{lines:?}");
}

/// The GPU errors of a run go on with their counts on the device made again.
#[cfg(feature = "window")]
#[test]
fn a_device_made_again_keeps_the_counts_of_the_gpu_errors() {
    let gpu = match Gpu::headless_software() {
        Ok(gpu) => Arc::new(gpu),
        Err(e) => {
            eprintln!("skipping the GPU test: {e}"); // api-style: allow(print) a skipped test says so
            return;
        }
    };
    let folder = Folder::new();
    let run = run_project(folder.path(), |_| {}).unwrap();
    let reload = Reload::default();
    let mut frames = GpuFrames::of(&run, Arc::clone(&gpu))
        .unwrap()
        .recovering(Gpu::headless_software, reload.clone());
    let mut source = ProjectSource::new(run).unwrap();
    let buffer = gpu.create_buffer_with("probe", atlas_rhi::BufferUsage::UNIFORM, &[0; 16]);
    for _ in 0..3 {
        gpu.write_buffer(&buffer, 2, &[1, 2, 3, 4]);
    }
    frames.inject_loss().unwrap();
    drop((buffer, gpu));
    // Said although the frame is the one of the loss and the device is gone.
    assert!(frame(&mut frames, &mut source).is_empty());
    reload.serve_run(source.run_mut());
    let said = |source: &ProjectSource| {
        let lines = source.run().pending.iter();
        lines.filter(|l| l.contains("ATL-RHI-0005")).count()
    };
    assert_eq!(said(&source), 1, "{:?}", source.run().pending);
    frame_after_loss(&mut frames, &mut source);
    assert_eq!(frames.recoveries(), 1);
    let again = frames.gpu();
    let buffer = again.create_buffer_with("probe", atlas_rhi::BufferUsage::UNIFORM, &[0; 16]);
    again.write_buffer(&buffer, 2, &[1, 2, 3, 4]);
    let taken = frames.take_errors();
    assert!(
        taken.iter().any(|e| e.ends_with("(4 times)")),
        "one count for both devices: {taken:?}"
    );
}

#[test]
fn a_device_that_cannot_be_made_again_ends_with_the_code() {
    let reload = Reload::default();
    let mut guard = Guard::new(reload.clone());
    let start = Instant::now();
    guard
        .lost(start, "the driver lost the device".into())
        .unwrap();
    assert!(guard.waiting());
    // No uploads yet: nothing to try with.
    assert!(guard.due(start).is_none());
    let lines = reload.serve(Uploads::default);
    assert!(lines.is_empty());
    let refused = err!(DEVICE_REQUEST_FAILED, reason = "the driver is resetting");
    let mut now = start;
    let mut tries = 0;
    let error = loop {
        if guard.due(now).is_some() {
            tries += 1;
            if let Err(error) = guard.failed(now, &refused) {
                break error;
            }
        }
        now += Duration::from_millis(50);
        assert!(now - start < Duration::from_secs(30), "the tries end");
    };
    assert_eq!(tries, RECREATE_TRIES);
    assert_eq!(code(&error), "ATL-RHI-0010");
    assert!(
        reload.serve(Uploads::default).is_empty(),
        "no line: the run ends"
    );
}

#[test]
fn a_device_made_again_after_failed_tries_goes_on_with_one_line() {
    let reload = Reload::default();
    let mut guard = Guard::new(reload.clone());
    let start = Instant::now();
    guard
        .lost(start, "the driver lost the device".into())
        .unwrap();
    reload.serve(Uploads::default);
    let refused = err!(DEVICE_REQUEST_FAILED, reason = "the driver is resetting");
    assert!(guard.due(start).is_some());
    guard.failed(start, &refused).unwrap();
    // The uploads are kept for the next try.
    let later = start + Duration::from_secs(1);
    assert!(guard.due(later).is_some());
    guard.recovered();
    assert!(!guard.waiting());
    assert_eq!(guard.recoveries(), 1);
    let lines = reload.serve(Uploads::default);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("ATL-RHI-0010"), "{lines:?}");
}

#[test]
fn only_lost_devices_and_surfaces_are_recovered() {
    let gpu = match Gpu::shared_headless_software() {
        Ok(gpu) => gpu,
        Err(e) => {
            eprintln!("skipping the GPU test: {e}"); // api-style: allow(print) a skipped test says so
            return;
        }
    };
    let lost = err!(DEVICE_LOST, reason = "removed");
    let surface = err!(
        SURFACE_FAILED,
        reason = "the surface was lost 3 times in a row"
    );
    let other = err!(VALIDATION, message = "a bad draw");
    assert!(Guard::loss_of(&gpu, &lost).is_some());
    assert!(Guard::loss_of(&gpu, &surface).is_some());
    assert!(
        Guard::loss_of(&gpu, &other).is_none(),
        "other errors end the run"
    );
}

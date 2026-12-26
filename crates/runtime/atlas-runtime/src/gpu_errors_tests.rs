//! The GPU errors of a run reach its user while it runs, each once and again at each power of
//! ten (GI-15): in the output of a run the Studio controls, in the log of an exported game (no
//! control lines), from a window's presenter and from the Studio's view, and what was not said
//! yet as a failed run ends.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use atlas_core::{LogTail, Result};
use atlas_rhi::{BufferUsage, Gpu, GpuErrors};

use crate::gpu_lines::RunLog;
use crate::project::{run_project, ProjectRun};
use crate::view_channel::{FrameHeader, ViewMessage};
use crate::window::project_view;
use crate::window_recovery::Reload;
use crate::{Controls, FrameChannel, ProjectSource, ViewOptions};

/// The frames of a test's run.
const FRAMES: u64 = 24;

struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("atlas-runtime-gpu-errors-{}-{n}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        let write = |file: &str, text: &str| std::fs::write(dir.join(file), text).unwrap();
        write(
            "project.atl",
            "//! atlas project 1\n{ name: \"demo\", engine_api: \"0.1..0.2\", trust: \"full\", \
             entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
        );
        write("settings.atl", "//! atlas settings 1\n{}\n");
        write(
            "scenes/main.atl",
            "//! atlas scene 1\n{ entities: [ { id: \"ent_alpha1\" } ] }\n",
        );
        Self(dir)
    }

    /// The run of the project with a log.
    fn run(&self) -> (ProjectRun, Arc<LogTail>) {
        let mut run = run_project(&self.0, |_| {}).unwrap();
        let tail = Arc::new(LogTail::new(100));
        run.tail = Some(Arc::clone(&tail));
        (run, tail)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The shared software device, or `None` with a message on a machine without one.
fn gpu() -> Option<Gpu> {
    Gpu::shared_headless_software()
        .inspect_err(|e| eprintln!("skipping the GPU test: {e}")) // api-style: allow(print) a skipped test says so
        .ok()
}

/// A call the graphics library refuses: an offset that is not a multiple of 4.
fn bad_call(gpu: &Gpu) {
    let buffer = gpu.create_buffer_with("probe", BufferUsage::UNIFORM, &[0; 16]);
    gpu.write_buffer(&buffer, 2, &[1, 2, 3, 4]);
}

/// The Studio's side of a view whose device refuses one call a frame.
struct Faulty(Arc<Gpu>);

impl FrameChannel for Faulty {
    fn send(&mut self, _: FrameHeader, _: Vec<u8>) -> Result<()> {
        bad_call(&self.0);
        Ok(())
    }

    fn poll(&mut self) -> Option<ViewMessage> {
        None
    }
}

/// Runs a view of [`FRAMES`] frames with an error in each; its failure.
fn faulty_view(gpu: Gpu, run: ProjectRun, controls: Option<Controls<'_>>) -> String {
    let gpu = Arc::new(gpu);
    let channel = Box::new(Faulty(Arc::clone(&gpu)));
    let options = ViewOptions {
        max_frames: Some(FRAMES),
        fps: None,
    };
    let ended = project_view(run, gpu, ProjectSource::new, channel, (options, controls));
    ended.unwrap_err().to_string()
}

#[test]
fn a_controlled_run_says_a_gpu_error_while_it_runs() {
    let Some(gpu) = gpu() else { return };
    let folder = Folder::new();
    let (run, _) = folder.run();
    let errors = Arc::clone(run.errors());
    let (mut lines, mut poll) = (Vec::new(), || None);
    let mut out = |line: String| lines.push(line);
    let controls = Controls {
        poll: &mut poll,
        out: &mut out,
        errors: Some(errors),
    };
    let failure = faulty_view(gpu, run, Some(controls));
    lines.retain(|l| l.contains("ATL-RHI-0005"));
    assert_eq!(lines.len(), 2, "the first and the tenth: {lines:?}");
    assert!(lines[0].starts_with("atlas run: error: ATL-RHI-0005: "));
    assert!(!lines[0].ends_with("times)"), "{lines:?}");
    assert!(lines[1].ends_with("(10 times)"), "{lines:?}");
    // The run still ends with the error and its last count.
    assert!(failure.starts_with("ATL-RHI-0005: "), "{failure}");
    assert!(failure.ends_with(&format!("({FRAMES} times)")), "{failure}");
}

#[test]
fn an_exported_game_has_the_gpu_errors_in_its_log() {
    let Some(gpu) = gpu() else { return };
    let folder = Folder::new();
    let (run, tail) = folder.run();
    faulty_view(gpu, run, None);
    let lines = tail.last(100);
    let gpu_lines: Vec<_> = lines.iter().filter(|l| l.code == "ATL-RHI-0005").collect();
    assert_eq!(gpu_lines.len(), 2, "{gpu_lines:?}");
    let error = atlas_core::Severity::Error;
    assert!(gpu_lines.iter().all(|l| l.level == error), "{gpu_lines:?}");
}

/// The window's presenter (drawing into a texture here) says them through the same exchange.
#[cfg(feature = "game-ui")]
#[test]
fn a_window_says_a_gpu_error_while_it_runs() {
    use crate::window::project_window;
    use crate::{LoopOptions, WindowLoop};
    let (Some(gpu), Some(faulty)) = (gpu(), gpu()) else {
        return;
    };
    let folder = Folder::new();
    let (run, tail) = folder.run();
    let (source, mut presenter) = project_window(run, ProjectSource::new).unwrap();
    let format = atlas_rhi::TextureFormat::Rgba8UnormSrgb;
    presenter.offscreen(gpu, format).unwrap();
    let reload = presenter.reload();
    let mut looped = WindowLoop::new(source, presenter, LoopOptions::default());
    let mut driver = atlas_platform::FrameDriver::new((64, 36), 1.0);
    let mut said = Vec::new();
    for _ in 0..FRAMES {
        looped.source_mut().serve(&reload);
        bad_call(&faulty);
        driver.step(&mut looped, std::time::Duration::from_millis(16));
        let lines = tail.last(100);
        said.push(lines.iter().filter(|l| l.code == "ATL-RHI-0005").count());
    }
    assert_eq!(
        (said[0], said[1]),
        (0, 1),
        "on the frame after it: {said:?}"
    );
    assert_eq!(said.last(), Some(&2), "and at the tenth: {said:?}");
    let left = looped.presenter().take_gpu_errors();
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(left[0].ends_with(&format!("({FRAMES} times)")), "{left:?}");
}

#[test]
fn a_failed_run_says_what_was_left() {
    let Some(gpu) = gpu() else { return };
    let folder = Folder::new();
    let (run, tail) = folder.run();
    let (reload, errors): (Reload, GpuErrors) = (Reload::default(), gpu.errors());
    for _ in 0..3 {
        bad_call(&gpu);
    }
    reload.say(&errors);
    bad_call(&gpu);
    RunLog::of(&run).end(&reload, &errors);
    let ends: Vec<bool> = tail
        .last(100)
        .iter()
        .map(|l| l.message.ends_with("(4 times)"))
        .collect();
    assert_eq!(ends, [false, true], "{:?}", tail.last(100));
    // Nothing is said twice.
    RunLog::of(&run).end(&reload, &errors);
    assert_eq!(tail.last(100).len(), 2);
}

/// How a run that met three GPU errors `ended`, a person's or not; what it gives and the last line
/// of its log.
fn ended_after_errors(ended: Result<()>, a_persons: bool) -> Option<(Result<()>, String)> {
    let gpu = gpu()?;
    let folder = Folder::new();
    let (run, tail) = folder.run();
    let (reload, errors): (Reload, GpuErrors) = (Reload::default(), gpu.errors());
    bad_call(&gpu);
    reload.say(&errors);
    bad_call(&gpu);
    bad_call(&gpu);
    let given = RunLog::of(&run).ended(ended, (&reload, &errors), a_persons);
    let lines = tail.last(100);
    assert_eq!(lines.len(), 2, "said once and then its count: {lines:?}");
    assert!(lines.iter().all(|l| l.code == "ATL-RHI-0005"), "{lines:?}");
    Some((given, lines[1].message.clone()))
}

#[test]
fn a_person_who_closes_a_game_that_survived_gpu_errors_closed_it_well() {
    let Some((given, last)) = ended_after_errors(Ok(()), true) else {
        return;
    };
    assert!(given.is_ok(), "{given:?}");
    assert!(last.ends_with("(3 times)"), "{last}");
}

#[test]
fn a_creators_run_that_survived_gpu_errors_still_fails() {
    let Some((given, last)) = ended_after_errors(Ok(()), false) else {
        return;
    };
    let error = given.unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-RHI-0005", "{error}");
    assert!(error.to_string().ends_with("(3 times)"), "{error}");
    assert!(last.ends_with("(3 times)"), "{last}");
}

#[test]
fn the_error_that_ended_a_game_stays_its_failure() {
    for a_persons in [true, false] {
        let broken = atlas_core::AtlasError::Internal("it broke".to_owned());
        let Some((given, _)) = ended_after_errors(Err(broken), a_persons) else {
            return;
        };
        assert!(given.unwrap_err().to_string().contains("it broke"));
    }
}

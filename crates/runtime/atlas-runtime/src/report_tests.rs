//! Tests of the crash and hang reports: the folder a panic, a fatal error or a stalled main loop
//! writes under `<project>/.atlas/reports/`, the count kept, and the watchdog naming where the
//! main thread was.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use atlas_core::{AtlasError, LogLine, LogTail};
use atlas_sim::{FailurePolicy, System};

use crate::project::run_project;
use crate::project_main::{run_loaded, RunArgs};
use crate::report::{folder_name, guarded, utc_text, Report, ReportKind, Reports, REPORTS_FOLDER};
use crate::watchdog::{Heartbeat, Limits, Watchdog};
use crate::{ProjectSource, ViewSource as _};

/// A temporary project folder, removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(settings: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("atlas-runtime-report-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        std::fs::write(
            dir.join("project.atl"),
            "//! atlas project 1\n{ name: \"demo\", engine_api: \"0.1..0.2\", trust: \"full\", \
             entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("settings.atl"),
            format!("//! atlas settings 1\n{settings}\n"),
        )
        .unwrap();
        std::fs::write(
            dir.join("scenes/main.atl"),
            "//! atlas scene 1\n{ entities: [ { id: \"ent_alpha1\" } ] }\n",
        )
        .unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn reports(&self) -> PathBuf {
        self.0.join(REPORTS_FOLDER)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The report folders under `root`, oldest first (their names sort by time).
fn folders(root: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn args(folder: &Path, frames: u64) -> RunArgs {
    RunArgs {
        folder: folder.to_path_buf(),
        frames: Some(frames),
        ..RunArgs::default()
    }
}

fn tail_with(lines: &[&str]) -> Arc<LogTail> {
    let tail = Arc::new(LogTail::new(8));
    for line in lines {
        tail.push(LogLine::run_line(0, line));
    }
    tail
}

#[test]
fn utc_time_and_folder_names() {
    assert_eq!(utc_text(0), "1970-01-01T00:00:00Z");
    assert_eq!(utc_text(951_782_400), "2000-02-29T00:00:00Z");
    assert_eq!(utc_text(1_700_000_000), "2023-11-14T22:13:20Z");
    assert_eq!(utc_text(4_102_444_799), "2099-12-31T23:59:59Z");
    assert_eq!(folder_name(1_700_000_000, 42), "20231114T221320Z-42");
}

#[test]
fn panic_writes_a_report_folder() {
    let project = Folder::new("{}");
    let tail = tail_with(&["atlas run: started demo", "atlas run: tick 1 fine"]);
    let reports = Reports::new(project.path(), 20, tail);
    let (result, path) = guarded(&reports, || -> atlas_core::Result<()> {
        panic!("the extract lost its camera")
    });
    let error = result.unwrap_err();
    assert!(matches!(error, AtlasError::Internal(_)), "{error}");
    assert!(error.to_string().contains("the extract lost its camera"));
    let path = path.expect("a panic writes a report");
    assert!(path.starts_with(project.reports()), "{}", path.display());
    let report = std::fs::read_to_string(path.join("report.txt")).unwrap();
    assert!(report.contains("kind: panic"), "{report}");
    assert!(
        report.contains("reason: the extract lost its camera"),
        "{report}"
    );
    assert!(
        report.contains(&format!("engine: atlas {}", env!("CARGO_PKG_VERSION"))),
        "{report}"
    );
    assert!(report.contains("features: "), "{report}");
    assert!(report.contains("project"), "{report}");
    assert!(
        report.contains(&format!("pid: {}", std::process::id())),
        "{report}"
    );
    let log = std::fs::read_to_string(path.join("log.txt")).unwrap();
    assert_eq!(
        log,
        "00:00:00 info atlas run: started demo run\n00:00:00 info atlas run: tick 1 fine run\n"
    );
}

#[test]
fn a_fatal_error_writes_a_report_and_a_clean_run_writes_none() {
    let project = Folder::new("{}");
    let reports = Reports::new(project.path(), 20, tail_with(&[]));
    let (result, path) = guarded(&reports, || Ok(7));
    assert_eq!(result.unwrap(), 7);
    assert!(path.is_none());
    assert!(folders(&project.reports()).is_empty());
    let (result, path) = guarded(&reports, || -> atlas_core::Result<()> {
        Err(AtlasError::InvalidArgument("the tick failed".into()))
    });
    assert!(result.is_err());
    let report = std::fs::read_to_string(path.unwrap().join("report.txt")).unwrap();
    assert!(report.contains("kind: fatal"), "{report}");
    assert!(report.contains("the tick failed"), "{report}");
}

#[test]
fn reports_keep_only_the_newest() {
    let project = Folder::new("{}");
    let reports = Reports::new(project.path(), 3, tail_with(&[]));
    // A folder that is not a report is never removed.
    std::fs::create_dir_all(project.reports().join("notes")).unwrap();
    let report = Report {
        kind: ReportKind::Fatal,
        reason: "x",
        place: None,
    };
    let mut written = Vec::new();
    for i in 0..5 {
        written.push(reports.write_at(&report, 1_700_000_000 + i, 7).unwrap());
    }
    // Two in the same second of the same process get distinct folders.
    let twin = reports.write_at(&report, 1_700_000_004, 7).unwrap();
    assert_ne!(twin, written[4]);
    let kept = folders(&project.reports());
    assert_eq!(
        kept,
        [
            "20231114T221323Z-7",
            "20231114T221324Z-7",
            "20231114T221324Z-7-002",
            "notes"
        ]
    );
}

#[test]
fn hang_watchdog_names_the_last_zone() {
    let project = Folder::new("{}");
    let reports = Arc::new(Reports::new(project.path(), 20, tail_with(&["before"])));
    let heart = Arc::new(Heartbeat::new(vec!["first".into(), "stall".into()]));
    let (send, receiver) = std::sync::mpsc::channel();
    let watchdog = Watchdog::start(
        Arc::clone(&heart),
        Duration::from_millis(100),
        Arc::clone(&reports),
        Box::new(move |path: &Path| {
            let _ = send.send(path.to_path_buf());
        }),
    )
    .unwrap();
    heart.enter("runtime.step", 41);
    heart.system_done("first");
    // The main thread stops beating; the watchdog notices within its time.
    let noticed = receiver.recv_timeout(Duration::from_secs(20)).unwrap();
    let written = watchdog.stop();
    assert_eq!(written, std::slice::from_ref(&noticed));
    let report = std::fs::read_to_string(noticed.join("report.txt")).unwrap();
    assert!(report.contains("kind: hang"), "{report}");
    assert!(report.contains("runtime.step"), "{report}");
    assert!(report.contains("tick 41"), "{report}");
    assert!(report.contains("after system `first`"), "{report}");
    assert!(report.contains("next system `stall`"), "{report}");
}

#[test]
fn a_beating_loop_is_not_a_hang() {
    let project = Folder::new("{}");
    let reports = Arc::new(Reports::new(project.path(), 20, tail_with(&[])));
    let heart = Arc::new(Heartbeat::new(Vec::new()));
    let watchdog = Watchdog::start(
        Arc::clone(&heart),
        Duration::from_secs(2),
        reports,
        Box::new(|_: &Path| {}),
    )
    .unwrap();
    let until = Instant::now() + Duration::from_millis(300);
    let mut tick = 0;
    while Instant::now() < until {
        heart.enter("runtime.step", tick);
        tick += 1;
        std::thread::yield_now();
    }
    assert!(watchdog.stop().is_empty());
    assert!(folders(&project.reports()).is_empty());
}

#[test]
fn the_limits_of_a_run_keep_its_own_time_and_wait_longer_for_work() {
    let seconds = Duration::from_secs;
    let short = Limits::of(seconds(5));
    assert_eq!((short.still, short.work), (seconds(5), seconds(60)));
    // A project that waits longer than the work's limit is not reported earlier for it.
    let long = Limits::of(seconds(300));
    assert_eq!((long.still, long.work), (seconds(300), seconds(300)));
}

#[test]
fn known_work_ends_where_it_began() {
    let heart = Heartbeat::new(vec!["first".into(), "second".into()]);
    heart.enter("runtime.step", 3);
    heart.system_done("first");
    let before = heart.place();
    assert!(!heart.working());
    let inside = heart.work("audio.load", || (heart.working(), heart.place()));
    assert_eq!(inside, (true, "audio.load at tick 3".to_owned()));
    assert_eq!((heart.working(), heart.place()), (false, before));
    // Work begun without an end ends at the next beat of the loop.
    heart.begin_work("window.start");
    assert!(heart.working());
    heart.enter("runtime.frame", 3);
    assert!(!heart.working());
}

#[test]
fn the_first_frame_of_a_source_is_known_work_and_the_next_is_not() {
    let project = Folder::new("{}");
    let mut run = run_project(project.path(), |_| {}).unwrap();
    let heart = Arc::new(Heartbeat::new(Vec::new()));
    run.heart = Some(Arc::clone(&heart));
    let mut source = ProjectSource::new(run).unwrap();
    let mut frame = |steps| {
        let input = atlas_platform::InputState::default();
        let dt = Duration::from_millis(1);
        source.paused_view(dt, steps, &input).unwrap();
        (heart.working(), heart.place())
    };
    assert_eq!(frame(0), (true, "runtime.first-frame at tick 0".to_owned()));
    assert_eq!(frame(0), (false, "runtime.frame at tick 0".to_owned()));
}

#[test]
fn a_run_reports_a_stalled_system_and_names_it() {
    let project = Folder::new("{ watchdog: { seconds: 0.2 } }");
    let reports = project.reports();
    let run = run_project(project.path(), |p| {
        p.add(System::new("first", |_| Ok(())));
        p.add(
            System::new("stall", move |_| {
                // Stalls until the watchdog has written its report (or a generous deadline).
                let deadline = Instant::now() + Duration::from_secs(20);
                while folders(&reports).is_empty() && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Ok(())
            })
            .after("first"),
        );
    })
    .unwrap();
    let mut lines = Vec::new();
    run_loaded(
        run,
        &args(project.path(), 1),
        &mut || None,
        &mut |_| {},
        &mut |l| lines.push(l),
    )
    .unwrap();
    let kept = folders(&project.reports());
    assert_eq!(kept.len(), 1, "{lines:?}");
    let folder = project.reports().join(&kept[0]);
    let line = format!("atlas run: hang report {}", folder.display());
    assert!(lines.contains(&line), "{lines:?}");
    let report = std::fs::read_to_string(folder.join("report.txt")).unwrap();
    assert!(report.contains("after system `first`"), "{report}");
    assert!(report.contains("next system `stall`"), "{report}");
    let log = std::fs::read_to_string(folder.join("log.txt")).unwrap();
    assert!(log.contains("atlas run: started demo"), "{log}");
}

#[test]
fn a_run_that_fails_fatally_prints_its_report() {
    let project = Folder::new("{ reports: { keep: 2 } }");
    let run = run_project(project.path(), |p| {
        p.add(
            System::new("broken", |_| {
                Err(AtlasError::InvalidArgument("the state is gone".into()))
            })
            .policy(FailurePolicy::FailFast),
        );
    })
    .unwrap();
    let mut lines = Vec::new();
    let error = run_loaded(
        run,
        &args(project.path(), 3),
        &mut || None,
        &mut |_| {},
        &mut |l| lines.push(l),
    )
    .unwrap_err();
    let kept = folders(&project.reports());
    assert_eq!(kept.len(), 1);
    let folder = project.reports().join(&kept[0]);
    assert_eq!(
        lines.last().unwrap(),
        &format!("atlas run: report {}", folder.display())
    );
    assert!(error.to_string().contains("the state is gone"), "{error}");
}

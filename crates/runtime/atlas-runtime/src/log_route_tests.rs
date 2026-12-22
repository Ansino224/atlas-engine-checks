//! The run routes every line through its log filter (LOG-3): run lines carry a level and a
//! category, an old line still parses, a muted warning reaches nothing, a muted error reaches
//! the log tail, its file and the crash report but not the output, `--log` sets the level over
//! the project's, and no log setting changes the world.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use atlas_core::{AtlasError, ErrorCode, LogFile, LogFilter, LogLine, LogTail, Route, Severity};
use atlas_project::LogSettings;

use crate::log_route::{route_line, run_filter, LogRoute};
#[cfg(feature = "physics")]
use crate::project_main::run_main;
use crate::report::{guarded, Reports, LOG_LINES};

/// A temporary folder removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(settings: &str, scene: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("atlas-runtime-log-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        std::fs::write(
            dir.join("project.atl"),
            "//! atlas project 1\n{ name: \"logs\", engine_api: \"0.1..0.2\", trust: \"full\", \
             entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("settings.atl"),
            format!("//! atlas settings 1\n{settings}\n"),
        )
        .unwrap();
        std::fs::write(dir.join("scenes/main.atl"), scene).unwrap();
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

fn code(text: &str) -> ErrorCode {
    ErrorCode::parse(text).unwrap()
}

fn muting(text: &str) -> LogFilter {
    LogFilter::default().with_mute(code(text))
}

#[test]
fn run_lines_carry_level_and_category() {
    let l = LogLine::run_line(0, "atlas run: debug[game.ai]: path found");
    assert_eq!((l.level, l.category.as_str()), (Severity::Debug, "game.ai"));
    let l = LogLine::run_line(0, "atlas run: trace[render]: pass 3");
    assert_eq!((l.level, l.category.as_str()), (Severity::Trace, "render"));
    let l = LogLine::run_line(0, "warning[project]: ATL-PROJECT-0036 gone");
    assert_eq!(
        (l.level, l.category.as_str()),
        (Severity::Warning, "project")
    );
    assert_eq!(l.code, "ATL-PROJECT-0036");
    let l = LogLine::run_line(0, "atlas run: info: loaded");
    assert_eq!((l.level, l.category.as_str()), (Severity::Info, "run"));
    // A coded line names its code's category.
    let l = LogLine::run_line(
        0,
        "atlas run: warning: tick 9 ATL-PHYS-0012 entity ent_a: slow",
    );
    assert_eq!((l.level, l.category.as_str()), (Severity::Warning, "phys"));
    let l = LogLine::run_line(0, "atlas run: tick 9 ATL-SIM-0002 system spin: note");
    assert_eq!((l.level, l.category.as_str()), (Severity::Info, "sim"));
    // The run's protocol has no category, so no filter touches it.
    for protocol in [
        "atlas run: started logs",
        "atlas run: tick 60 result 1a2b",
        "atlas run: paused on error ATL-RUN-0004 after tick 3",
    ] {
        let l = LogLine::run_line(0, protocol);
        assert_eq!(l.category, "", "{protocol}");
        let quiet = LogFilter::new(Severity::Error).with_mute(code("ATL-RUN-0004"));
        assert_eq!(route_line(&quiet, &l), Route::Keep, "{protocol}");
    }
}

#[test]
fn an_old_run_line_still_parses() {
    let l = LogLine::run_line(0, "error: ATL-RUN-0004: no project");
    assert_eq!((l.level, l.category.as_str()), (Severity::Error, "run"));
    assert_eq!(l.code, "ATL-RUN-0004");
    let l = LogLine::run_line(0, "atlas run: warning: no sound");
    assert_eq!((l.level, l.category.as_str()), (Severity::Warning, "run"));
    let l = LogLine::run_line(0, "warning: slow");
    assert_eq!(l.level, Severity::Warning);
    // A bracket that is no category is read as before: the level word only.
    let l = LogLine::run_line(0, "atlas run: warning[Bad Name]: x");
    assert_eq!((l.level, l.category.as_str()), (Severity::Warning, "run"));
    // `information` is no level word.
    let l = LogLine::run_line(0, "atlas run: information");
    assert_eq!((l.level, l.category.as_str()), (Severity::Info, ""));
}

#[test]
fn a_muted_warning_is_not_printed_or_filed() {
    let tail = Arc::new(LogTail::new(LOG_LINES));
    let route = LogRoute::new(muting("ATL-PROJECT-0036"), Arc::clone(&tail));
    let mut printed = Vec::new();
    let line = "atlas run: warning: tick 9 ATL-PROJECT-0036 entity ent_a: gone".to_owned();
    assert_eq!(route.line(line, &mut |l| printed.push(l)), Route::Drop);
    assert!(printed.is_empty());
    assert!(tail.is_empty());
    // Another warning passes to both.
    let other = "atlas run: warning: tick 9 ATL-PHYS-0012 entity ent_a: slow".to_owned();
    assert_eq!(
        route.line(other.clone(), &mut |l| printed.push(l)),
        Route::Keep
    );
    assert_eq!(printed, [other]);
    assert_eq!(tail.len(), 1);
}

#[test]
fn a_muted_error_is_filed_and_in_the_report_but_not_printed() {
    let folder = Folder::new("{}", "");
    let file = LogFile::create(&folder.path().join("logs"), "run", "header", 1 << 20).unwrap();
    let tail = Arc::new(LogTail::with_file(LOG_LINES, file));
    let route = LogRoute::new(muting("ATL-RUN-0004"), Arc::clone(&tail));
    let mut printed = Vec::new();
    let line = "atlas run: error: tick 3 ATL-RUN-0004 system spin: broke".to_owned();
    assert_eq!(
        route.line(line, &mut |l| printed.push(l)),
        Route::KeepHidden
    );
    assert!(printed.is_empty(), "{printed:?}");
    let filed = std::fs::read_to_string(tail.log_path().unwrap()).unwrap();
    assert!(filed.contains("error run ATL-RUN-0004"), "{filed}");
    let reports = Reports::new(folder.path(), 5, Arc::clone(&tail));
    let (result, report) = guarded(&reports, None, || -> atlas_core::Result<()> {
        Err(AtlasError::Internal("stop".into()))
    });
    assert!(result.is_err());
    let log = std::fs::read_to_string(report.unwrap().join("log.txt")).unwrap();
    assert!(
        log.contains("ATL-RUN-0004 atlas run: error: tick 3"),
        "{log}"
    );
}

#[test]
fn the_log_flag_overrides_the_project_level() {
    let project = LogSettings {
        level: Some(Severity::Error),
        mute: Some(vec![code("ATL-PROJECT-0036")]),
        ..LogSettings::default()
    };
    let filter = run_filter(&project, Some(Severity::Debug));
    assert_eq!(filter.level(), Severity::Debug);
    assert_eq!(
        filter.mute(),
        [code("ATL-PROJECT-0036")],
        "--log keeps the mute"
    );
    assert_eq!(run_filter(&project, None).level(), Severity::Error);
    assert_eq!(
        run_filter(&LogSettings::default(), None),
        LogFilter::default()
    );
    // The command line reads it.
    let args = crate::parse_run_args(&["p".into(), "--log".into(), "debug".into()]).unwrap();
    assert_eq!(args.log, Some(Severity::Debug));
    let args = crate::parse_run_args(&["p".into(), "--log=warning".into()]).unwrap();
    assert_eq!(args.log, Some(Severity::Warning));
    assert!(crate::parse_run_args(&["p".into(), "--log".into(), "off".into()]).is_err());
    assert!(crate::parse_run_args(&["p".into(), "--log".into()]).is_err());
}

/// A floor and a box past its edge that falls below the kill height in a second.
#[cfg(feature = "physics")]
const FALLING: &str = "//! atlas scene 1\n{\n  entities: [\n    \
    { id: \"ent_floor\", transform: { position: [0.0, -0.5, 0.0] }, RigidBody: { kind: \"static\", ccd: false }, \
    Collider: { shape: \"box\", half_extents: { x: 5.0, y: 0.5, z: 5.0 }, radius: 0.0, half_height: 0.0, \
    boxes: [], friction: 0.5, restitution: 0.0, density: 1000.0 } },\n    \
    { id: \"ent_faller\", transform: { position: [20.0, 1.0, 0.0] }, RigidBody: { kind: \"dynamic\", ccd: false }, \
    Collider: { shape: \"box\", half_extents: { x: 0.5, y: 0.5, z: 0.5 }, radius: 0.0, half_height: 0.0, \
    boxes: [], friction: 0.5, restitution: 0.0, density: 1000.0 } },\n  ],\n}\n";

#[cfg(feature = "physics")]
fn run_lines(folder: &Folder, extra: &[&str]) -> (u8, Vec<String>) {
    let mut args = vec![
        folder.path().display().to_string(),
        "--frames".into(),
        "90".into(),
    ];
    args.extend(extra.iter().map(|a| (*a).to_owned()));
    let mut lines = Vec::new();
    let code = run_main(&args, |_| {}, &mut || None, &mut |_| {}, &mut |line| {
        lines.push(line);
    });
    (code, lines)
}

#[cfg(feature = "physics")]
#[test]
fn a_muted_code_makes_no_line_in_a_run() {
    let plain = Folder::new("{ physics: { kill_height: -2.0 } }", FALLING);
    let (code, lines) = run_lines(&plain, &[]);
    assert_eq!(code, 0, "{lines:?}");
    assert!(
        lines.iter().any(|l| l.contains("ATL-PROJECT-0036")),
        "the box falls out: {lines:?}"
    );
    let muted = Folder::new(
        "{ physics: { kill_height: -2.0 }, log: { mute: [\"ATL-PROJECT-0036\"] } }",
        FALLING,
    );
    let (code, lines) = run_lines(&muted, &[]);
    assert_eq!(code, 0, "{lines:?}");
    assert!(
        !lines.iter().any(|l| l.contains("ATL-PROJECT-0036")),
        "{lines:?}"
    );
    // A level of error drops the warning too; `--log` brings it back.
    let quiet = Folder::new(
        "{ physics: { kill_height: -2.0 }, log: { level: \"error\" } }",
        FALLING,
    );
    let (_, lines) = run_lines(&quiet, &[]);
    assert!(!lines.iter().any(|l| l.contains("ATL-PROJECT-0036")));
    let (_, lines) = run_lines(&quiet, &["--log", "info"]);
    assert!(lines.iter().any(|l| l.contains("ATL-PROJECT-0036")));
}

#[cfg(feature = "physics")]
#[test]
fn log_settings_do_not_change_the_world_hash() {
    let report = |settings: &str| {
        let folder = Folder::new(settings, FALLING);
        let (code, lines) = run_lines(&folder, &[]);
        assert_eq!(code, 0, "{lines:?}");
        lines.last().cloned().unwrap()
    };
    let base = report("{ physics: { kill_height: -2.0 } }");
    assert!(base.contains("result"), "{base}");
    for log in [
        "{ physics: { kill_height: -2.0 }, log: { level: \"trace\" } }",
        "{ physics: { kill_height: -2.0 }, log: { level: \"error\" } }",
        "{ physics: { kill_height: -2.0 }, log: { mute: [\"ATL-PROJECT-0036\"] } }",
    ] {
        assert_eq!(report(log), base, "{log}");
    }
}

#[test]
fn a_live_log_level_changes_the_next_route() {
    let tail = Arc::new(LogTail::new(LOG_LINES));
    let route = LogRoute::new(run_filter(&LogSettings::default(), None), Arc::clone(&tail));
    let debug = "atlas run: debug[game.ai]: path found".to_owned();
    let mut printed = Vec::new();
    assert_eq!(
        route.line(debug.clone(), &mut |l| printed.push(l)),
        Route::Drop
    );
    route.apply_live("log.level", "\"debug\"").unwrap();
    assert_eq!(
        route.line(debug.clone(), &mut |l| printed.push(l)),
        Route::Keep
    );
    assert_eq!(printed, std::slice::from_ref(&debug));
    // Each key replaces its own part: a mute keeps the level set before.
    route
        .apply_live("log.mute", "[\"ATL-PROJECT-0036\"]")
        .unwrap();
    assert_eq!(route.filter().level(), Severity::Debug);
    assert_eq!(route.filter().mute(), [code("ATL-PROJECT-0036")]);
    route
        .apply_live("log.categories", "[\"game=error\"]")
        .unwrap();
    assert_eq!(route.line(debug, &mut |l| printed.push(l)), Route::Drop);
    // A refused value or key changes nothing.
    for (key, value) in [
        ("log.level", "\"off\""),
        ("log.colour", "true"),
        ("log.level", "{"),
    ] {
        assert!(route.apply_live(key, value).is_err(), "{key} {value}");
    }
    assert_eq!(route.filter().level(), Severity::Debug);
}

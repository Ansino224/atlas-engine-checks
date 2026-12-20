//! Pause on error (studio-ux-v2 PT-7, studio-run-and-debug 2.2): with the `pause-on-error on`
//! control line a controlled run pauses at the end of the tick that logged a coded error (never
//! a warning) and says so in one line; `resume` runs until the next error. A view source ends
//! its frame at that tick, so a window or Game panel run pauses there too.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use atlas_core::{AtlasError, Severity};
use atlas_platform::InputState;
use atlas_sim::System;

use crate::project::{run_project, Project};
use crate::{parse_control, run_controlled, Control, ProjectSource, RunReport, ViewSource};

/// A temporary data project, removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "atlas-runtime-error-pause-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        std::fs::write(
            dir.join("project.atl"),
            "//! atlas project 1\n{ name: \"demo\", engine_api: \"0.1..0.2\", trust: \"full\", \
             entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
        )
        .unwrap();
        std::fs::write(dir.join("settings.atl"), "//! atlas settings 1\n{}\n").unwrap();
        std::fs::write(
            dir.join("scenes/main.atl"),
            "//! atlas scene 1\n{ entities: [ { id: \"ent_alpha\", transform: { position: [0.0, 0.0, 0.0] } } ] }\n",
        )
        .unwrap();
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

/// A system that fails on the ticks `at` (a coded error of the run).
fn failing(at: &'static [u64]) -> impl FnOnce(&mut Project) {
    move |p| {
        p.add(System::new("fail", move |ctx| {
            if at.contains(&ctx.tick) {
                Err(AtlasError::InvalidArgument("broken on purpose".into()))
            } else {
                Ok(())
            }
        }));
    }
}

/// A system that logs a coded warning on every tick.
fn warning(p: &mut Project) {
    p.add(System::new("warn", |ctx| {
        let mut d = AtlasError::InvalidArgument("only a warning".into()).to_diagnostic();
        d.severity = Severity::Warning;
        ctx.diagnostics
            .report(d.with_context("tick", ctx.tick.to_string()));
        Ok(())
    }));
}

/// Polls with no control line before a paused run is answered.
const QUIET: u32 = 5;

/// A controlled run up to `limit` ticks: `pause-on-error on` first when `on`, and each time the
/// run says it paused on an error the next of `answers` (a `stop` once they run out), given
/// only after [`QUIET`] polls with no line, so a run that did not pause would tick meanwhile.
fn controlled(
    setup: impl FnOnce(&mut Project),
    limit: u64,
    on: bool,
    answers: &[Control],
) -> (RunReport, Vec<String>) {
    let folder = Folder::new();
    let run = run_project(folder.path(), setup).unwrap();
    let lines = RefCell::new(Vec::<String>::new());
    let mut first = on;
    let mut answered = 0;
    let mut polls = 0_u32;
    let mut quiet = 0;
    let paused = |lines: &RefCell<Vec<String>>| {
        lines
            .borrow()
            .iter()
            .filter(|l| l.starts_with("atlas run: paused on error "))
            .count()
    };
    let report = run_controlled(
        run,
        Some(limit),
        &mut || {
            polls += 1;
            if polls > 10_000 {
                return Some(Control::Stop);
            }
            if std::mem::take(&mut first) {
                return Some(Control::PauseOnError(true));
            }
            if paused(&lines) > answered {
                quiet += 1;
                if quiet < QUIET {
                    return None;
                }
                quiet = 0;
                answered += 1;
                return Some(answers.get(answered - 1).copied().unwrap_or(Control::Stop));
            }
            None
        },
        &mut |_| {},
        &mut |line| lines.borrow_mut().push(line),
    )
    .unwrap();
    (report, lines.into_inner())
}

/// The code a line names (`ATL-DOMAIN-NNNN`).
fn code(line: &str) -> String {
    atlas_core::line_code(line).unwrap_or_default()
}

#[test]
fn run_pauses_on_the_tick_of_the_first_error() {
    assert_eq!(
        parse_control("pause-on-error on"),
        Some(Control::PauseOnError(true))
    );
    assert_eq!(
        parse_control(" pause-on-error off\r"),
        Some(Control::PauseOnError(false))
    );
    for bad in ["pause-on-error", "pause-on-error yes", "Pause-on-error on"] {
        assert_eq!(parse_control(bad), None, "{bad}");
    }
    let (report, lines) = controlled(failing(&[3, 6]), 10, true, &[Control::Stop]);
    assert_eq!(report.ticks, 4, "paused at the end of tick 3: {lines:?}");
    let at = lines
        .iter()
        .position(|l| l.starts_with("atlas run: error: tick 3 ATL-"))
        .unwrap_or_else(|| panic!("{lines:?}"));
    let error = code(&lines[at]);
    assert_eq!(
        lines[at + 1],
        format!("atlas run: paused on error {error} after tick 3"),
        "{lines:?}"
    );
    assert_eq!(
        lines
            .iter()
            .filter(|l| l.starts_with("atlas run: paused"))
            .count(),
        1,
        "{lines:?}"
    );
    // Off (the default), the same errors never pause.
    let (report, lines) = controlled(failing(&[3, 6]), 10, false, &[]);
    assert_eq!(report.ticks, 10);
    assert!(!lines.iter().any(|l| l.contains("paused")), "{lines:?}");
}

#[test]
fn warnings_do_not_pause() {
    let (report, lines) = controlled(warning, 10, true, &[]);
    assert_eq!(report.ticks, 10, "{lines:?}");
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("atlas run: warning: tick 2 ATL-")),
        "the warnings are logged: {lines:?}"
    );
    assert!(!lines.iter().any(|l| l.contains("paused")), "{lines:?}");
}

#[test]
fn resume_runs_until_the_next_error() {
    let (report, lines) = controlled(
        failing(&[2, 6]),
        20,
        true,
        &[Control::Resume, Control::Stop],
    );
    assert_eq!(report.ticks, 7, "{lines:?}");
    let pauses: Vec<&String> = lines
        .iter()
        .filter(|l| l.starts_with("atlas run: paused") || l.starts_with("atlas run: resumed"))
        .collect();
    assert_eq!(pauses.len(), 3, "{lines:?}");
    assert!(pauses[0].ends_with(" after tick 2"), "{pauses:?}");
    assert_eq!(pauses[1], "atlas run: resumed at tick 3");
    assert!(pauses[2].ends_with(" after tick 6"), "{pauses:?}");
    // Switched off while paused, a resumed run goes on past the next error.
    let (report, lines) = controlled(
        failing(&[2, 6]),
        20,
        true,
        &[Control::PauseOnError(false), Control::Resume],
    );
    assert!(report.ticks >= 3, "{lines:?}");
}

#[test]
fn view_source_ends_its_frame_on_the_error_tick() {
    let folder = Folder::new();
    let run = run_project(folder.path(), failing(&[1])).unwrap();
    let errors = std::sync::Arc::clone(run.errors());
    errors.set(true);
    let mut source = ProjectSource::new(run).unwrap();
    let input = InputState::default();
    // Five ticks are due; the second one fails.
    let view = source
        .next_view(Duration::from_millis(5 * 1000 / 60 + 1), &input)
        .unwrap()
        .unwrap();
    assert_eq!(view.ticks, 2, "the frame ends at the error tick");
    assert_eq!(source.run().ticks(), 2);
    let hit = errors.take().unwrap();
    assert_eq!(hit.tick, 1);
    assert!(hit.code.starts_with("ATL-"), "{hit:?}");
    assert!(errors.take().is_none(), "taken once");
    // Without an error the next frame runs every due tick.
    let view = source
        .next_view(Duration::from_millis(3 * 1000 / 60 + 1), &input)
        .unwrap()
        .unwrap();
    assert_eq!(view.ticks, 3);
    // Off, nothing is noted.
    errors.set(false);
    assert!(errors.take().is_none());
}

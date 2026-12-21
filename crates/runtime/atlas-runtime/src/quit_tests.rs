//! `quit_game` in every kind of run (GS-2b, game script calls sections 3.4 and 3.5): a script
//! that calls it in tick 20 ends a headless run after that tick with `atlas run: quit at tick 20`
//! and exit 0, ends a window loop after the frame that ran the tick (`LoopStats::quit`) and a
//! view run the same way; the save asked in the same call is written first, a replay quits at
//! the same tick, and the `.as` and Lua scripts quit alike.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use atlas_core::Result;
use atlas_platform::{Flow, FrameDriver};

use crate::project::{run_project, ProjectRun};
use crate::project_main::run_main;
use crate::view_channel::{FrameChannel, FrameHeader, ViewMessage};
use crate::view_run::{run_view, FrameRenderer, ViewOptions, ViewPresenter};
use crate::{LoopOptions, Presenter, ProjectSource, View, WindowLoop};

/// A guard against a hang only (a loop that never ends when the quit is lost), never a speed
/// claim: the loops below end at tick 20 in a fraction of a second.
const HANG: Duration = Duration::from_mins(5);

/// Counts its ticks; in the 21st (tick 20) it saves to the slot `quit` and quits. A value reads
/// as it was at the start of the call, so the count of this tick is kept in a local.
const QUIT_AS: &str = "void tick() {
    double ticks = value_number(\"ticks\") + 1.0;
    value_set_number(\"ticks\", ticks);
    if (ticks == 21.0) { save_slot(\"quit\"); quit_game(); }
}
";

/// [`QUIT_AS`] in Lua.
const QUIT_LUA: &str = "access = {}
function tick(e)
    local ticks = value_number(\"ticks\") + 1
    value_set_number(\"ticks\", ticks)
    if ticks == 21 then
        save_slot(\"quit\")
        quit_game()
    end
end
";

const SCENE: &str = "//! atlas scene 1\n{\n  entities: [\n    \
    { id: \"ent_world\", transform: { position: [0.0, 0.0, 0.0] } },\n  ],\n}\n";

/// A temporary project folder with `files` (path, text) besides its manifest, removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(files: &[(&str, &str)]) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("atlas-runtime-quit-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let project = "//! atlas project 1\n{ name: \"quits\", engine_api: \"0.1..0.2\", \
                       trust: \"full\", entry_scene: \"scenes/main.atl\", settings: \
                       \"settings.atl\" }\n";
        let base = [
            ("project.atl", project),
            ("settings.atl", "//! atlas settings 1\n{}\n"),
            ("scenes/main.atl", SCENE),
        ];
        for (path, text) in base.iter().chain(files) {
            let path = dir.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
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

fn quitting() -> Folder {
    Folder::new(&[("scripts/quit.as", QUIT_AS)])
}

fn start(folder: &Folder) -> ProjectRun {
    run_project(folder.path(), |_| {}).unwrap()
}

/// `atlas run <folder> <extra>` as a process would run it: the exit code and the lines.
fn run_lines(folder: &Folder, extra: &[&str]) -> (u8, Vec<String>) {
    let mut args = vec![folder.path().display().to_string()];
    args.extend(extra.iter().map(|a| (*a).to_owned()));
    let mut lines = Vec::new();
    let code = run_main(&args, |_| {}, &mut || None, &mut |_| {}, &mut |line| {
        lines.push(line);
    });
    (code, lines)
}

#[test]
fn a_quit_ends_a_headless_run_after_its_tick() {
    for (script, text) in [("scripts/quit.as", QUIT_AS), ("scripts/quit.lua", QUIT_LUA)] {
        let folder = Folder::new(&[(script, text)]);
        let (code, lines) = run_lines(&folder, &["--frames", "100"]);
        assert_eq!(code, 0, "{script}: {lines:?}");
        let quit = lines.iter().position(|l| l == "atlas run: quit at tick 20");
        let quit = quit.unwrap_or_else(|| panic!("{script}: {lines:?}"));
        let last = lines.last().unwrap();
        assert!(
            last.starts_with("atlas run: 21 ticks, "),
            "{script}: {last}"
        );
        assert_eq!(quit, lines.len() - 2, "{script}: the quit, then the report");
    }
    // A controlled run with no end of its own ends there too.
    let folder = quitting();
    let mut lines = Vec::new();
    let report = crate::run_controlled(
        start(&folder),
        None,
        &mut || None,
        &mut |_| {},
        &mut |line| lines.push(line),
    )
    .unwrap();
    assert_eq!(report.ticks, 21);
    assert!(lines.iter().any(|l| l == "atlas run: quit at tick 20"));
    // A run that never quits runs its frames and says nothing of a quit.
    let plain = Folder::new(&[(
        "scripts/count.as",
        "void tick() { value_set_number(\"n\", value_number(\"n\") + 1.0); }\n",
    )]);
    let (code, lines) = run_lines(&plain, &["--frames", "30"]);
    assert_eq!(code, 0);
    assert!(!lines.iter().any(|l| l.contains("quit at")), "{lines:?}");
    assert!(lines.last().unwrap().starts_with("atlas run: 30 ticks, "));
}

#[test]
fn a_run_steps_until_its_quit_and_keeps_the_tick() {
    let folder = quitting();
    let mut run = start(&folder);
    for _ in 0..20 {
        run.step().unwrap();
        assert_eq!(run.quit_at(), None);
    }
    run.step().unwrap();
    assert_eq!(run.quit_at(), Some(20));
    assert_eq!(run.ticks(), 21);
    // The first quit's tick is kept.
    run.step().unwrap();
    assert_eq!(run.quit_at(), Some(20));
}

#[test]
fn a_script_that_only_quits_ends_the_run_and_the_first_quit_is_kept() {
    // No game value is ever set, so the run holds no game state until the quit asks.
    let folder = Folder::new(&[(
        "scripts/leave.as",
        "int t = 0;\nvoid tick() { t += 1; if (t >= 5) quit_game(); }\n",
    )]);
    let mut run = start(&folder);
    for _ in 0..4 {
        run.step().unwrap();
    }
    assert_eq!(run.quit_at(), None);
    run.step().unwrap();
    assert_eq!(run.quit_at(), Some(4));
    // It asks again in every later tick; the first tick that asked is the one kept.
    run.step().unwrap();
    assert_eq!(run.quit_at(), Some(4));
    let (code, lines) = run_lines(&folder, &["--frames", "100"]);
    assert_eq!(code, 0);
    assert!(
        lines.iter().any(|l| l == "atlas run: quit at tick 4"),
        "{lines:?}"
    );
}

#[test]
fn a_save_asked_with_the_quit_is_written_first() {
    let folder = quitting();
    let (code, _) = run_lines(&folder, &["--frames", "100"]);
    assert_eq!(code, 0);
    let mut fresh = start(&folder);
    let slots = fresh.save_slots().unwrap();
    assert!(slots.iter().any(|s| s.slot == "quit"), "{slots:?}");
    fresh.load_slot("quit").unwrap();
    let state = fresh.game_state().cloned().unwrap();
    assert_eq!(
        state.value("ticks"),
        Some(atlas_script_as::GameValue::Number(21.0)),
        "the save holds the world of the quitting tick"
    );
}

#[test]
fn a_replay_quits_at_the_same_tick() {
    let folder = quitting();
    let file = folder.path().join("quit.rec.atl");
    let file = file.display().to_string();
    let (code, recorded) = run_lines(&folder, &["--frames", "100", "--record", &file]);
    assert_eq!(code, 0, "{recorded:?}");
    let (code, replayed) = run_lines(&folder, &["--frames", "100", "--replay", &file]);
    assert_eq!(code, 0, "{replayed:?}");
    let ends = |lines: &[String]| lines[lines.len() - 2..].to_vec();
    assert_eq!(ends(&replayed), ends(&recorded));
    assert_eq!(ends(&replayed)[0], "atlas run: quit at tick 20");
}

/// Remembers the tick of every picture shown.
#[derive(Default)]
struct Shown(Vec<u64>);

impl Presenter for Shown {
    fn present(&mut self, view: &View, _size: (u32, u32)) -> Result<bool> {
        self.0.push(view.snapshot.tick);
        Ok(true)
    }
}

#[test]
fn a_quit_ends_the_window_loop_after_its_frame() {
    let folder = quitting();
    let source = ProjectSource::new(start(&folder)).unwrap();
    let mut lp = WindowLoop::new(source, Shown::default(), LoopOptions::default());
    let mut driver = FrameDriver::new((64, 48), 1.0);
    // Six ticks are due in each frame of a tenth of a second.
    let frame = Duration::from_millis(100);
    let mut frames = 0;
    while driver.step(&mut lp, frame) == Flow::Continue {
        frames += 1;
        assert!(frame * frames < HANG, "the loop never ended");
    }
    let stats = lp.stats();
    assert_eq!(stats.quit, Some(20));
    assert!(!stats.closed && !stats.stopped);
    assert_eq!(stats.ticks, 21, "no tick after the one that quit");
    assert_eq!(lp.source().run().ticks(), 21);
    assert_eq!(
        lp.presenter().0.last(),
        Some(&21),
        "the frame that ran the tick is shown"
    );
    assert_eq!(stats.presented, stats.frames);
}

/// A view that takes every frame and never closes.
struct Taken;

impl FrameChannel for Taken {
    fn send(&mut self, _header: FrameHeader, _pixels: Vec<u8>) -> Result<()> {
        Ok(())
    }

    fn poll(&mut self) -> Option<ViewMessage> {
        None
    }
}

/// Black frames.
struct Black;

impl FrameRenderer for Black {
    fn render(&mut self, _view: &View, (w, h): (u32, u32)) -> Result<Vec<u8>> {
        Ok(vec![0; w as usize * h as usize * 4])
    }
}

#[test]
fn a_view_run_that_quits_exits_zero() {
    let folder = quitting();
    let source = ProjectSource::new(start(&folder)).unwrap();
    let presenter = ViewPresenter::new(Black, Box::new(Taken));
    let fps = 240.0;
    let options = ViewOptions {
        // A guard against a hang only: five minutes of frames.
        max_frames: Some(HANG.as_secs() * 240),
        fps: Some(fps),
    };
    let stats = run_view(source, presenter, options, None).unwrap();
    assert_eq!(stats.frames.quit, Some(20));
    assert!(!stats.closed, "the run ended, not the Studio");
    assert_eq!(stats.frames.ticks, 21);
}

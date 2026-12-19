//! Lua scripts as systems of a project run (ADR 0047, amendment of 2026-11-28): the data project
//! of `tests/lua_project` (no `Cargo.toml`) moved by its `scripts/mover.lua` from recorded input,
//! with the scripts of `tests/lua_extra` added per test.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]
#![expect(
    clippy::float_cmp,
    reason = "places are compared rounded to millimetres"
)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_platform::{ButtonState, InputState, Key, PlatformEvent};

use crate::project::{run_project, ProjectRun};

/// The fixture project, file by file.
const PROJECT: [(&str, &str); 4] = [
    (
        "project.atl",
        include_str!("../tests/lua_project/project.atl"),
    ),
    (
        "settings.atl",
        include_str!("../tests/lua_project/settings.atl"),
    ),
    (
        "scenes/main.atl",
        include_str!("../tests/lua_project/scenes/main.atl"),
    ),
    (
        "scripts/mover.lua",
        include_str!("../tests/lua_project/scripts/mover.lua"),
    ),
];

const ENDLESS: &str = include_str!("../tests/lua_extra/endless.lua");
const DIVIDE: &str = include_str!("../tests/lua_extra/divide.lua");
const RISE: &str = include_str!("../tests/lua_extra/rise.lua");

/// A copy of the fixture project with `extra` files, removed on drop.
struct Game(PathBuf);

impl Game {
    fn new(extra: &[(&str, &str)]) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("atlas-runtime-lua-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let files = PROJECT
            .iter()
            .map(|(p, t)| ((*p).to_owned(), *t))
            .chain(extra.iter().map(|(p, t)| ((*p).to_owned(), *t)));
        for (path, text) in files {
            let path = dir.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn run(&self) -> ProjectRun {
        run_project(self.path(), |_| {}).unwrap()
    }

    /// `atlas run` on the copy with `args` after the folder; the exit code and the lines.
    fn atlas_run(&self, args: &[&str]) -> (u8, Vec<String>) {
        let mut all = vec![self.path().to_string_lossy().into_owned()];
        all.extend(args.iter().map(|a| (*a).to_owned()));
        let mut lines = Vec::new();
        let code = crate::run_main(&all, |_| {}, &mut || None, &mut |_| {}, &mut |line| {
            lines.push(line);
        });
        (code, lines)
    }
}

impl Drop for Game {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn key(key: Key, state: ButtonState) -> PlatformEvent {
    PlatformEvent::Key {
        key,
        state,
        repeat: false,
    }
}

/// W held for half a second, then D for half a second.
fn wasd() -> Vec<(u64, PlatformEvent)> {
    vec![
        (0, key(Key::Char('W'), ButtonState::Pressed)),
        (30, key(Key::Char('W'), ButtonState::Released)),
        (30, key(Key::Char('D'), ButtonState::Pressed)),
    ]
}

/// Runs `ticks` ticks, one frame each, applying the events of `script` at their tick.
fn play(run: &mut ProjectRun, ticks: u64, script: &[(u64, PlatformEvent)]) {
    let mut raw = InputState::default();
    for tick in 0..ticks {
        raw.begin_frame();
        for (_, event) in script.iter().filter(|(t, _)| *t == tick) {
            raw.apply(event);
        }
        run.feed(&raw);
        run.step().unwrap();
    }
}

/// The place of `id` rounded to millimetres.
fn place(run: &mut ProjectRun, id: &str) -> [f64; 3] {
    let at = run
        .places()
        .unwrap()
        .into_iter()
        .find(|(name, _)| name == id)
        .unwrap()
        .1;
    at.map(|v| (v * 1000.0).round() / 1000.0)
}

#[test]
fn data_project_lua_moves_entity_with_recorded_wasd() {
    let game = Game::new(&[]);
    assert!(!game.path().join("Cargo.toml").exists(), "a data project");
    let mut run = game.run();
    assert_eq!(run.systems(), 1, "the one script");
    assert!(
        run.system_order()
            .unwrap()
            .contains(&"script:scripts/mover.lua".to_owned()),
        "the script is a system of the schedule"
    );
    run.record();
    play(&mut run, 60, &wasd());
    // 30 ticks forward (W) at 2 m/s, then 30 ticks right (D): one metre each way.
    assert_eq!(place(&mut run, "ent_player1"), [1.0, 0.0, -1.0]);
    assert_eq!(place(&mut run, "ent_marker1"), [6.0, 0.0, -1.0]);
    assert!(run.diagnostic_lines().unwrap().is_empty());
    // The recording replayed through `atlas run` moves the entity the same way.
    let recording = run.take_recording().unwrap().to_atl().unwrap();
    let file = game.path().join("wasd.atl");
    std::fs::write(&file, recording).unwrap();
    let file = file.to_string_lossy().into_owned();
    let (code, lines) = game.atlas_run(&["--replay", &file, "--frames", "60", "--places"]);
    assert_eq!(code, 0, "{lines:?}");
    assert!(
        lines.contains(&"atlas run: place ent_player1 1 0 -1".to_owned()),
        "{lines:?}"
    );
    assert!(
        lines.contains(&"atlas run: place ent_marker1 6 0 -1".to_owned()),
        "{lines:?}"
    );
    let report = run.report().unwrap();
    let result = format!("atlas run: tick 60 result {}", report.hash);
    assert!(lines.contains(&result), "{lines:?}");
}

#[test]
fn lua_instruction_budget_stops_an_endless_loop_and_run_continues() {
    let game = Game::new(&[("scripts/endless.lua", ENDLESS)]);
    let mut run = game.run();
    assert_eq!(run.systems(), 2);
    play(
        &mut run,
        3,
        &[(0, key(Key::Char('D'), ButtonState::Pressed))],
    );
    let lines = run.diagnostic_lines().unwrap();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].starts_with(
            "atlas run: error: tick 0 ATL-LUA-0005 system script:scripts/endless.lua: "
        ),
        "{lines:?}"
    );
    assert!(
        lines[0].contains("budget of 1000000 instructions"),
        "{lines:?}"
    );
    // The mover ran on every tick: 3 ticks at 2 m/s.
    assert_eq!(place(&mut run, "ent_player1"), [0.1, 0.0, 0.0]);
    play(&mut run, 1, &[]);
    let lines = run.diagnostic_lines().unwrap();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].starts_with("atlas run: error: tick 3 ATL-LUA-0005"),
        "{lines:?}"
    );
    assert_eq!(run.ticks(), 4);
}

#[test]
fn lua_error_names_script_and_entity() {
    let game = Game::new(&[("scripts/divide.lua", DIVIDE)]);
    let mut run = game.run();
    play(&mut run, 2, &[]);
    let lines = run.diagnostic_lines().unwrap();
    assert_eq!(lines.len(), 1, "two ticks, one line: {lines:?}");
    assert!(
        lines[0].starts_with(
            "atlas run: error: tick 0 ATL-LUA-0007 system script:scripts/divide.lua entity ent_marker1: "
        ),
        "{lines:?}"
    );
    assert!(lines[0].contains("scripts/divide.lua:8:"), "{lines:?}");
    assert!(lines[0].contains("attempt to divide by zero"), "{lines:?}");
    assert_eq!(
        place(&mut run, "ent_marker1"),
        [5.0, 0.0, 0.0],
        "not written"
    );
}

#[test]
fn a_refused_lua_script_refuses_the_project_naming_the_file() {
    let game = Game::new(&[(
        "scripts/clock.lua",
        "access = {}\nfunction tick(e) local t = os.time() end\n",
    )]);
    let error = run_project(game.path(), |_| {}).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-LUA-0002");
    let text = error.to_string();
    assert!(text.contains("scripts/clock.lua"), "{text}");
    assert!(text.contains("`os`"), "{text}");
}

#[cfg(feature = "scripts")]
#[test]
fn lua_and_as_scripts_run_in_one_project() {
    let game = Game::new(&[(
        "scripts/rise.as",
        "void tick(LocalTransform& t) {\n    t.translation.y += dt();\n}\n",
    )]);
    let mut run = game.run();
    assert_eq!(run.systems(), 2);
    play(&mut run, 30, &wasd());
    assert_eq!(place(&mut run, "ent_player1"), [0.0, 0.5, -1.0]);
}

#[test]
fn lua_run_same_hash_every_time_and_at_1_2_4_8_threads() {
    let game = Game::new(&[("scripts/rise.lua", RISE)]);
    let mut hashes = Vec::new();
    for threads in [1, 1, 2, 4, 8, 1] {
        let mut run = run_project(game.path(), |p| {
            p.threads(threads);
        })
        .unwrap();
        play(&mut run, 60, &wasd());
        assert_eq!(place(&mut run, "ent_player1"), [1.0, 1.0, -1.0]);
        assert!(run.diagnostic_lines().unwrap().is_empty());
        hashes.push(run.report().unwrap().hash);
    }
    assert!(hashes.windows(2).all(|w| w[0] == w[1]), "{hashes:?}");
}

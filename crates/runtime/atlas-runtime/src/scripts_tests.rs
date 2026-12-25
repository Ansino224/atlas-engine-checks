//! Scripts as systems of a project run (ADR 0047 decision 2): the data project of
//! `tests/script_project` (no `Cargo.toml`) moved by its `scripts/mover.as` from recorded input,
//! with the scripts of `tests/script_extra` added per test.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]
#![expect(
    clippy::float_cmp,
    reason = "places are compared rounded to millimetres"
)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_platform::{ButtonState, InputState, Key, PlatformEvent};
use atlas_replay::Recording;

use crate::project::{run_project, ProjectRun};

/// The fixture project, file by file.
const PROJECT: [(&str, &str); 4] = [
    (
        "project.atl",
        include_str!("../tests/script_project/project.atl"),
    ),
    (
        "settings.atl",
        include_str!("../tests/script_project/settings.atl"),
    ),
    (
        "scenes/main.atl",
        include_str!("../tests/script_project/scenes/main.atl"),
    ),
    (
        "scripts/mover.as",
        include_str!("../tests/script_project/scripts/mover.as"),
    ),
];

const ENDLESS: &str = include_str!("../tests/script_extra/endless.as");
const DIVIDE: &str = include_str!("../tests/script_extra/divide.as");
const READONLY: &str = include_str!("../tests/script_extra/readonly.as");
const RISE: &str = include_str!("../tests/script_extra/rise.as");
const SPIN: &str = include_str!("../tests/script_extra/spin.as");
const POINTER: &str = include_str!("../tests/script_extra/pointer.as");

/// A copy of the fixture project with `extra` scripts under `scripts/`, removed on drop.
struct Game(PathBuf);

impl Game {
    fn new(extra: &[(&str, &str)]) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("atlas-runtime-scripts-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let files = PROJECT
            .iter()
            .map(|(p, t)| ((*p).to_owned(), *t))
            .chain(extra.iter().map(|(p, t)| (format!("scripts/{p}"), *t)));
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
fn data_project_script_moves_entity_with_recorded_wasd() {
    let game = Game::new(&[]);
    assert!(!game.path().join("Cargo.toml").exists(), "a data project");
    let mut run = game.run();
    assert_eq!(run.systems(), 1, "the one script");
    assert!(
        run.system_order()
            .unwrap()
            .contains(&"script:scripts/mover.as".to_owned()),
        "the script is a system of the schedule"
    );
    run.record();
    play(&mut run, 60, &wasd());
    // 30 ticks forward (W) at 2 m/s, then 30 ticks right (D): one metre each way.
    assert_eq!(place(&mut run, "ent_player1"), [1.0, 0.0, -1.0]);
    assert_eq!(place(&mut run, "ent_marker1"), [6.0, 0.0, -1.0]);
    assert!(run.diagnostic_lines().unwrap().is_empty());
    let recording = Recording::from_atl(&run.take_recording().unwrap().to_atl().unwrap()).unwrap();
    let mut replay = game.run();
    replay.replay(&recording).unwrap();
    play(&mut replay, 60, &[]);
    assert_eq!(place(&mut replay, "ent_player1"), [1.0, 0.0, -1.0]);
    assert_eq!(replay.report().unwrap(), run.report().unwrap());
}

#[test]
fn endless_loop_stops_at_step_budget_and_run_continues() {
    let game = Game::new(&[("endless.as", ENDLESS)]);
    let mut run = game.run();
    assert_eq!(run.systems(), 2);
    play(
        &mut run,
        3,
        &[(0, key(Key::Char('D'), ButtonState::Pressed))],
    );
    // The same failure on every tick is one line (the diagnostics hub counts repeats).
    let lines = run.diagnostic_lines().unwrap();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].starts_with(
            "atlas run: error: tick 0 ATL-SCR-0001 system script:scripts/endless.as: "
        ),
        "{lines:?}"
    );
    assert!(lines[0].contains("step budget of 1000000"), "{lines:?}");
    // The mover ran on every tick: 3 ticks at 2 m/s.
    assert_eq!(place(&mut run, "ent_player1"), [0.1, 0.0, 0.0]);
    // The run goes on: the next tick fails again and is reported again.
    play(&mut run, 1, &[]);
    let lines = run.diagnostic_lines().unwrap();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].starts_with("atlas run: error: tick 3 ATL-SCR-0001"),
        "{lines:?}"
    );
    assert_eq!(run.ticks(), 4);
}

#[test]
fn script_error_names_script_and_entity() {
    let game = Game::new(&[("divide.as", DIVIDE)]);
    let mut run = game.run();
    play(&mut run, 2, &[]);
    let lines = run.diagnostic_lines().unwrap();
    assert_eq!(lines.len(), 1, "two ticks, one line: {lines:?}");
    let at = DIVIDE.lines().position(|l| l.contains(" / ")).unwrap() + 1;
    assert_eq!(
        lines[0],
        format!(
            "atlas run: error: tick 0 ATL-SCR-0002 system script:scripts/divide.as \
             entity ent_marker1: scripts/divide.as:{at}: Arithmetic error in tick: \
             integer division by zero"
        )
    );
    assert_eq!(
        place(&mut run, "ent_marker1"),
        [5.0, 0.0, 0.0],
        "not written"
    );
}

#[test]
fn each_failing_entity_has_its_own_line() {
    let game = Game::new(&[(
        "zero.as",
        "void tick(LocalTransform& t) {\n    int zero = 0;\n    t.translation.y = double(1 / zero);\n}\n",
    )]);
    let mut run = game.run();
    play(&mut run, 2, &[]);
    let lines = run.diagnostic_lines().unwrap();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].contains("entity ent_player1: "), "{lines:?}");
    assert!(lines[1].contains("entity ent_marker1: "), "{lines:?}");
}

#[test]
fn undeclared_write_refuses_the_project_at_load() {
    let game = Game::new(&[("readonly.as", READONLY)]);
    let error = run_project(game.path(), |_| {}).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-SCR-0011");
    let text = error.to_string();
    assert!(text.contains("scripts/readonly.as"), "{text}");
    assert!(text.contains("LocalTransform"), "{text}");
}

#[test]
fn script_run_same_hash_at_1_2_4_8_threads() {
    let game = Game::new(&[("rise.as", RISE)]);
    let mut hashes = Vec::new();
    for threads in [1, 2, 4, 8] {
        let mut run = run_project(game.path(), |p| {
            p.threads(threads);
        })
        .unwrap();
        play(&mut run, 60, &wasd());
        assert_eq!(place(&mut run, "ent_player1"), [1.0, 1.0, -1.0]);
        hashes.push(run.report().unwrap().hash);
    }
    assert!(hashes.windows(2).all(|w| w[0] == w[1]), "{hashes:?}");
}

/// The local rotation of every placed entity.
fn rotations(run: &ProjectRun) -> Vec<atlas_math::Quat> {
    let world = &run.host().sim().world;
    world
        .iter_entities()
        .filter_map(|e| world.get::<atlas_scene::LocalTransform>(e))
        .map(|local| local.0.rotation)
        .collect()
}

#[test]
fn a_rotation_written_by_a_script_each_tick_stays_unit() {
    use atlas_math::{approx_eq, det, Tol};
    let game = Game::new(&[("spin.as", SPIN)]);
    let mut hashes = Vec::new();
    for threads in [1, 4] {
        let mut run = run_project(game.path(), |p| {
            p.threads(threads);
        })
        .unwrap();
        for _ in 0..600 {
            play(&mut run, 1, &[]);
            for q in rotations(&run) {
                assert!(
                    approx_eq(q.length_squared(), 1.0, Tol::UNIT),
                    "{q:?} at tick {}",
                    run.ticks()
                );
            }
        }
        // The repair keeps the turn: 600 half-degree steps about the vertical axis.
        let half = 600.0 * det::atan2(0.0087, 0.99996);
        let turned = atlas_math::Quat::from_xyzw(0.0, det::sin(half), 0.0, det::cos(half));
        for q in rotations(&run) {
            assert!(q.dot(turned) > 1.0 - 1e-9, "{q:?} against {turned:?}");
        }
        hashes.push(run.report().unwrap().hash);
    }
    assert!(hashes.windows(2).all(|w| w[0] == w[1]), "{hashes:?}");
}

#[test]
fn atlas_run_runs_project_scripts() {
    let game = Game::new(&[("rise.as", RISE)]);
    let mut lines = Vec::new();
    let args = [
        game.path().to_string_lossy().into_owned(),
        "--frames".to_owned(),
        "30".to_owned(),
        "--places".to_owned(),
    ];
    let code = crate::run_main(&args, |_| {}, &mut || None, &mut |_| {}, &mut |line| {
        lines.push(line);
    });
    assert_eq!(code, 0, "{lines:?}");
    assert_eq!(
        lines[0],
        "atlas run: started scripted scene scenes/main.atl: 2 entities, 2 systems"
    );
    assert!(
        lines.contains(&"atlas run: place ent_player1 0 0.5 0".to_owned()),
        "{lines:?}"
    );
    assert!(
        lines.contains(&"atlas run: place ent_marker1 5 0.5 0".to_owned()),
        "{lines:?}"
    );
}

#[test]
fn a_script_that_does_not_compile_refuses_the_project_naming_the_file() {
    let game = Game::new(&[("broken.as", "void tick() { int x = ; }")]);
    let error = run_project(game.path(), |_| {}).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-LANG-0005");
    let file = match &error {
        atlas_core::AtlasError::Coded(d) => d.span.as_ref().map(|s| s.file.clone()),
        _ => None,
    };
    assert_eq!(file.as_deref(), Some("scripts/broken.as"), "{error}");
}

#[test]
fn a_headless_run_answers_no_to_a_pointer_hold_and_keeps_the_wish() {
    let game = Game::new(&[("pointer.as", POINTER)]);
    let mut run = game.run();
    let pointer = run.pointer();
    assert!(!pointer.wished());
    play(&mut run, 2, &[]);
    assert!(run.diagnostic_lines().unwrap().is_empty());
    assert_eq!(
        place(&mut run, "ent_player1"),
        [0.0, 0.0, 0.0],
        "no window: no"
    );
    assert!(pointer.wished(), "the wish waits for a window");
    assert_eq!(pointer.asks(), 4, "two entities, two ticks");
}

/// A project with a script of each language: one list, one trait, the `.as` ones first and each
/// language by file, whatever the names say.
#[cfg(all(feature = "lua", feature = "saves"))]
#[test]
fn runtime_runs_both_languages_through_one_trait() {
    use crate::script_state::saved::ScriptStates;
    use atlas_script::{ScriptHost, ScriptState, ScriptValue, StateKey, StateValue};

    let rise =
        "int ticks = 0;\nvoid tick(LocalTransform& t) { ticks += 1; t.translation.y += 1.0; }";
    let turn = "access = { writes = { \"LocalTransform\" } }\nticks = 0\nfunction tick(e)\n  ticks = ticks + 1\n  local t = e.LocalTransform.translation\n  t.y = t.y * 2\nend\n";
    let game = Game::new(&[("a_twice.lua", turn), ("z_rise.as", rise)]);
    let mut run = game.run();
    assert_eq!(run.systems(), 3);
    play(&mut run, 3, &[]);
    assert!(run.diagnostic_lines().unwrap().is_empty());
    // The `.as` script first in each tick: ((0 + 1) * 2 + 1) * 2 ...
    assert_eq!(place(&mut run, "ent_player1")[1], 14.0);
    let states = run.host().sim().resources.get::<ScriptStates>().unwrap();
    let mut seen = Vec::new();
    for (file, slot) in &states.scripts {
        let script = crate::script_state::lock(slot);
        let script: &dyn ScriptHost = &**script;
        assert_eq!(script.file(), file);
        seen.push((file.as_str(), script.language().name));
        match script.saved_state().unwrap() {
            ScriptState::Variables(list) => assert!(
                list.is_empty() || list == [("ticks".to_owned(), ScriptValue::I32(6))],
                "{list:?}"
            ),
            ScriptState::Globals(state) => {
                assert_eq!(state.globals.len(), 1);
                assert_eq!(state.globals[0].name, StateKey::Text(b"ticks".to_vec()));
                assert_eq!(state.globals[0].value, StateValue::Int(6));
            }
        }
    }
    assert_eq!(
        seen,
        [
            ("scripts/mover.as", "Atlas script"),
            ("scripts/z_rise.as", "Atlas script"),
            ("scripts/a_twice.lua", "Lua"),
        ]
    );
}

#[test]
fn a_script_keeps_its_place_whatever_its_language() {
    // Each one writes over what the one before left: the order is that of the files.
    let ats = "#! atlas script 1\nsystem two(var t: LocalTransform):\n    t.translation.y = t.translation.y * 10 + 2\n";
    let as_one = "void tick(LocalTransform& t) { t.translation.y = 1.0; }";
    let as_three =
        "void tick(LocalTransform& t) { t.translation.y = t.translation.y * 10.0 + 3.0; }";
    let game = Game::new(&[("p1.as", as_one), ("p2.ats", ats), ("p3.as", as_three)]);
    let mut run = run_project(&game.0, |_| {}).unwrap();
    run.step().unwrap();
    assert_eq!(run.places().unwrap()[0].1[1], 123.0);
}

#[test]
fn two_files_of_one_module_refuse_the_run() {
    let game = Game::new(&[("mover.ats", "#! atlas script 1\n")]);
    let error = run_project(&game.0, |_| {}).err().unwrap();
    assert_eq!(error.code().to_string(), "ATL-PROJECT-0056");
    let shown = error.to_string();
    assert!(
        shown.contains("`scripts/mover.as` and `scripts/mover.ats`"),
        "{shown}"
    );
}

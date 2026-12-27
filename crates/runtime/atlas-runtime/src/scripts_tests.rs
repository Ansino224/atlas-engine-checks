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

/// A behaviour: every carrier climbs at its own speed and counts its own calls; `total` is one
/// for all of them.
const CLIMB: &str = "[export] double speed = 2.0;
[export] int calls = 0;
int total = 0;
[behaviour]
void tick(LocalTransform& t) {
    calls += 1;
    total += 1;
    t.translation.y += speed;
}
";

/// The game of `scripts` with the scene of these entity rows (id, the fields after it).
fn game_of(rows: &[(&str, &str)], scripts: &[(&str, &str)]) -> Game {
    let game = Game::new(scripts);
    let rows: Vec<String> = rows
        .iter()
        .map(|(id, fields)| format!("{{ id: \"{id}\", transform: {{}}, {fields} }}"))
        .collect();
    let scene = format!(
        "//! atlas scene 1\n{{ entities: [ {} ] }}\n",
        rows.join(", ")
    );
    std::fs::write(game.path().join("scenes/main.atl"), scene).unwrap();
    game
}

const THREE: [(&str, &str); 3] = [
    ("ent_first1", "Climb: { speed: 1.0 }"),
    ("ent_plain1", ""),
    ("ent_third1", "Climb: { speed: 3, calls: 10 }"),
];

fn entity(run: &ProjectRun, id: &str) -> atlas_ecs::Entity {
    let world = &run.host().sim().world;
    let named = |e: &atlas_ecs::Entity| {
        let found = world.get::<crate::project::SceneId>(*e);
        found.is_some_and(|name| name.0 == id)
    };
    world.iter_entities().find(named).unwrap()
}

/// The value of the field `field` of the behaviour `script` that the entity `id` carries.
fn field(run: &ProjectRun, id: &str, script: &str, field: &str) -> Option<atlas_reflect::Value> {
    let carried = run
        .host()
        .sim()
        .world
        .get::<atlas_script::Behaviours>(entity(run, id));
    carried?.value(script, field)
}

fn height(run: &mut ProjectRun, id: &str) -> f64 {
    place(run, id)[1]
}

#[test]
fn behaviour_ticks_only_its_carriers() {
    let game = game_of(&THREE, &[("Climb.as", CLIMB)]);
    let mut run = game.run();
    play(&mut run, 2, &[]);
    assert!(run.diagnostic_lines().unwrap().is_empty());
    assert_eq!(height(&mut run, "ent_first1"), 2.0);
    assert_eq!(height(&mut run, "ent_plain1"), 0.0, "it carries nothing");
    assert_eq!(height(&mut run, "ent_third1"), 6.0);
}

#[test]
fn each_entity_keeps_its_own_value() {
    use atlas_reflect::Value;
    let game = game_of(&THREE, &[("Climb.as", CLIMB)]);
    let mut run = game.run();
    play(&mut run, 3, &[]);
    for (id, speed, calls) in [("ent_first1", 1.0, 3), ("ent_third1", 3.0, 13)] {
        assert_eq!(field(&run, id, "Climb", "speed"), Some(Value::Float(speed)));
        assert_eq!(field(&run, id, "Climb", "calls"), Some(Value::Int(calls)));
    }
    assert_eq!(field(&run, "ent_plain1", "Climb", "speed"), None);
}

#[test]
fn unset_field_takes_the_script_default() {
    let game = game_of(
        &[
            ("ent_empty1", "Climb: {}"),
            ("ent_slow01", "Climb: { speed: 0.5 }"),
        ],
        &[("Climb.as", CLIMB)],
    );
    let mut run = game.run();
    play(&mut run, 1, &[]);
    assert_eq!(height(&mut run, "ent_empty1"), 2.0);
    assert_eq!(height(&mut run, "ent_slow01"), 0.5);
}

/// The two roads of a script, chunks on every worker and one entity after the other (a shared
/// variable is written), give one result at any number of threads.
#[test]
fn script_changes_its_own_field_per_entity() {
    let own = "[export] double at = 1.0;\n[behaviour]\nvoid tick(LocalTransform& t) { at = at * 1.5 + 0.1; t.translation.y = at; }";
    let shared = own.replace("{ at = ", "{ seen += 1; at = ") + "\nint seen = 0;\n";
    let fields: Vec<(String, String)> = (0..2500)
        .map(|i| (format!("ent_many{i:04}"), format!("Grow: {{ at: {i}.0 }}")))
        .collect();
    let rows: Vec<(&str, &str)> = fields.iter().map(|(i, f)| (&**i, &**f)).collect();
    let mut hashes = Vec::new();
    for text in [own, &shared] {
        let game = game_of(&rows, &[("Grow.as", text)]);
        for threads in [1, 2, 4, 8] {
            let mut run = run_project(game.path(), |p| {
                p.threads(threads);
            })
            .unwrap();
            play(&mut run, 2, &[]);
            // (3 * 1.5 + 0.1) * 1.5 + 0.1
            assert_eq!(height(&mut run, "ent_many0003"), 7.0);
            hashes.push(run.report().unwrap().hash);
        }
    }
    assert!(hashes.windows(2).all(|w| w[0] == w[1]), "{hashes:?}");
}

#[test]
fn system_script_still_ticks_every_match() {
    // A scene field of its name is data nobody reads, as before.
    let game = game_of(
        &[("ent_first1", "rise: { speed: 9.0 }"), ("ent_other1", "")],
        &[("rise.as", RISE), ("Climb.as", CLIMB)],
    );
    let mut run = game.run();
    play(&mut run, 60, &[]);
    assert_eq!(height(&mut run, "ent_first1"), 1.0);
    assert_eq!(height(&mut run, "ent_other1"), 1.0);
    let carried = |id| {
        let world = &run.host().sim().world;
        world.contains::<atlas_script::Behaviours>(entity(&run, id))
    };
    assert!(!carried("ent_first1") && !carried("ent_other1"));
}

#[test]
fn a_call_that_fails_leaves_the_fields_of_its_entity() {
    let text = "[export] int left = 0;\n[behaviour]\nvoid tick(LocalTransform& t) { left -= 1; t.translation.y = double(10 / left); }";
    let game = game_of(
        &[
            ("ent_fails1", "Count: { left: 1 }"),
            ("ent_works1", "Count: { left: 3 }"),
        ],
        &[("Count.as", text)],
    );
    let mut run = game.run();
    play(&mut run, 2, &[]);
    let lines = run.diagnostic_lines().unwrap();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("entity ent_fails1: "), "{lines:?}");
    let left = |id| field(&run, id, "Count", "left");
    assert_eq!(left("ent_fails1"), Some(atlas_reflect::Value::Int(1)));
    assert_eq!(left("ent_works1"), Some(atlas_reflect::Value::Int(1)));
}

#[test]
fn an_entity_removed_while_it_ticks_is_safe() {
    // Each one removes the entity it names: the first itself, the second one that has not run.
    let text = "[export] int64 victim = -1;\n[export] int calls = 0;\n[behaviour]\nvoid tick(LocalTransform& t) { calls += 1; if (victim >= 0) { despawn(victim); } }";
    let rows = [
        ("ent_itself", "Hunt: { victim: 0 }"),
        ("ent_hunter", "Hunt: { victim: 2 }"),
        ("ent_victim", "Hunt: {}"),
        ("ent_stays1", "Hunt: {}"),
    ];
    let game = game_of(&rows, &[("Hunt.as", text)]);
    // Only a project with prefabs has spawns, and with them the call that removes.
    std::fs::create_dir_all(game.path().join("prefabs")).unwrap();
    let prefab = "//! atlas prefab 1\n{ entities: [ { id: \"ent_part01\" } ] }\n";
    std::fs::write(game.path().join("prefabs/part.atl"), prefab).unwrap();
    let mut run = game.run();
    for (index, (name, _)) in (0..).zip(rows) {
        let found = atlas_script::entity_id(entity(&run, name));
        assert_eq!(found, index, "{name}");
    }
    play(&mut run, 3, &[]);
    let lines = run.diagnostic_lines().unwrap();
    assert!(lines.is_empty(), "{lines:?}");
    let left: Vec<String> = run.places().unwrap().into_iter().map(|p| p.0).collect();
    assert_eq!(left, ["ent_hunter", "ent_stays1"]);
    let calls = field(&run, "ent_stays1", "Hunt", "calls");
    assert_eq!(calls, Some(atlas_reflect::Value::Int(3)));
}

#[test]
fn a_value_that_does_not_fit_is_a_warning_and_the_default() {
    let game = game_of(
        &[(
            "ent_first1",
            "Climb: { speed: \"fast\", calls: 2.5, sped: 1.0 }",
        )],
        &[("Climb.as", CLIMB)],
    );
    let mut run = game.run();
    let lines = run.diagnostic_lines().unwrap();
    assert_eq!(lines.len(), 3, "{lines:?}");
    for (line, name) in lines.iter().zip(["speed", "calls", "sped"]) {
        assert!(line.contains("ATL-PROJECT-0060"), "{line}");
        assert!(line.contains(&format!("`Climb.{name}`")), "{line}");
        assert!(line.contains("ent_first1"), "{line}");
    }
    play(&mut run, 1, &[]);
    assert_eq!(height(&mut run, "ent_first1"), 2.0);
    let game = game_of(&[("ent_first1", "Climb: 3")], &[("Climb.as", CLIMB)]);
    let error = run_project(game.path(), |_| {}).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-SCENE-0013", "{error}");
}

#[test]
fn two_scripts_with_one_name_refuse_the_project() {
    let game = Game::new(&[("Climb.as", CLIMB), ("ai/Climb.as", CLIMB)]);
    let error = run_project(game.path(), |_| {}).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PROJECT-0057");
    let shown = error.to_string();
    assert!(shown.contains("`scripts/Climb.as`"), "{shown}");
    assert!(shown.contains("`scripts/ai/Climb.as`"), "{shown}");
}

#[test]
fn script_named_like_a_component_is_refused() {
    for name in ["Camera", "Look", "LocalTransform"] {
        let file = format!("{name}.as");
        let game = Game::new(&[(&file, CLIMB)]);
        let error = run_project(game.path(), |_| {}).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-PROJECT-0058", "{error}");
        assert!(error.to_string().contains(&file), "{error}");
    }
}

/// A prefab with a behaviour, placed by the scene with an override of its field and spawned.
#[test]
fn a_prefab_carries_its_behaviours() {
    let spawner =
        "int n = 0;\nvoid tick() { n += 1; if (n == 1) { spawn(\"lift\", 0.0, 0.0, 0.0); } }";
    let game = Game::new(&[("Climb.as", CLIMB), ("spawner.as", spawner)]);
    let write = |path: &str, text: &str| {
        let path = game.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "prefabs/lift.atl",
        "//! atlas prefab 1\n{ entities: [ { id: \"ent_lift01\", transform: {}, Climb: { speed: 4.0, sped: 1.0 } } ] }\n",
    );
    write(
        "scenes/main.atl",
        "//! atlas scene 1\n{ entities: [], instances: [ { id: \"ins_lift01\", prefab: \"lift\", overrides: [ { target: \"ent_lift01\", op: \"set\", path: \"Climb.speed\", value: 5.0 } ] } ] }\n",
    );
    let mut run = game.run();
    play(&mut run, 1, &[]);
    let heights = |run: &mut ProjectRun| -> Vec<f64> {
        let places = run.places().unwrap();
        places.into_iter().map(|(_, at)| at[1]).collect()
    };
    let first = heights(&mut run);
    assert_eq!(first.len(), 2, "{first:?}");
    play(&mut run, 1, &[]);
    let mut grew: Vec<f64> = heights(&mut run)
        .iter()
        .zip(&first)
        .map(|(now, then)| now - then)
        .collect();
    grew.sort_by(f64::total_cmp);
    assert_eq!(grew, [4.0, 5.0]);
    // What no field takes is told once for the prefab, and once for the entity of the scene.
    let lines = run.diagnostic_lines().unwrap();
    let told = lines.iter().filter(|l| l.contains("`Climb.sped`")).count();
    assert_eq!((told, lines.len()), (2, 2), "{lines:?}");
}

#[cfg(feature = "saves")]
#[test]
fn a_save_gives_each_entity_its_values_back() {
    let game = game_of(&THREE, &[("Climb.as", CLIMB)]);
    let mut run = game.run();
    // Before the first tick only what the scene sets is known; then every field.
    for ticks in [0, 2] {
        play(&mut run, ticks, &[]);
        run.save_slot("one").unwrap();
        let saved = run.world_hash().unwrap();
        play(&mut run, 3, &[]);
        let later = run.world_hash().unwrap();
        assert_ne!(saved, later);
        run.load_slot("one").unwrap();
        assert_eq!(run.world_hash().unwrap(), saved);
        play(&mut run, 3, &[]);
        assert_eq!(run.world_hash().unwrap(), later);
    }
    let lines = run.diagnostic_lines().unwrap();
    let expected = lines.iter().all(|l| l.contains("ATL-PROJECT-0055"));
    assert!(expected, "only that the project has no id: {lines:?}");
}

#[path = "ats_component_tests.rs"]
mod ats;

#[cfg(feature = "live-reload")]
mod reload {
    use super::{field, height, CLIMB};
    use crate::live_tests::{settle, watched, Folder};
    use crate::project::ProjectRun;
    use atlas_reflect::Value;

    const SCENE: &str = "//! atlas scene 1\n{ entities: [ { id: \"ent_first1\", transform: {}, Climb: { speed: 1.0 } }, { id: \"ent_other1\", transform: {}, Climb: {} } ] }\n";

    /// A run of two carriers after two ticks, then a third with `text` in the file.
    fn reloaded(text: &str) -> (Folder, ProjectRun, Vec<String>) {
        let folder = Folder::new(SCENE, &[("scripts/Climb.as", CLIMB.as_bytes())]);
        let mut run = watched(&folder);
        run.step().unwrap();
        run.step().unwrap();
        folder.write("scripts/Climb.as", text.as_bytes());
        assert_eq!(settle(&mut run, 100), 1);
        run.step().unwrap();
        let lines = run.diagnostic_lines().unwrap();
        (folder, run, lines)
    }

    #[test]
    fn reload_keeps_values_by_name() {
        // `extra` is new, `calls` goes, `speed` has another default.
        let (_folder, mut run, lines) = reloaded(
            "[export] int extra = 7;\n[export] double speed = 50.0;\n[behaviour]\nvoid tick(LocalTransform& t) { t.translation.y += speed * 10.0; }\n",
        );
        assert_eq!(height(&mut run, "ent_first1"), 1.0 + 1.0 + 10.0);
        assert_eq!(height(&mut run, "ent_other1"), 2.0 + 2.0 + 20.0);
        let value = |name| field(&run, "ent_first1", "Climb", name);
        assert_eq!(value("extra"), Some(Value::Int(7)));
        assert_eq!(value("calls"), None);
        let said = lines.iter().any(|l| l.contains("dropped: total, calls"));
        assert!(said, "{lines:?}");
    }

    #[test]
    fn renamed_field_keeps_its_value_with_was() {
        let text = CLIMB
            .replace(
                "[export] double speed",
                "[export, was(\"speed\")] double pace",
            )
            .replace("+= speed", "+= pace");
        let (_folder, mut run, lines) = reloaded(&text);
        assert_eq!(height(&mut run, "ent_first1"), 3.0);
        let value = |name| field(&run, "ent_first1", "Climb", name);
        assert_eq!(value("pace"), Some(Value::Float(1.0)));
        assert_eq!(value("calls"), Some(Value::Int(3)));
        assert!(!lines.iter().any(|l| l.contains("dropped")), "{lines:?}");
    }

    #[test]
    fn a_reload_does_not_turn_a_behaviour_into_a_system() {
        let (_folder, mut run, lines) =
            reloaded("void tick(LocalTransform& t) { t.translation.y += 100.0; }\n");
        assert_eq!(height(&mut run, "ent_first1"), 3.0, "the old version runs");
        assert!(
            lines.iter().any(|l| l.contains("ATL-ASSET-0010")),
            "{lines:?}"
        );
    }
}

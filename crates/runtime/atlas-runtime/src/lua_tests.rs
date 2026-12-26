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

/// Lua behaviours in a run (IN-4): the twins of the `AngelScript` ones in `scripts_tests.rs`.
mod behaviours {
    use super::{place, play, Game};
    use crate::project::ProjectRun;
    use atlas_reflect::Value;

    /// Every carrier climbs at its own speed, counts its own calls and writes its own text;
    /// `total` is one for all of them.
    const CLIMB: &str = "access = { writes = { 'LocalTransform' } }
export.speed = 2.0
export.calls = 0
export.trail = ''
total = 0
---@behaviour
function tick(e)
    export.calls = export.calls + 1
    export.trail = export.trail .. export.calls
    total = total + 1
    local t = e.LocalTransform.translation
    t.y = t.y + export.speed
end
";

    const THREE: [(&str, &str); 3] = [
        ("ent_first1", "Climb: { speed: 1.0, trail: \"a\" }"),
        ("ent_plain1", ""),
        ("ent_third1", "Climb: { speed: 3, calls: 10 }"),
    ];

    /// The game of `scripts` with the scene of these entity rows (id, the fields after it).
    fn game_of(rows: &[(&str, &str)], scripts: &[(&str, &str)]) -> Game {
        let game = Game::new(scripts);
        std::fs::remove_file(game.path().join("scripts/mover.lua")).unwrap();
        let rows: Vec<String> = rows
            .iter()
            .map(|(id, fields)| format!("{{ id: \"{id}\", transform: {{}}, {fields} }}"))
            .collect();
        let rows = rows.join(", ");
        let scene = format!("//! atlas scene 1\n{{ entities: [ {rows} ] }}\n");
        std::fs::write(game.path().join("scenes/main.atl"), scene).unwrap();
        game
    }

    fn entity(run: &ProjectRun, id: &str) -> atlas_ecs::Entity {
        let world = &run.host().sim().world;
        let named = |e: &atlas_ecs::Entity| {
            let found = world.get::<crate::project::SceneId>(*e);
            found.is_some_and(|name| name.0 == id)
        };
        world.iter_entities().find(named).unwrap()
    }

    fn field(run: &ProjectRun, id: &str, script: &str, field: &str) -> Option<Value> {
        let world = &run.host().sim().world;
        let carried = world.get::<atlas_script::Behaviours>(entity(run, id));
        carried?.value(script, field)
    }

    fn height(run: &mut ProjectRun, id: &str) -> f64 {
        place(run, id)[1]
    }

    #[test]
    fn lua_behaviour_ticks_only_carriers() {
        let game = game_of(&THREE, &[("scripts/Climb.lua", CLIMB)]);
        let mut run = game.run();
        play(&mut run, 2, &[]);
        assert!(run.diagnostic_lines().unwrap().is_empty());
        assert_eq!(height(&mut run, "ent_first1"), 2.0);
        assert_eq!(height(&mut run, "ent_plain1"), 0.0, "it carries nothing");
        assert_eq!(height(&mut run, "ent_third1"), 6.0);
    }

    #[test]
    fn each_entity_keeps_its_own_lua_value() {
        let game = game_of(&THREE, &[("scripts/Climb.lua", CLIMB)]);
        let mut run = game.run();
        play(&mut run, 3, &[]);
        for (id, speed, calls, trail) in [
            ("ent_first1", 1.0, 3, "a123"),
            ("ent_third1", 3.0, 13, "111213"),
        ] {
            let value = |name| field(&run, id, "Climb", name);
            assert_eq!(value("speed"), Some(Value::Float(speed)));
            assert_eq!(value("calls"), Some(Value::Int(calls)));
            assert_eq!(value("trail"), Some(Value::Str(trail.to_owned())));
        }
        assert_eq!(field(&run, "ent_plain1", "Climb", "speed"), None);
    }

    #[test]
    fn an_unset_field_takes_the_lua_default() {
        let rows = [
            ("ent_empty1", "Climb: {}"),
            ("ent_slow01", "Climb: { speed: 0.5 }"),
        ];
        let game = game_of(&rows, &[("scripts/Climb.lua", CLIMB)]);
        let mut run = game.run();
        play(&mut run, 1, &[]);
        assert_eq!(height(&mut run, "ent_empty1"), 2.0);
        assert_eq!(height(&mut run, "ent_slow01"), 0.5);
    }

    #[test]
    fn a_value_that_does_not_fit_a_lua_field_is_a_warning() {
        let values = "Climb: { speed: \"fast\", calls: 2.5, trail: 3, sped: 1.0 }";
        let game = game_of(&[("ent_first1", values)], &[("scripts/Climb.lua", CLIMB)]);
        let mut run = game.run();
        let lines = run.diagnostic_lines().unwrap();
        assert_eq!(lines.len(), 4, "{lines:?}");
        for (line, name) in lines.iter().zip(["speed", "calls", "trail", "sped"]) {
            assert!(line.contains("ATL-PROJECT-0060"), "{line}");
            assert!(line.contains(&format!("`Climb.{name}`")), "{line}");
        }
        play(&mut run, 1, &[]);
        assert_eq!(height(&mut run, "ent_first1"), 2.0);
    }

    // The hash of the world has the values of the entities; that of a report, only their places.
    #[cfg(feature = "saves")]
    #[test]
    fn lua_behaviours_give_one_hash_at_1_2_4_8_threads() {
        let fields: Vec<(String, String)> = (0..500)
            .map(|i| {
                let values = format!("Climb: {{ speed: {i}.5, trail: \"{i}\" }}");
                (format!("ent_many{i:04}"), values)
            })
            .collect();
        let rows: Vec<(&str, &str)> = fields.iter().map(|(i, f)| (&**i, &**f)).collect();
        let game = game_of(&rows, &[("scripts/Climb.lua", CLIMB)]);
        let mut hashes = Vec::new();
        for threads in [1, 2, 4, 8] {
            let mut run = crate::project::run_project(game.path(), |p| {
                p.threads(threads);
            })
            .unwrap();
            play(&mut run, 3, &[]);
            assert_eq!(height(&mut run, "ent_many0003"), 10.5);
            hashes.push(run.world_hash().unwrap());
        }
        assert!(hashes.windows(2).all(|w| w[0] == w[1]), "{hashes:?}");
        // The text is part of it.
        let other = CLIMB.replace(".. export.calls", ".. total");
        let game = game_of(&rows, &[("scripts/Climb.lua", &other)]);
        let mut run = game.run();
        play(&mut run, 3, &[]);
        assert_ne!(run.world_hash().unwrap(), hashes[0]);
    }

    #[test]
    fn an_entity_removed_while_its_lua_script_ticks_is_safe() {
        // Each one removes the entity it names: the first itself, the second one that has not run.
        let text = "access = { writes = { 'LocalTransform' } }
export.victim = -1
export.calls = 0
---@behaviour
function tick(e)
    export.calls = export.calls + 1
    if export.victim >= 0 then despawn(export.victim) end
end
";
        let rows = [
            ("ent_itself", "Hunt: { victim: 0 }"),
            ("ent_hunter", "Hunt: { victim: 2 }"),
            ("ent_victim", "Hunt: {}"),
            ("ent_stays1", "Hunt: {}"),
        ];
        let game = game_of(&rows, &[("scripts/Hunt.lua", text)]);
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
        assert_eq!(calls, Some(Value::Int(3)));
    }

    /// A prefab with a behaviour, placed by the scene with an override of its fields and spawned.
    #[test]
    fn a_prefab_carries_its_lua_behaviours() {
        let spawner = "access = {}\nn = 0\nfunction tick() n = n + 1 if n == 1 then spawn('lift', 0.0, 0.0, 0.0) end end\n";
        let game = game_of(
            &[],
            &[
                ("scripts/Climb.lua", CLIMB),
                ("scripts/spawner.lua", spawner),
                (
                    "prefabs/lift.atl",
                    "//! atlas prefab 1\n{ entities: [ { id: \"ent_lift01\", transform: {}, Climb: { speed: 4.0, trail: \"p\" } } ] }\n",
                ),
            ],
        );
        let scene = "//! atlas scene 1\n{ entities: [], instances: [ { id: \"ins_lift01\", prefab: \"lift\", overrides: [ { target: \"ent_lift01\", op: \"set\", path: \"Climb.speed\", value: 5.0 }, { target: \"ent_lift01\", op: \"set\", path: \"Climb.trail\", value: \"o\" } ] } ] }\n";
        std::fs::write(game.path().join("scenes/main.atl"), scene).unwrap();
        let mut run = game.run();
        play(&mut run, 3, &[]);
        assert!(run.diagnostic_lines().unwrap().is_empty());
        let world = &run.host().sim().world;
        let mut found: Vec<(f64, String)> = world
            .iter_entities()
            .filter_map(|e| {
                let carried = world.get::<atlas_script::Behaviours>(e)?;
                match (
                    carried.value("Climb", "speed")?,
                    carried.value("Climb", "trail")?,
                ) {
                    (Value::Float(speed), Value::Str(trail)) => Some((speed, trail)),
                    other => panic!("{other:?}"),
                }
            })
            .collect();
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!(found[0].0, 4.0);
        assert!(found[0].1.starts_with("p1"), "{found:?}");
        assert_eq!(found[1], (5.0, "o123".to_owned()));
    }

    #[cfg(feature = "scripts")]
    #[test]
    fn two_languages_with_one_name_refuse_the_project() {
        let other = "[behaviour] void tick(LocalTransform& t) {}";
        let game = game_of(
            &[],
            &[("scripts/Climb.lua", CLIMB), ("scripts/ai/Climb.as", other)],
        );
        let error = crate::project::run_project(game.path(), |_| {}).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-PROJECT-0057", "{error}");
    }

    #[cfg(feature = "saves")]
    #[test]
    fn a_save_gives_each_entity_its_lua_values_back() {
        let game = game_of(&THREE, &[("scripts/Climb.lua", CLIMB)]);
        let mut run = game.run();
        // Before the first tick only what the scene sets is known; then every field.
        for ticks in [0, 2] {
            play(&mut run, ticks, &[]);
            run.save_slot("one").unwrap();
            let saved = run.world_hash().unwrap();
            let trail = field(&run, "ent_first1", "Climb", "trail");
            play(&mut run, 3, &[]);
            let later = run.world_hash().unwrap();
            assert_ne!(saved, later);
            run.load_slot("one").unwrap();
            assert_eq!(run.world_hash().unwrap(), saved);
            assert_eq!(field(&run, "ent_first1", "Climb", "trail"), trail);
            play(&mut run, 3, &[]);
            assert_eq!(run.world_hash().unwrap(), later);
        }
        let lines = run.diagnostic_lines().unwrap();
        let expected = lines.iter().all(|l| l.contains("ATL-PROJECT-0055"));
        assert!(expected, "only that the project has no id: {lines:?}");
    }

    #[cfg(feature = "live-reload")]
    mod reload {
        use super::{field, height, CLIMB};
        use crate::live_tests::{settle, watched, Folder};
        use crate::project::ProjectRun;
        use atlas_reflect::Value;

        const SCENE: &str = "//! atlas scene 1\n{ entities: [ { id: \"ent_first1\", transform: {}, Climb: { speed: 1.0, trail: \"a\" } }, { id: \"ent_other1\", transform: {}, Climb: {} } ] }\n";

        /// A run of two carriers after two ticks, then a third with `text` in the file.
        fn reloaded(text: &str) -> (Folder, ProjectRun, Vec<String>) {
            let folder = Folder::new(SCENE, &[("scripts/Climb.lua", CLIMB.as_bytes())]);
            let mut run = watched(&folder);
            run.step().unwrap();
            run.step().unwrap();
            folder.write("scripts/Climb.lua", text.as_bytes());
            assert_eq!(settle(&mut run, 100), 1);
            run.step().unwrap();
            let lines = run.diagnostic_lines().unwrap();
            (folder, run, lines)
        }

        #[test]
        fn a_lua_reload_keeps_values_by_name() {
            // `extra` is new, `calls` goes, `pace` was `speed`.
            let text = "access = { writes = { 'LocalTransform' } }
export.extra = 7
---@was speed
export.pace = 50.0
export.trail = 'new'
---@behaviour
function tick(e)
    local t = e.LocalTransform.translation
    t.y = t.y + export.pace * 10
end
";
            let (_folder, mut run, lines) = reloaded(text);
            assert_eq!(height(&mut run, "ent_first1"), 2.0 + 10.0);
            assert_eq!(height(&mut run, "ent_other1"), 4.0 + 20.0);
            let value = |name| field(&run, "ent_first1", "Climb", name);
            assert_eq!(value("extra"), Some(Value::Int(7)));
            assert_eq!(value("trail"), Some(Value::Str("a12".to_owned())));
            assert_eq!(value("calls"), None);
            let said = lines.iter().any(|l| l.contains("dropped: calls"));
            assert!(said, "{lines:?}");
        }

        #[test]
        fn a_lua_reload_does_not_turn_a_behaviour_into_a_system() {
            let (_folder, mut run, lines) = reloaded(
                "access = { writes = { 'LocalTransform' } }\nfunction tick(e) e.LocalTransform.translation.y = 100.0 end\n",
            );
            assert_eq!(height(&mut run, "ent_first1"), 3.0, "the old version runs");
            let refused = lines.iter().any(|l| l.contains("ATL-ASSET-0010"));
            assert!(refused, "{lines:?}");
        }
    }
}

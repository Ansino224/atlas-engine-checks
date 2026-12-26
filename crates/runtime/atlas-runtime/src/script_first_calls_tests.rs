//! The calls a first game needs (ATS-22), each made from an `.as` and a Lua script of a project
//! run: what it does, and the same whole state at 1 and 4 threads and in a replay.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]
#![expect(
    clippy::float_cmp,
    reason = "the numbers compared are the same bits or whole"
)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_math::{Quat, Transform, Vec3};
use atlas_platform::{ButtonState, InputState, Key, PlatformEvent};
use atlas_scene::LocalTransform;
use atlas_script::GameValue;
use atlas_ui_runtime::BoundValue;

use crate::anim::Animator;
use crate::project::{run_project, ProjectRun, SceneId};

const RIG: &str = include_str!("../tests/data/rig.gltf");

const HUD: &str = r#"//! atlas ui 1
{
  name: "hud",
  reference: [320, 180],
  elements: [
    { kind: "panel", key: "status", children: [ { kind: "label", key: "score", text: "0" } ] },
    { kind: "button", key: "go", text: "Go" },
    { kind: "label", key: "clock", bind: { value: "course.clock" } },
  ],
}
"#;

/// A temporary project folder with the interface and the rig above, removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(entities: &str, scripts: &[(&str, &str)]) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "atlas-runtime-first-calls-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let scene = format!("//! atlas scene 1\n{{\n  entities: [\n{entities}  ],\n}}\n");
        let mut files = vec![
            (
                "project.atl".to_owned(),
                "//! atlas project 1\n{ name: \"first\", id: \"first-1\", engine_api: \
                 \"0.1..0.2\", trust: \"full\", entry_scene: \"scenes/main.atl\", settings: \
                 \"settings.atl\" }\n",
            ),
            ("settings.atl".to_owned(), "//! atlas settings 1\n{}\n"),
            ("scenes/main.atl".to_owned(), scene.as_str()),
            ("ui/hud.atl".to_owned(), HUD),
            ("models/rig.gltf".to_owned(), RIG),
        ];
        files.extend(scripts.iter().map(|(f, t)| (format!("scripts/{f}"), *t)));
        for (file, text) in files {
            let path = dir.join(file);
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

fn at(id: &str, x: f64) -> String {
    format!("    {{ id: \"{id}\", transform: {{ position: [{x:?}, 0.0, 0.0] }} }},\n")
}

const SCREEN: &str =
    "    { id: \"ent_screen\", UiScreen: { document: \"ui/hud.atl\", visible: true } },\n";

/// The same tick in both languages: a tick of the entities with a `LocalTransform` (`t`).
fn both(as_body: &str, lua_body: &str) -> [(&'static str, String); 2] {
    [
        (
            "game.as",
            format!(
                "int seen = 0;\nvoid tick(LocalTransform& t) {{\n    seen += 1;\n{as_body}\n}}\n"
            ),
        ),
        (
            "game.lua",
            format!(
                "access = {{ writes = {{ \"LocalTransform\" }} }}\nseen = 0\nfunction tick(e)\n    \
                 local t = e.LocalTransform\n    seen = seen + 1\n{lua_body}\nend\n"
            ),
        ),
    ]
}

fn start(folder: &Folder, threads: usize) -> ProjectRun {
    run_project(folder.path(), |p| {
        p.threads(threads);
    })
    .unwrap()
}

/// Steps `ticks` ticks with `key` down in the tick `at` of the process only.
fn play_key(run: &mut ProjectRun, ticks: u64, key: Key, at: u64) {
    let mut raw = InputState::default();
    for _ in 0..ticks {
        raw.begin_frame();
        let tick = run.ticks();
        for (when, state) in [(at, ButtonState::Pressed), (at + 1, ButtonState::Released)] {
            if tick == when {
                raw.apply(&PlatformEvent::Key {
                    key,
                    state,
                    repeat: false,
                });
            }
        }
        run.feed(&raw);
        run.step().unwrap();
    }
}

fn play(run: &mut ProjectRun, ticks: u64) {
    play_key(run, ticks, Key::Space, u64::MAX - 1);
}

/// Plays the same `ticks` at 1 and 4 threads and in a replay at 4 of the first: every one ends
/// in the same state and says nothing. Gives the first run.
fn the_same_everywhere(folder: &Folder, ticks: u64, key: Key, at: u64) -> ProjectRun {
    let mut one = start(folder, 1);
    one.record();
    play_key(&mut one, ticks, key, at);
    assert_eq!(lines(&mut one), "");
    let hash = one.state_hash().unwrap();
    let mut four = start(folder, 4);
    play_key(&mut four, ticks, key, at);
    assert_eq!(four.state_hash().unwrap(), hash, "4 threads");
    let recording = one.take_recording().unwrap();
    let mut replayed = start(folder, 4);
    replayed.replay(&recording).unwrap();
    play(&mut replayed, ticks);
    assert_eq!(replayed.state_hash().unwrap(), hash, "the replay");
    assert_eq!(replayed.ticks(), one.ticks());
    one
}

fn lines(run: &mut ProjectRun) -> String {
    run.diagnostic_lines().unwrap().join("\n")
}

fn value(run: &ProjectRun, name: &str) -> f64 {
    run.game_state()
        .and_then(|s| s.value(name))
        .map_or(f64::NAN, GameValue::number)
}

fn flag(run: &ProjectRun, name: &str) -> bool {
    run.game_state().and_then(|s| s.value(name)) == Some(GameValue::Bool(true))
}

fn place(run: &mut ProjectRun, id: &str) -> Transform {
    let mut found = None;
    let world = &mut run.host.sim_mut().world;
    world
        .for_each::<(&SceneId, &LocalTransform)>(|_, (scene_id, local)| {
            if scene_id.0 == id {
                found = Some(local.0);
            }
        })
        .unwrap();
    found.unwrap()
}

fn shown(run: &ProjectRun, path: &[&str]) -> Option<String> {
    match run.ui_state().unwrap().value("hud", path) {
        Some(BoundValue::Text(text)) => Some(text.clone()),
        _ => None,
    }
}

#[test]
fn a_move_vector_is_read_by_axis() {
    let scripts = both(
        "    t.translation.x += action_vector(\"move\", 0);
    t.translation.z -= action_vector(\"move\", 1);
    t.translation.y += action_vector(\"no_such_vector\", 0);",
        "    t.translation.x = t.translation.x + action_vector(\"move\", 0)
    t.translation.z = t.translation.z - action_vector(\"move\", 1)
    t.translation.y = t.translation.y + action_vector(\"no_such_vector\", 0)",
    );
    for (file, script) in &scripts {
        let folder = Folder::new(&at("ent_walker", 0.0), &[(file, script)]);
        let mut run = the_same_everywhere(&folder, 10, Key::Char('W'), 4);
        let to = place(&mut run, "ent_walker").translation;
        assert_eq!(to, Vec3::new(0.0, 0.0, -1.0), "{file}: one tick forward");
        let mut run = start(&folder, 1);
        play_key(&mut run, 10, Key::Char('D'), 4);
        let to = place(&mut run, "ent_walker").translation;
        assert_eq!(to, Vec3::new(1.0, 0.0, 0.0), "{file}: one tick right");
    }
    let wrong = both(
        "    t.translation.x += action_vector(\"move\", 2);",
        "    t.translation.x = t.translation.x + action_vector(\"move\", 2)",
    );
    for (file, script) in &wrong {
        let folder = Folder::new(&at("ent_walker", 0.0), &[(file, script)]);
        let mut run = start(&folder, 1);
        play(&mut run, 1);
        assert!(lines(&mut run).contains("ATL-SCR-0014"), "{file}");
    }
}

#[test]
fn random_does_not_depend_on_who_ran_first() {
    // The numbers of the one at x = 1, with the other drawing first, five times or not at all.
    let drawn = |file: &str, script: &str, first: &str, second: &str| {
        let folder = Folder::new(&(at(first, 0.0) + &at(second, 0.0)), &[(file, script)]);
        let mut run = the_same_everywhere(&folder, 3, Key::Space, 99);
        let ys = [first, second].map(|id| place(&mut run, id).translation.y);
        assert_ne!(ys[0], ys[1], "{file}: two entities, two numbers");
        ys
    };
    let as_of = |extra: &str| {
        both(
            &format!("    {extra}\n    t.translation.y = random_real();"),
            "",
        )[0]
        .1
        .clone()
    };
    let lua_of = |extra: &str| {
        both(
            "",
            &format!("    {extra}\n    t.translation.y = random_real()"),
        )[1]
        .1
        .clone()
    };
    // Only the first entity of a tick draws more, for itself.
    let plain = drawn("game.as", &as_of(""), "ent_first", "ent_second");
    let busy = drawn(
        "game.as",
        &as_of("if (seen % 2 == 1) { for (int i = 0; i < 5; i++) { random_real(); } }"),
        "ent_first",
        "ent_second",
    );
    assert_ne!(plain[0], busy[0], "the sixth number of the call");
    assert_eq!(plain[1], busy[1], "the other's draws do not move it");
    let lua = drawn("game.lua", &lua_of(""), "ent_first", "ent_second");
    let lua_busy = drawn(
        "game.lua",
        &lua_of("if seen % 2 == 1 then for i = 1, 5 do random_real() end end"),
        "ent_first",
        "ent_second",
    );
    assert_ne!(lua[0], lua_busy[0]);
    assert_eq!(lua[1], lua_busy[1]);
    assert!(plain.iter().chain(&lua).all(|n| (0.0..1.0).contains(n)));
}

#[test]
fn two_handlers_do_not_draw_the_same_number() {
    let body = |axis: &str| {
        both(
            &format!("    t.translation.{axis} = random_real();"),
            &format!("    t.translation.{axis} = random_real()"),
        )
    };
    let ([(_, x), _], [(_, y), _], [_, (_, z)]) = (body("x"), body("y"), body("z"));
    let scripts = [("a.as", x.as_str()), ("b.as", y.as_str()), ("c.lua", &z)];
    let folder = Folder::new(&at("ent_walker", 0.0), &scripts);
    let mut run = the_same_everywhere(&folder, 4, Key::Space, 99);
    let [x, y, z] = place(&mut run, "ent_walker").translation.to_array();
    assert!(x != y && y != z && x != z, "{x} {y} {z}");
    // The next step draws others, and so does another seed.
    play(&mut run, 1);
    assert_ne!(place(&mut run, "ent_walker").translation.x, x);
    let mut other = run_project(folder.path(), |p| {
        p.run_at(Some(7), None);
    })
    .unwrap();
    play(&mut other, 4);
    assert_ne!(place(&mut other, "ent_walker").translation.x, x);
}

#[test]
fn a_random_place_is_inside_its_circle() {
    let scripts = both(
        "    random_in_circle(4);
    t.translation.x = random_point(0);
    t.translation.y = random_point(1);
    t.translation.z = random_point(2);",
        "    random_in_circle(4)
    t.translation.x = random_point(0)
    t.translation.y = random_point(1)
    t.translation.z = random_point(2)",
    );
    for (file, script) in &scripts {
        let folder = Folder::new(&at("ent_walker", 0.0), &[(file, script)]);
        let mut run = the_same_everywhere(&folder, 3, Key::Space, 99);
        let (mut far, mut sides, mut inner) = (0.0_f64, [0; 4], 0);
        for _ in 0..2000 {
            play(&mut run, 1);
            let to = place(&mut run, "ent_walker").translation;
            assert_eq!(to.y, 0.0, "{file}: on the ground");
            far = far.max(to.length());
            sides[usize::from(to.x > 0.0) + 2 * usize::from(to.z > 0.0)] += 1;
            inner += usize::from(to.length() < 2.0);
        }
        assert!(far <= 4.0 && far > 3.5, "{file}: {far}");
        // Every part is as likely as its area: each of these is a quarter of the circle, and 100
        // is five times the spread of 2000 fair draws.
        for count in sides.into_iter().chain([inner]) {
            assert!(
                usize::abs_diff(count, 500) < 100,
                "{file}: {sides:?} {inner}"
            );
        }
    }
    for (file, script) in &both(
        "    t.translation.x = random_point(0);",
        "    t.translation.x = random_point(0)",
    ) {
        let folder = Folder::new(&at("ent_walker", 0.0), &[(file, script)]);
        let mut run = start(&folder, 1);
        play(&mut run, 1);
        assert!(lines(&mut run).contains("random_point"), "{file}");
    }
}

#[test]
fn a_script_turns_and_faces_its_entity() {
    let scripts = both(
        "    if (seen <= 3) { entity_rotate_y(0.5); } else { entity_face(1, 5, 0, 0.25); }",
        "    if seen <= 3 then entity_rotate_y(0.5) else entity_face(1, 5, 0, 0.25) end",
    );
    for (file, script) in &scripts {
        let folder = Folder::new(&at("ent_walker", 0.0), &[(file, script)]);
        let mut run = the_same_everywhere(&folder, 3, Key::Space, 99);
        let turned = place(&mut run, "ent_walker").rotation;
        let wanted = Quat::from_rotation_y(1.5);
        assert!(turned.dot(wanted).abs() > 1.0 - 1e-12, "{file}: {turned:?}");
        // To the right (x) is a turn of -pi/2: 3.07 rad away at 0.25 a tick is 13 ticks.
        play(&mut run, 12);
        let near = place(&mut run, "ent_walker").rotation * Vec3::NEG_Z;
        assert!(near.x < 0.999, "{file}: not there yet, {near:?}");
        play(&mut run, 1);
        let there = place(&mut run, "ent_walker").rotation * Vec3::NEG_Z;
        assert!((there - Vec3::X).length() < 1e-9, "{file}: {there:?}");
        assert_eq!(lines(&mut run), "", "{file}");
    }
}

#[test]
fn a_child_faces_a_place_of_the_world() {
    let scripts = both(
        "    entity_face(1, 0, 0, 7);\n    if (seen == 1) { entity_face(0, 1, 0, 7); }",
        "    entity_face(1, 0, 0, 7)\n    if seen == 1 then entity_face(0, 1, 0, 7) end",
    );
    let turn = Quat::from_rotation_y(0.7);
    let scene = format!(
        "    {{ id: \"ent_parent\", transform: {{ position: [3.0, 0.0, 0.0], rotation: [{:?}, \
         {:?}, {:?}, {:?}] }} }},\n    {{ id: \
         \"ent_walker\", transform: {{ position: [0.0, 0.0, 1.0] }} }},\n  ],\n  relations: [\n    {{ kind: \"parent\", from: \"ent_walker\", to: \"ent_parent\" }},\n",
        turn.x, turn.y, turn.z, turn.w
    );
    for (file, script) in &scripts {
        // The parent turns too, before the child of every tick.
        let folder = Folder::new(&scene, &[(file, script)]);
        let mut run = start(&folder, 1);
        play(&mut run, 3);
        let parent = place(&mut run, "ent_parent").rotation;
        let child = place(&mut run, "ent_walker").rotation;
        let way = parent * child * Vec3::NEG_Z;
        assert!((way - Vec3::X).length() < 1e-9, "{file}: {way:?}");
        assert_eq!(lines(&mut run), "", "{file}");
    }
}

/// An animated entity, with its clip or graph.
fn dancer(rest: &str) -> String {
    format!(
        "    {{ id: \"ent_dancer\", transform: {{ position: [0.0, 0.0, 0.0] }}, Mesh: {{ path: \
         \"models/rig.gltf\", texture: \"\", color: [] }}, Animator: {{ skeleton: \
         \"models/rig.gltf\", clip: \"Walk\", speed: 1.0, time: 0.5, playing: false, looping: \
         false, {rest}pose_hash: 0 }} }},\n"
    )
}

#[test]
fn a_script_plays_a_clip_from_its_start() {
    let scripts = both(
        "    if (seen == 4) { entity_play(\"Wave\"); }",
        "    if seen == 4 then entity_play(\"Wave\") end",
    );
    for (file, script) in &scripts {
        let folder = Folder::new(&dancer(""), &[(file, script)]);
        let mut run = the_same_everywhere(&folder, 6, Key::Space, 99);
        let mut found = None;
        let world = &mut run.host.sim_mut().world;
        world
            .for_each::<(&Animator,)>(|_, (a,)| found = Some(a.clone()))
            .unwrap();
        let animator = found.unwrap();
        assert_eq!(animator.clip, "Wave", "{file}");
        assert!(animator.playing, "{file}");
        assert!(
            animator.time > 0.0 && animator.time < 0.1,
            "{file}: from the start, {}",
            animator.time
        );
        // An entity without an Animator says so.
        let folder = Folder::new(&at("ent_walker", 0.0), &[(file, script)]);
        let mut run = start(&folder, 1);
        play(&mut run, 5);
        let said = lines(&mut run);
        assert!(
            said.contains("entity_play") && said.contains("Animator"),
            "{file}: {said}"
        );
    }
}

#[test]
fn a_label_shows_the_text_of_the_step() {
    let scripts = both(
        "    if (seen >= 3) {
        bool a = ui_set_text(\"score\", \"score \" + formatInt(seen));
        bool b = ui_set_text(\"go\", \"Again\");
        bool c = ui_set_text(\"clock\", \"bound\") || ui_set_text(\"nothing\", \"x\");
        value_set_bool(\"known\", a && b && !c);
    }",
        "    if seen >= 3 then
        local a = ui_set_text(\"score\", \"score \" .. seen)
        local b = ui_set_text(\"go\", \"Again\")
        local c = ui_set_text(\"clock\", \"bound\") or ui_set_text(\"nothing\", \"x\")
        value_set_bool(\"known\", a and b and not c)
    end",
    );
    for (file, script) in &scripts {
        let folder = Folder::new(&(at("ent_walker", 0.0) + SCREEN), &[(file, script)]);
        let mut run = start(&folder, 1);
        play(&mut run, 2);
        assert_eq!(shown(&run, &["status", "score"]), None, "{file}");
        for tick in 3..6 {
            play(&mut run, 1);
            assert_eq!(
                shown(&run, &["status", "score"]),
                Some(format!("score {tick}")),
                "{file}: the text of this step"
            );
        }
        assert_eq!(shown(&run, &["go"]).as_deref(), Some("Again"), "{file}");
        assert!(flag(&run, "known"), "{file}");
        // A load brings the text of its moment back.
        run.save_slot("here").unwrap();
        play(&mut run, 4);
        run.load_slot("here").unwrap();
        let mut recorded = the_same_everywhere(&folder, 5, Key::Space, 99);
        assert_eq!(run.world_hash().unwrap(), recorded.world_hash().unwrap());
        play(&mut run, 1);
        let text = shown(&run, &["status", "score"]);
        assert_eq!(text.as_deref(), Some("score 6"), "{file}");
    }
}

#[test]
fn a_restart_is_in_the_replay() {
    let scripts = both(
        "    t.translation.x += 1;
    value_set_number(\"count\", seen);
    ui_set_text(\"score\", \"score \" + formatInt(seen));
    if (action_pressed(\"jump\")) {
        value_set_bool(\"taken\", restart_game());
        save_slot(\"end\");
    }",
        "    t.translation.x = t.translation.x + 1
    value_set_number(\"count\", seen)
    ui_set_text(\"score\", \"score \" .. seen)
    if action_pressed(\"jump\") then
        value_set_bool(\"taken\", restart_game())
        save_slot(\"end\")
    end",
    );
    for (file, script) in &scripts {
        let folder = Folder::new(&(at("ent_walker", 2.0) + SCREEN), &[(file, script)]);
        let mut run = start(&folder, 1);
        play_key(&mut run, 8, Key::Space, 7);
        assert_eq!(place(&mut run, "ent_walker").translation.x, 2.0, "{file}");
        assert_eq!(run.host().sim().tick(), 0, "{file}: the clock of the game");
        assert_eq!(run.ticks(), 8, "{file}: the clock of the process goes on");
        assert!(value(&run, "count").is_nan(), "{file}: no value yet");
        assert_eq!(shown(&run, &["status", "score"]), None, "{file}");
        assert!(!run.run_from_save(), "{file}");
        play(&mut run, 3);
        assert_eq!(place(&mut run, "ent_walker").translation.x, 5.0, "{file}");
        assert_eq!(value(&run, "count"), 3.0, "{file}: the scripts start again");
        // It is the start of the run, bit for bit.
        let mut fresh = start(&folder, 1);
        play(&mut fresh, 3);
        assert_eq!(run.state_hash().unwrap(), fresh.state_hash().unwrap());
        // The save of the tick that asked holds the game as it was.
        run.load_slot("end").unwrap();
        assert_eq!(place(&mut run, "ent_walker").translation.x, 10.0, "{file}");
        assert!(flag(&run, "taken"), "{file}");
        the_same_everywhere(&folder, 11, Key::Space, 7);
    }
}

#[test]
fn a_run_restarted_after_a_load_began_from_no_save() {
    let script = &both(
        "    t.translation.x += 1;
    if (seen == 2) { save_slot(\"here\"); }
    if (seen == 4 && !run_from_save()) { load_slot(\"here\"); }
    if (seen == 6) { restart_game(); }",
        "",
    )[0]
    .1;
    let folder = Folder::new(&at("ent_walker", 0.0), &[("game.as", script)]);
    let mut run = start(&folder, 1);
    play(&mut run, 5);
    assert!(run.run_from_save());
    // Ticks 1 to 4, the load at 2, then 3 to 6.
    play(&mut run, 3);
    assert!(!run.run_from_save());
    assert_eq!(place(&mut run, "ent_walker").translation.x, 0.0);
}

/// A script that restarts at its third tick and keeps what it was told.
const RESTARTS: &str = "    t.translation.x += 1;
    if (seen == 1) { value_set_number(\"coins\", value_number(\"coins\") + 1); }
    if (seen == 3) { value_set_bool(\"taken\", restart_game()); }";

#[test]
fn a_restart_gives_the_declared_values_their_start() {
    let script = &both(RESTARTS, "")[0].1;
    let folder = Folder::new(&at("ent_walker", 0.0), &[("game.as", script)]);
    std::fs::write(
        folder.path().join("saves.atl"),
        "//! atlas save_kinds 1\n{ values: [ { name: \"coins\", start: 5.0 } ], kinds: [ { name: \
         \"end\", load: \"restart\", values: [ \"coins\" ] } ] }\n",
    )
    .unwrap();
    let mut run = start(&folder, 1);
    play(&mut run, 2);
    assert_eq!(value(&run, "coins"), 6.0);
    play(&mut run, 1);
    assert_eq!(value(&run, "coins"), 5.0, "as at the start, not 6");
    play(&mut run, 2);
    assert_eq!(value(&run, "coins"), 6.0);
    assert_eq!(place(&mut run, "ent_walker").translation.x, 2.0);
}

/// A value whose type is not of an engine crate, as a resource of the project's own code is.
const FOREIGN: proptest::test_runner::RngAlgorithm = proptest::test_runner::RngAlgorithm::ChaCha;

#[test]
fn a_run_whose_start_cannot_be_kept_says_so_and_goes_on() {
    let script = &both(RESTARTS, "")[0].1;
    let folder = Folder::new(&at("ent_walker", 0.0), &[("game.as", script)]);
    let mut run = start(&folder, 1);
    run.host.sim_mut().resources.insert(FOREIGN);
    crate::restart::keep_start(run.host.sim_mut());
    let said = lines(&mut run);
    assert!(
        said.contains("warning") && said.contains("ATL-SAVE-0011"),
        "{said}"
    );
    // Without a start the call answers `false`, and the game goes on.
    let sim = run.host.sim_mut();
    let service = sim.resources.get_mut::<crate::saves::SaveService>();
    service.unwrap().start = crate::restart::Start::default();
    play(&mut run, 4);
    let taken = run.game_state().and_then(|s| s.value("taken"));
    assert_eq!(taken, Some(GameValue::Bool(false)));
    assert_eq!(place(&mut run, "ent_walker").translation.x, 4.0);
    // A project whose scripts never name it keeps no copy, so it has nothing to say.
    let quiet = Folder::new(&at("ent_walker", 0.0), &[]);
    let mut run = start(&quiet, 1);
    run.host.sim_mut().resources.insert(FOREIGN);
    crate::restart::keep_start(run.host.sim_mut());
    assert_eq!(lines(&mut run), "");
    assert!(crate::restart::restart(run.host.sim_mut()).is_err());
}

const FLOOR: &str = "    { id: \"ent_floor\", transform: { position: [0.0, -0.5, 0.0] }, \
     RigidBody: { kind: \"static\", ccd: false }, Collider: { shape: \"box\", half_extents: { x: \
     50.0, y: 0.5, z: 50.0 }, radius: 0.0, half_height: 0.0, boxes: [], friction: 0.5, \
     restitution: 0.0, density: 1000.0 } },\n";

/// A character on the floor, turned by `turn` about the vertical.
fn walker(turn: f64) -> String {
    let q = Quat::from_rotation_y(turn);
    format!(
        "{FLOOR}    {{ id: \"ent_walker\", transform: {{ position: [0.0, 0.92, 0.0], rotation: \
         [{:?}, {:?}, {:?}, {:?}] }}, CharacterController: {{ radius: 0.3, half_height: 0.6, \
         skin: 0.02, max_step: 0.35, max_slope: 45.0, snap: 0.3, speed: 9.0, jump_speed: 5.0, \
         gravity: 9.81, up: {{ x: 0.0, y: 1.0, z: 0.0 }} }} }},\n",
        q.x, q.y, q.z, q.w
    )
}

/// The same tick of the character alone.
fn of_character(as_body: &str, lua_body: &str) -> [(&'static str, String); 2] {
    let scripts = both(as_body, lua_body);
    scripts.map(|(file, text)| {
        let text = text
            .replace(
                "LocalTransform& t",
                "const CharacterController& c, LocalTransform& t",
            )
            .replace(
                "access = {",
                "access = { reads = { \"CharacterController\" },",
            );
        (file, text)
    })
}

#[test]
fn a_script_walks_a_character() {
    let quarter = std::f64::consts::FRAC_PI_2;
    for (turn, body) in [(quarter, "2.0, 1.0"), (0.4, "-1.0, 3.0, -2.0")] {
        let line = format!("    character_walk({body})");
        for (file, script) in &of_character(&format!("{line};"), &line) {
            let folder = Folder::new(&walker(turn), &[(file, script)]);
            // The key of the input map walks no character a script walks.
            let mut run = the_same_everywhere(&folder, 60, Key::Char('W'), 30);
            let to = place(&mut run, "ent_walker").translation;
            // Turned a quarter to the left: right is -z, forward is -x. In the world: as it is.
            assert!(
                (to - Vec3::new(-1.0, 0.92, -2.0)).length() < 0.05,
                "{file}: {to:?}"
            );
        }
    }
}

#[test]
fn a_script_jumps_a_character_to_a_height() {
    let scripts = of_character(
        "    if (seen == 10) { character_jump(1.5); }
    value_set_bool(\"down\", character_grounded());",
        "    if seen == 10 then character_jump(1.5) end
    value_set_bool(\"down\", character_grounded())",
    );
    for (file, script) in &scripts {
        let folder = Folder::new(&walker(0.0), &[(file, script)]);
        let mut run = the_same_everywhere(&folder, 9, Key::Char('W'), 99);
        assert!(flag(&run, "down"), "{file}");
        play(&mut run, 20);
        assert!(!flag(&run, "down"), "{file}: in the air");
        let mut top = 0.0_f64;
        for _ in 0..90 {
            play(&mut run, 1);
            top = top.max(place(&mut run, "ent_walker").translation.y - 0.92);
        }
        assert!((top - 1.5).abs() < 0.06, "{file}: {top}");
        let down = place(&mut run, "ent_walker").translation.y - 0.92;
        assert!(down.abs() < 0.02, "{file}: {down}");
        assert!(flag(&run, "down"), "{file}");
        assert_eq!(lines(&mut run), "", "{file}");
    }
}

#[test]
fn a_negative_turn_or_radius_is_refused_and_none_is_not() {
    for (call, refused) in [
        ("entity_face(1.0, 0.0, 0.0, -0.5)", true),
        ("entity_face(1.0, 0.0, 0.0, 0.0)", false),
        ("random_in_circle(-0.5)", true),
        ("random_in_circle(0.0)", false),
    ] {
        for (file, script) in &both(&format!("    {call};"), &format!("    {call}")) {
            let folder = Folder::new(&at("ent_walker", 0.0), &[(file, script)]);
            let mut run = start(&folder, 1);
            play(&mut run, 1);
            let said = lines(&mut run);
            assert_eq!(
                said.contains("ATL-SCR-0014"),
                refused,
                "{file} {call}: {said}"
            );
            assert_eq!(said.is_empty(), !refused, "{file} {call}: {said}");
        }
    }
}

#[test]
fn only_a_character_walks_and_jumps() {
    for call in [
        "character_walk(1.0, 0.0)",
        "character_jump(1.0)",
        "character_grounded()",
    ] {
        for (file, script) in &both(&format!("    {call};"), &format!("    {call}")) {
            let folder = Folder::new(&at("ent_walker", 0.0), &[(file, script)]);
            let mut run = start(&folder, 1);
            play(&mut run, 1);
            let said = lines(&mut run);
            assert!(said.contains("ATL-SCR-0015"), "{file} {call}: {said}");
            assert!(said.contains("CharacterController"), "{file} {call}");
        }
    }
    for body in ["character_jump(-1.0)", "character_walk(0.0 / zero, 0.0)"] {
        let text = format!("    double zero = 0;\n    {body};");
        let script = &of_character(&text, "")[0].1;
        let folder = Folder::new(&walker(0.0), &[("game.as", script)]);
        let mut run = start(&folder, 1);
        play(&mut run, 1);
        let said = lines(&mut run);
        assert!(said.contains("ATL-SCR-0014"), "{body}: {said}");
    }
}

#[test]
fn a_paused_game_walks_nobody() {
    let script = &of_character(
        "    if (seen == 1) { pause_game(true); }\n}\nvoid tick_paused(LocalTransform& t) {\n    \
         character_walk(1.0, 0.0);",
        "",
    )[0]
    .1;
    let folder = Folder::new(&walker(0.0), &[("game.as", script)]);
    let mut run = start(&folder, 1);
    play(&mut run, 1);
    assert_eq!(lines(&mut run), "");
    play(&mut run, 1);
    let said = lines(&mut run);
    assert!(
        said.contains("ATL-SCR-0015") && said.contains("paused"),
        "{said}"
    );
}

#[test]
fn a_script_that_only_jumps_leaves_the_walk_to_the_input() {
    let script = &of_character("    if (seen == 5) { character_jump(1.0); }", "")[0].1;
    let folder = Folder::new(&walker(0.0), &[("game.as", script)]);
    let mut run = start(&folder, 1);
    play_key(&mut run, 20, Key::Char('W'), 10);
    let to = place(&mut run, "ent_walker").translation;
    // One tick of the character's own 9 m/s forward.
    assert!((to.z + 9.0 / 60.0).abs() < 1e-3, "{to:?}");
    assert!(to.y > 1.5, "{to:?}");
}

#[test]
fn a_character_a_script_walks_does_not_hear_the_jump_of_the_input() {
    for (walks, jumps) in [("", true), ("    character_walk(0.0, 0.0);", false)] {
        let script = &of_character(walks, "")[0].1;
        let folder = Folder::new(&walker(0.0), &[("game.as", script)]);
        let mut run = start(&folder, 1);
        play_key(&mut run, 20, Key::Space, 10);
        let height = place(&mut run, "ent_walker").translation.y;
        assert_eq!(height > 1.2, jumps, "{walks}: {height}");
    }
}

//! A game that goes from one scene to another (APP-1): the new scene is one that just started, the
//! old one leaves nothing, a scene that does not load changes nothing, and a replay changes at the
//! same tick, whatever the time the load took.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]
#![expect(
    clippy::float_cmp,
    reason = "exact by construction: whole steps and copies"
)]

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use atlas_platform::{ButtonState, InputState, Key, PlatformEvent};
use atlas_scene::LocalTransform;
use atlas_script::GameValue;
use atlas_sim::System;

use crate::live_tests::{hud, png, settle, watched, Folder, NODES};
use crate::project::{run_project, Project, ProjectRun};

/// No machine takes this long to load a small scene.
const HANG: Duration = Duration::from_mins(5);

/// A menu: a screen, a picture and a sound that loops.
const MENU: &str = "//! atlas scene 1
{ entities: [
  { id: \"ent_menubody\", transform: { position: [0.0, 0.0, 0.0] }, Go: { scene: 1, after: 3 },
    Mesh: { path: \"assets/nodes.gltf\", texture: \"assets/paint.png\", color: [] } },
  { id: \"ent_menumusic\", transform: {}, AudioSource: { sound: \"sounds/beep.wav\", looping: true } },
  { id: \"ent_menuhud\", UiScreen: { document: \"ui/menu.atl\", visible: true } },
] }
";

/// A level: a floor, a ball that falls on it, and a spawner.
const LEVEL: &str = "//! atlas scene 1
{ entities: [
  { id: \"ent_floor\", transform: { position: [0.0, -0.5, 0.0] },
    RigidBody: { kind: \"static\", ccd: false },
    Collider: { shape: \"box\", half_extents: { x: 20.0, y: 0.5, z: 20.0 } } },
  { id: \"ent_falls\", transform: { position: [0.0, 3.0, 0.0] }, Go: { scene: 2, after: 5 },
    RigidBody: { kind: \"dynamic\", ccd: false },
    Collider: { shape: \"box\", half_extents: { x: 0.2, y: 0.2, z: 0.2 } },
    Look: { r: 0.2, g: 0.4, b: 0.6, sx: 0.4, sy: 0.4, sz: 0.4 } },
] }
";

/// The next level: another floor, and the way back to the menu.
const NEXT: &str = "//! atlas scene 1
{ entities: [
  { id: \"ent_floor\", transform: { position: [0.0, -1.5, 0.0] }, Go: { scene: 0, after: 4 },
    RigidBody: { kind: \"static\", ccd: false },
    Collider: { shape: \"box\", half_extents: { x: 5.0, y: 0.5, z: 5.0 } },
    Light: {} },
] }
";

const THING: &str = "//! atlas prefab 1
{ entities: [
  { id: \"ent_thing\", transform: {},
    RigidBody: { kind: \"dynamic\", ccd: false },
    Collider: { shape: \"box\", half_extents: { x: 0.1, y: 0.1, z: 0.1 } },
    Look: { r: 0.9, g: 0.1, b: 0.1, sx: 0.2, sy: 0.2, sz: 0.2 } },
] }
";

/// Goes on to another scene after some ticks, and makes a thing, a sound and a value on the way.
const GO: &str = "[export] int scene = 0;
[export] int after = 3;
int n = 0;
[behaviour]
void tick(LocalTransform& t) {
    n++;
    t.translation.x += 0.25;
    value_set_number(\"steps\", n);
    if (n == 2) {
        spawn(\"thing\", 1.0, 2.0, 0.0);
        sound_play(\"sounds/beep.wav\");
    }
    if (n == after) {
        if (scene == 0) { change_scene(\"scenes/main.atl\"); }
        if (scene == 1) { change_scene(\"scenes/level.atl\"); }
        if (scene == 2) { change_scene(\"scenes/next.atl\"); }
    }
}
";

pub(crate) const MAIN: &str = "scenes/main.atl";
pub(crate) const LEVEL_FILE: &str = "scenes/level.atl";
pub(crate) const NEXT_FILE: &str = "scenes/next.atl";

/// The game of the three scenes, `first` being its entry scene.
pub(crate) fn game_from(first: &str) -> Folder {
    let menu = String::from_utf8(hud("x {}")).unwrap();
    let menu = menu.replace("name: \"hud\"", "name: \"menu\"");
    let menu = menu.replace("ent_body1", "ent_menubody");
    let beep = crate::audio_tests::beep();
    let folder = Folder::new(
        MENU,
        &[
            (LEVEL_FILE, LEVEL.as_bytes()),
            (NEXT_FILE, NEXT.as_bytes()),
            ("prefabs/thing.atl", THING.as_bytes()),
            ("scripts/Go.as", GO.as_bytes()),
            ("ui/menu.atl", menu.as_bytes()),
            ("assets/nodes.gltf", NODES),
            ("assets/paint.png", &png([255, 0, 0, 255])),
            ("sounds/beep.wav", &beep),
        ],
    );
    let manifest = std::fs::read_to_string(folder.path().join("project.atl")).unwrap();
    folder.write("project.atl", manifest.replace(MAIN, first).as_bytes());
    folder
}

pub(crate) fn game() -> Folder {
    game_from(MAIN)
}

/// A game of `main` and of `other` as `scenes/other.atl`, with these files.
pub(crate) fn two(main: &str, other: &str, files: &[(&str, &str)]) -> Folder {
    let mut all: Vec<(&str, &[u8])> = vec![("scenes/other.atl", other.as_bytes())];
    all.extend(files.iter().map(|(path, text)| (*path, text.as_bytes())));
    Folder::new(main, &all)
}

/// A scene of one entity called `id`.
pub(crate) fn one(id: &str) -> String {
    format!("//! atlas scene 1\n{{ entities: [ {{ id: \"{id}\", transform: {{}} }} ] }}\n")
}

pub(crate) fn start(folder: &Folder, threads: usize) -> ProjectRun {
    run_project(folder.path(), |p| {
        p.threads(threads);
    })
    .unwrap()
}

pub(crate) fn steps(run: &mut ProjectRun, n: usize) {
    for _ in 0..n {
        run.step().unwrap();
    }
}

fn lines(run: &mut ProjectRun) -> Vec<String> {
    run.diagnostic_lines().unwrap()
}

/// The lines with a code: what a run without a fault does not say.
pub(crate) fn faults(run: &mut ProjectRun) -> Vec<String> {
    let mut all = lines(run);
    all.retain(|line| line.contains("ATL-"));
    all
}

pub(crate) fn names(run: &mut ProjectRun) -> Vec<String> {
    let mut all: Vec<_> = run.places().unwrap().into_iter().map(|p| p.0).collect();
    all.sort();
    all
}

/// Steps until the run plays `scene`, and gives the tick that was the first of it.
pub(crate) fn until(run: &mut ProjectRun, scene: &str) -> u64 {
    let begun = Instant::now();
    while run.scene() != scene {
        assert!(begun.elapsed() < HANG, "`{scene}` never came");
        run.step().unwrap();
        std::thread::yield_now();
    }
    run.ticks() - 1
}

/// Holds every load of `run` on its worker until the flag is up.
pub(crate) fn held(run: &mut ProjectRun) -> Arc<AtomicBool> {
    let go = Arc::new(AtomicBool::new(false));
    let gate = Arc::clone(&go);
    run.scenes.gate = Some(Arc::new(move || {
        let begun = Instant::now();
        while !gate.load(Ordering::Acquire) {
            assert!(begun.elapsed() < HANG, "nobody let the load go");
            std::thread::yield_now();
        }
    }));
    go
}

#[test]
fn the_new_scene_has_the_hash_of_a_fresh_start() {
    for threads in [1, 2, 4, 8] {
        let folder = game();
        let mut run = start(&folder, threads);
        for scene in [LEVEL_FILE, NEXT_FILE, MAIN, LEVEL_FILE] {
            until(&mut run, scene);
            let fresh_folder = game_from(scene);
            let mut fresh = start(&fresh_folder, 1);
            for tick in 0..3 {
                if tick > 0 {
                    run.step().unwrap();
                }
                fresh.step().unwrap();
                assert_eq!(
                    run.state_hash().unwrap(),
                    fresh.state_hash().unwrap(),
                    "tick {tick} of {scene} at {threads} threads"
                );
                assert_eq!(run.places().unwrap(), fresh.places().unwrap());
            }
            assert_eq!(run.host().sim().tick(), 3, "the clock of the game");
        }
        assert_eq!(faults(&mut run), Vec::<String>::new());
    }
}

#[test]
fn the_scene_changes_at_the_start_of_the_tick_after_the_one_that_asked() {
    let folder = game();
    let mut run = start(&folder, 1);
    steps(&mut run, 3);
    assert_eq!((run.scene(), run.changing_to()), (MAIN, Some(LEVEL_FILE)));
    assert!(names(&mut run).contains(&"ent_menubody".to_owned()));
    run.step().unwrap();
    assert_eq!((run.scene(), run.changing_to()), (LEVEL_FILE, None));
    assert_eq!(names(&mut run), ["ent_falls", "ent_floor"]);
    assert_eq!((run.ticks(), run.host().sim().tick()), (4, 1));
    let said = lines(&mut run);
    assert!(
        said.iter()
            .any(|l| l.contains("scenes/level.atl") && l.contains("2 entities")),
        "{said:?}"
    );
    assert_eq!(run.report().unwrap().scene, LEVEL_FILE);
}

#[test]
fn a_failed_load_leaves_the_old_scene() {
    let count = "void tick(LocalTransform& t) { t.translation.x += 1.0; }\n";
    let bad = "//! atlas scene 1\n{ entities: [ { id: \"ent_again\", } } }\n";
    let folder = two(&one("ent_stays"), bad, &[("scripts/count.as", count)]);
    let quiet = two(&one("ent_stays"), bad, &[("scripts/count.as", count)]);
    let mut run = start(&folder, 1);
    let mut other = start(&quiet, 1);
    steps(&mut run, 2);
    run.change_scene("scenes/other.atl").unwrap();
    steps(&mut run, 2);
    steps(&mut other, 4);
    assert_eq!((run.scene(), run.changing_to()), (MAIN, None));
    assert_eq!(run.state_hash().unwrap(), other.state_hash().unwrap());
    let said = faults(&mut run);
    assert_eq!(said.len(), 1, "{said:?}");
    for word in ["ATL-PROJECT-0065", "scenes/other.atl", MAIN, "ATL-FORMAT"] {
        assert!(said[0].contains(word), "{word} in {said:?}");
    }
    // It is asked again once the file is right.
    folder.write("scenes/other.atl", one("ent_again").as_bytes());
    run.change_scene("scenes/other.atl").unwrap();
    run.step().unwrap();
    assert_eq!(names(&mut run), ["ent_again"]);
}

/// What the calls answer in each language, and that they change the scene.
#[test]
fn every_language_can_change_the_scene() {
    let angel = "int n = 0;
void tick() {
    n++;
    if (n == 1) { value_set_bool(\"none\", change_scene(\"scenes/none.atl\")); }
    if (n == 2) { value_set_bool(\"out\", change_scene(\"../other.atl\")); }
    if (n == 3) { value_set_bool(\"taken\", change_scene(\"scenes/other.atl\")); }
}
";
    let atlas = "#! atlas script 1
system goes(t: LocalTransform):
    if values.number(\"n\") == 0:
        values.set_flag(\"none\", scene.change(\"scenes/none.atl\"))
    if values.number(\"n\") == 1:
        values.set_flag(\"out\", scene.change(\"../other.atl\"))
    if values.number(\"n\") == 2:
        values.set_flag(\"taken\", scene.change(\"scenes/other.atl\"))
    values.set_number(\"n\", values.number(\"n\") + 1)
";
    let lua = "access = {}
n = 0
function tick()
    n = n + 1
    if n == 1 then value_set_bool(\"none\", change_scene(\"scenes/none.atl\")) end
    if n == 2 then value_set_bool(\"out\", change_scene(\"../other.atl\")) end
    if n == 3 then value_set_bool(\"taken\", change_scene(\"scenes/other.atl\")) end
end
";
    for (file, text) in [
        ("scripts/goes.as", angel),
        ("scripts/goes.ats", atlas),
        ("scripts/goes.lua", lua),
    ] {
        let folder = two(&one("ent_first"), &one("ent_second"), &[(file, text)]);
        let mut run = start(&folder, 1);
        for scene in ["`scenes/none.atl`", "`../other.atl`"] {
            run.step().unwrap();
            let said = faults(&mut run);
            assert_eq!(said.len(), 1, "{file}: {said:?}");
            let words = ["ATL-PROJECT-0064", scene, "pack.include"];
            assert!(
                words.iter().all(|w| said[0].contains(w)),
                "{file}: {said:?}"
            );
        }
        run.step().unwrap();
        let state = run.game_state().unwrap();
        let answers =
            ["none", "out", "taken"].map(|n| state.value(n) == Some(GameValue::Bool(true)));
        assert_eq!(answers, [false, false, true], "{file}");
        assert_eq!(faults(&mut run), Vec::<String>::new(), "{file}");
        assert_eq!(names(&mut run), ["ent_first"], "{file}");
        run.step().unwrap();
        assert_eq!(names(&mut run), ["ent_second"], "{file}");
    }
}

#[test]
fn a_call_that_fails_changes_nothing() {
    let text =
        "int zero = 0;\nvoid tick() { change_scene(\"scenes/other.atl\"); zero = 1 / zero; }\n";
    let folder = two(
        &one("ent_first"),
        &one("ent_second"),
        &[("scripts/goes.as", text)],
    );
    let mut run = start(&folder, 1);
    steps(&mut run, 3);
    assert_eq!((run.scene(), run.changing_to()), (MAIN, None));
}

#[test]
fn the_last_scene_asked_for_wins() {
    let ask = |scene: &str| {
        format!("int n = 0;\nvoid tick() {{ n++; if (n == 2) {{ change_scene(\"{scene}\"); }} }}\n")
    };
    let (first, second) = (ask("scenes/other.atl"), ask("scenes/third.atl"));
    let third = one("ent_third");
    let folder = two(
        &one("ent_first"),
        &one("ent_second"),
        &[
            ("scenes/third.atl", &third),
            ("scripts/a.as", &first),
            ("scripts/b.as", &second),
        ],
    );
    let mut run = start(&folder, 1);
    steps(&mut run, 3);
    assert_eq!(names(&mut run), ["ent_third"]);
    // A later wish takes the place of one whose scene still loads, and only it arrives.
    let mut run = start(&folder, 1).loading_in_background();
    let go = held(&mut run);
    run.change_scene("scenes/other.atl").unwrap();
    run.step().unwrap();
    assert_eq!(run.changing_to(), Some("scenes/other.atl"));
    run.change_scene("scenes/third.atl").unwrap();
    run.step().unwrap();
    assert_eq!(run.scene(), MAIN);
    assert_eq!(
        run.scenes
            .building
            .as_ref()
            .map(|(scene, _)| scene.as_str()),
        Some("scenes/other.atl"),
        "one at a time"
    );
    go.store(true, Ordering::Release);
    let begun = Instant::now();
    while run.scene() == MAIN {
        assert!(begun.elapsed() < HANG);
        run.step().unwrap();
        std::thread::yield_now();
    }
    assert_eq!(run.scene(), "scenes/third.atl");
    // The new scene loads the next one beside itself too.
    go.store(false, Ordering::Release);
    run.change_scene(MAIN).unwrap();
    steps(&mut run, 2);
    assert_eq!(
        (run.scene(), run.changing_to()),
        ("scenes/third.atl", Some(MAIN))
    );
    go.store(true, Ordering::Release);
}

/// A restart takes the place of a scene on its way, and a scene asked for in the tick of a restart
/// goes before it.
#[test]
fn a_restart_and_a_change_of_scene() {
    let both = "int n = 0;
void tick(LocalTransform& t) {
    n++;
    t.translation.x += 1.0;
    if (n == 3) { change_scene(\"scenes/other.atl\"); restart_game(); }
}
";
    let folder = two(
        &one("ent_first"),
        &one("ent_second"),
        &[("scripts/both.as", both)],
    );
    let mut run = start(&folder, 1);
    steps(&mut run, 4);
    assert_eq!(names(&mut run), ["ent_second"]);
    let restart = both.replace("change_scene(\"scenes/other.atl\"); ", "");
    let folder = two(
        &one("ent_first"),
        &one("ent_second"),
        &[("scripts/both.as", &restart)],
    );
    let mut run = start(&folder, 1).loading_in_background();
    let go = held(&mut run);
    run.change_scene("scenes/other.atl").unwrap();
    steps(&mut run, 3);
    assert_eq!(run.changing_to(), None);
    go.store(true, Ordering::Release);
    steps(&mut run, 1);
    assert_eq!(run.places().unwrap()[0].1[0], 1.0, "it started again");
}

/// What the person set holds in the next scene, for the code of it and for the window.
#[test]
fn the_settings_of_the_person_go_on() {
    let folder = two(&one("ent_first"), &one("ent_second"), &[]);
    let mut run = start(&folder, 1);
    let window = run.player_settings();
    assert!(window.set("audio.volume.music", 0.25));
    run.change_scene("scenes/other.atl").unwrap();
    run.step().unwrap();
    let game = run
        .host()
        .sim()
        .resources
        .get::<crate::PlayerSettings>()
        .unwrap()
        .clone();
    for settings in [run.player_settings(), game] {
        assert_eq!(settings.number("audio.volume.music"), 0.25);
    }
    assert!(window.set("audio.volume.music", 0.5));
    assert_eq!(
        run.player_settings().number("audio.volume.music"),
        0.5,
        "they are the same"
    );
}

/// The scene being played, asked for, starts again.
#[test]
fn the_same_scene_starts_again() {
    let count = "void tick(LocalTransform& t) { t.translation.x += 1.0; }\n";
    let folder = Folder::new(&one("ent_first"), &[("scripts/count.as", count.as_bytes())]);
    let mut run = start(&folder, 1);
    steps(&mut run, 5);
    run.change_scene(MAIN).unwrap();
    run.step().unwrap();
    assert_eq!(run.places().unwrap()[0].1, [1.0, 0.0, 0.0]);
}

/// A load made slow on purpose: the game goes on meanwhile, and what it was when the scene came is
/// in the recording, so any replay changes at that tick.
#[test]
fn a_replay_changes_at_the_same_tick() {
    let folder = game();
    let mut run = start(&folder, 2).loading_in_background();
    let go = held(&mut run);
    run.record();
    steps(&mut run, 20);
    assert_eq!(run.scene(), MAIN, "the game goes on while the level loads");
    assert!(run.changing_to().is_some());
    go.store(true, Ordering::Release);
    let at = until(&mut run, LEVEL_FILE);
    assert!(at >= 20);
    steps(&mut run, 3);
    let (ticks, hash) = (run.ticks(), run.state_hash().unwrap());
    let recording = run.take_recording().unwrap();
    for threads in [1, 2, 4, 8] {
        for background in [false, true] {
            let mut again = start(&folder, threads);
            if background {
                again = again.loading_in_background();
            }
            again.replay(&recording).unwrap();
            assert_eq!(until(&mut again, LEVEL_FILE), at, "{threads} threads");
            while again.ticks() < ticks {
                again.step().unwrap();
            }
            assert_eq!(again.state_hash().unwrap(), hash, "{threads} threads");
            assert_eq!(faults(&mut again), Vec::<String>::new());
        }
    }
}

#[test]
fn a_change_the_code_asks_for_is_in_the_replay() {
    let folder = two(&one("ent_first"), &one("ent_second"), &[]);
    let mut run = start(&folder, 1);
    run.record();
    steps(&mut run, 4);
    run.change_scene("scenes/other.atl").unwrap();
    steps(&mut run, 2);
    let hash = run.state_hash().unwrap();
    let recording = run.take_recording().unwrap();
    let text = recording.to_atl().unwrap();
    let mut again = start(&folder, 1);
    again
        .replay(&atlas_replay::Recording::from_atl(&text).unwrap())
        .unwrap();
    steps(&mut again, 4);
    assert_eq!(again.scene(), MAIN);
    steps(&mut again, 2);
    assert_eq!(again.state_hash().unwrap(), hash);
}

/// Fifty rounds of menu, level and next level: no memory, no thread and no handle stay, and what
/// the scenes made is counted gone.
#[test]
fn menu_level_next_level_and_back_leave_nothing() {
    let round = |run: &mut ProjectRun| {
        for (scene, bodies, sounds) in [(LEVEL_FILE, 2, 0), (NEXT_FILE, 1, 0), (MAIN, 0, 1)] {
            until(run, scene);
            let sim = run.host().sim();
            let physics = sim.resources.get::<crate::physics::Physics>().unwrap();
            assert_eq!(physics.bodies(), bodies, "the bodies of {scene}");
            // A stopped voice fades out for some milliseconds: the next tick has none.
            run.step().unwrap();
            let playing = run.audio_stats().unwrap().mix.playing;
            assert!(playing <= sounds + 1, "{playing} voices in {scene}");
            assert_eq!(faults(run), Vec::<String>::new());
        }
    };
    let measured = atlas_memtrack_alloc::flat(
        20,
        || {
            let folder = game();
            let mut run = start(&folder, 1);
            round(&mut run);
            (run, folder)
        },
        |(run, _)| round(run),
    )
    .unwrap();
    println!("scenes: {measured}");
}

/// The key a person holds through the change is still held, and nothing is pressed again.
#[test]
fn what_a_person_holds_stays_held() {
    let text = "void tick() {
    if (action_pressed(\"jump\")) { value_set_number(\"presses\", value_number(\"presses\") + 1.0); }
    value_set_bool(\"down\", action_down(\"jump\"));
}
";
    let folder = two(
        &one("ent_first"),
        &one("ent_second"),
        &[("scripts/keys.as", text)],
    );
    let mut run = start(&folder, 1);
    let mut raw = InputState::default();
    raw.begin_frame();
    raw.apply(&PlatformEvent::Key {
        key: Key::Space,
        state: ButtonState::Pressed,
        repeat: false,
    });
    run.feed(&raw);
    run.step().unwrap();
    run.change_scene("scenes/other.atl").unwrap();
    raw.begin_frame();
    run.feed(&raw);
    run.step().unwrap();
    assert_eq!(names(&mut run), ["ent_second"]);
    let state = run.game_state().unwrap();
    assert_eq!(state.value("down"), Some(GameValue::Bool(true)));
    assert!(state.value("presses").is_none(), "it was pressed before");
}

/// The components, the systems and the resources of native code are there in every scene.
#[test]
fn the_code_of_a_project_goes_on_in_the_new_scene() {
    #[derive(Clone, Debug, Default)]
    struct Speed {
        x: f64,
    }
    atlas_reflect::reflect!(Speed { x: f64 });
    let row = |x: f64| {
        one("ent_moves").replace("transform", &format!("Speed: {{ x: {x:?} }}, transform"))
    };
    let folder = two(&row(1.0), &row(10.0), &[]);
    let ran = Arc::new(AtomicU64::new(0));
    let count = Arc::clone(&ran);
    let mut run = run_project(folder.path(), |p: &mut Project| {
        p.register::<Speed>().save_resource::<Speed>();
        p.add(System::new("moves", move |ctx| {
            count.fetch_add(1, Ordering::Relaxed);
            ctx.world
                .for_each::<(&Speed, &mut LocalTransform)>(|_, (speed, place)| {
                    place.0.translation.x += speed.x;
                })
        }));
    })
    .unwrap();
    let order = run.system_order().unwrap();
    steps(&mut run, 2);
    for scene in ["scenes/other.atl", MAIN, "scenes/other.atl"] {
        run.change_scene(scene).unwrap();
        steps(&mut run, 2);
    }
    assert_eq!(run.places().unwrap()[0].1, [20.0, 0.0, 0.0]);
    assert_eq!(ran.load(Ordering::Relaxed), 8);
    assert_eq!(run.system_order().unwrap(), order);
}

#[test]
fn a_system_asks_for_a_scene_too() {
    let folder = two(&one("ent_first"), &one("ent_second"), &[]);
    let mut run = run_project(folder.path(), |p| {
        p.add(System::new("goes", |ctx| {
            let Some(scenes) = ctx.resources.get_mut::<crate::SceneChanges>() else {
                return Ok(());
            };
            assert!(scenes.change("scenes/none.atl").is_err());
            scenes.change("scenes/other.atl")
        }));
    })
    .unwrap();
    steps(&mut run, 2);
    assert_eq!(names(&mut run), ["ent_second"]);
}

/// The script of a held pointer went with its scene: the pointer is free, and the window keeps its
/// share.
#[test]
fn the_pointer_a_scene_held_is_let_go() {
    let hold = "[behaviour]\nvoid tick(LocalTransform& t) { pointer_hold(true); }\n";
    let main = one("ent_first").replace("transform", "Hold: {}, transform");
    let folder = two(&main, &one("ent_second"), &[("scripts/Hold.as", hold)]);
    let mut run = start(&folder, 1);
    let share = run.pointer();
    share.give(true, false);
    run.step().unwrap();
    assert!(share.wished());
    run.change_scene("scenes/other.atl").unwrap();
    run.step().unwrap();
    assert!(!share.wished());
    assert!(Arc::ptr_eq(&share, &run.pointer()));
}

/// Live reload goes on after a change, for the files the new scene uses.
#[test]
fn a_script_still_reloads_after_a_change() {
    let step = |by: &str| format!("void tick(LocalTransform& t) {{ t.translation.x += {by}; }}\n");
    let folder = two(
        &one("ent_first"),
        &one("ent_second"),
        &[("scripts/step.as", &step("1.0"))],
    );
    let mut run = watched(&folder);
    run.record();
    run.change_scene("scenes/other.atl").unwrap();
    steps(&mut run, 2);
    folder.write("scripts/step.as", step("10.0").as_bytes());
    assert_eq!(settle(&mut run, 1000), 1, "the change was seen");
    run.step().unwrap();
    assert_eq!(run.places().unwrap()[0].1[0], 12.0);
    // A replay reloads after the change too.
    let recording = run.take_recording().unwrap();
    let mut again = run_project(folder.path(), |_| {}).unwrap();
    again.replay(&recording).unwrap();
    steps(&mut again, 3);
    assert_eq!(faults(&mut again), Vec::<String>::new());
    // The scene of now, changed on disk, asks for a restart as the entry scene does.
    folder.write("scenes/other.atl", one("ent_new").as_bytes());
    settle(&mut run, 2000);
    run.step().unwrap();
    let said = lines(&mut run);
    assert!(
        said.iter().any(|l| l.contains("scenes/other.atl")),
        "{said:?}"
    );
}

/// A script saved while the next scene loads, which may have read the old one, is loaded again.
#[test]
fn a_file_changed_while_the_scene_loads_is_not_lost() {
    let step = |by: &str| format!("void tick(LocalTransform& t) {{ t.translation.x += {by}; }}\n");
    let folder = two(
        &one("ent_first"),
        &one("ent_second"),
        &[("scripts/step.as", &step("1.0"))],
    );
    let mut run = watched(&folder).loading_in_background();
    run.change_scene("scenes/other.atl").unwrap();
    run.step().unwrap();
    let begun = Instant::now();
    while !run.scenes.ready() {
        assert!(begun.elapsed() < HANG, "the scene never loaded");
        std::thread::yield_now();
    }
    // The new scene has the old script by now.
    folder.write("scripts/step.as", step("10.0").as_bytes());
    settle(&mut run, 1000);
    run.step().unwrap();
    assert_eq!(names(&mut run), ["ent_second"]);
    let begun = Instant::now();
    loop {
        let before = run.places().unwrap()[0].1[0];
        run.step().unwrap();
        if run.places().unwrap()[0].1[0] - before > 5.0 {
            break;
        }
        assert!(begun.elapsed() < HANG, "the new script never came");
        std::thread::yield_now();
    }
}

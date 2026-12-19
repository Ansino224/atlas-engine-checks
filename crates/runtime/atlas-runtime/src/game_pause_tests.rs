//! The game pause in a project run (GS-2a, game script calls section 3): `pause_game(true)`
//! stops the group `world` (physics, animation, cameras, the `tick` of the scripts and the
//! systems of `Project::add`) from the next tick while the ticks, the input, the interface, a
//! script's `tick_paused` and the systems of `Project::add_always` go on; the pause is in the
//! world hash, the same at every thread count and in a replay, and a save keeps it.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]
#![expect(clippy::float_cmp, reason = "a frozen place is exactly the same")]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_script_as::GameValue;

use crate::game_state::GameState;
use crate::project::{
    run_project, LocalTransform, Project, ProjectRun, SceneId, System, WORLD_GROUP,
};

/// The clock of the game: counts its ticks and time, and asks for the pause in its 10th call.
const CLOCK_AS: &str = "void tick() {
    value_set_number(\"clock.ticks\", value_number(\"clock.ticks\") + 1.0);
    value_set_number(\"clock.time\", value_number(\"clock.time\") + dt());
    if (value_number(\"clock.ticks\") == 9.0) pause_game(true);
}
";

/// The pause menu: counts the paused ticks, and ends the pause in its 5th call or when the
/// interface's accept is pressed.
const MENU_AS: &str = "void tick_paused() {
    value_set_number(\"menu.ticks\", value_number(\"menu.ticks\") + 1.0);
    if (game_paused()) value_set_bool(\"menu.saw_pause\", true);
    if (value_number(\"menu.ticks\") == 4.0 || action_pressed(\"ui_accept\")) pause_game(false);
}
";

/// A box that falls (no floor) and a kinematic platform the project's own system moves.
const SCENE: &str = "//! atlas scene 1\n{\n  entities: [\n    \
    { id: \"ent_crate\", transform: { position: [0.0, 10.0, 0.0] }, \
    RigidBody: { kind: \"dynamic\", ccd: false }, Collider: { shape: \"box\", \
    half_extents: { x: 0.5, y: 0.5, z: 0.5 }, radius: 0.0, half_height: 0.0, boxes: [], \
    friction: 0.5, restitution: 0.0, density: 1000.0 } },\n    \
    { id: \"ent_platform\", transform: { position: [-4.0, 0.0, 0.0] }, \
    RigidBody: { kind: \"kinematic\", ccd: false }, Collider: { shape: \"box\", \
    half_extents: { x: 1.5, y: 0.1, z: 3.0 }, radius: 0.0, half_height: 0.0, boxes: [], \
    friction: 0.5, restitution: 0.0, density: 1000.0 } },\n    \
    { id: \"ent_always\", transform: { position: [0.0, 0.0, 20.0] } },\n  ],\n}\n";

/// A temporary project folder with `files` (path, text) besides its manifest, removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(files: &[(&str, &str)]) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "atlas-runtime-game-pause-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let project = "//! atlas project 1\n{ name: \"paused\", engine_api: \"0.1..0.2\", \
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

/// Moves the entity `id` one centimetre along x each time it runs.
fn mover(name: &'static str, id: &'static str) -> System {
    System::new(name, move |ctx| {
        ctx.world
            .for_each::<(&SceneId, &mut LocalTransform)>(|_, (scene_id, local)| {
                if scene_id.0 == id {
                    local.0.translation.x += 0.01;
                }
            })
    })
}

fn setup(project: &mut Project, threads: usize) {
    project.threads(threads);
    project.add(mover("platform", "ent_platform"));
    project.add_always(mover("always", "ent_always"));
}

fn start(folder: &Folder, threads: usize) -> ProjectRun {
    run_project(folder.path(), |p| setup(p, threads)).unwrap()
}

fn game() -> Folder {
    Folder::new(&[("scripts/clock.as", CLOCK_AS), ("scripts/menu.as", MENU_AS)])
}

fn steps(run: &mut ProjectRun, ticks: u32) {
    for _ in 0..ticks {
        run.step().unwrap();
    }
}

fn place(run: &mut ProjectRun, id: &str) -> [f64; 3] {
    run.places()
        .unwrap()
        .into_iter()
        .find(|(name, _)| name == id)
        .unwrap()
        .1
}

fn number(run: &ProjectRun, name: &str) -> f64 {
    run.game_state()
        .and_then(|s| s.value(name))
        .map_or(0.0, GameValue::number)
}

fn paused(run: &ProjectRun) -> bool {
    run.game_state().is_some_and(GameState::paused)
}

/// The places of the box, the platform and the always-run mover, and the clock's ticks.
fn world_of(run: &mut ProjectRun) -> ([f64; 3], [f64; 3], [f64; 3], f64) {
    (
        place(run, "ent_crate"),
        place(run, "ent_platform"),
        place(run, "ent_always"),
        number(run, "clock.ticks"),
    )
}

#[test]
fn the_game_pause_freezes_the_world_from_the_next_tick() {
    let folder = game();
    let mut run = start(&folder, 1);
    steps(&mut run, 9);
    assert!(!paused(&run));
    let (fall, ..) = world_of(&mut run);
    // The 10th tick asks for the pause: its own systems still run.
    steps(&mut run, 1);
    assert!(paused(&run), "the pause is taken at the end of the tick");
    let (box_at, platform_at, always_at, clock) = world_of(&mut run);
    assert_eq!(clock, 10.0);
    assert!(box_at[1] < fall[1], "the box fell in the 10th tick");
    assert!(
        (platform_at[0] - (-4.0 + 0.1)).abs() < 1e-9,
        "{platform_at:?}"
    );
    assert_eq!(
        number(&run, "menu.ticks"),
        0.0,
        "tick_paused has not run yet"
    );
    // From the 11th tick the world stands still and the menu runs.
    let ticks = run.ticks();
    steps(&mut run, 3);
    assert_eq!(run.ticks(), ticks + 3, "the ticks go on");
    let (box_now, platform_now, always_now, clock_now) = world_of(&mut run);
    assert_eq!(box_now, box_at, "physics stopped");
    assert_eq!(platform_now, platform_at, "Project::add stopped");
    assert_eq!(clock_now, clock, "the tick of the scripts stopped");
    assert!(
        (always_now[0] - (always_at[0] + 0.03)).abs() < 1e-9,
        "Project::add_always runs"
    );
    assert_eq!(number(&run, "menu.ticks"), 3.0);
    assert_eq!(
        run.game_state().unwrap().value("menu.saw_pause"),
        Some(GameValue::Bool(true))
    );
    // The 5th paused call ends the pause: the world goes on from the tick after it.
    steps(&mut run, 2);
    assert!(!paused(&run));
    assert_eq!(world_of(&mut run).0, box_at);
    steps(&mut run, 1);
    let (box_after, platform_after, _, clock_after) = world_of(&mut run);
    assert!(box_after[1] < box_at[1], "the box falls again");
    assert!(platform_after[0] > platform_at[0]);
    assert_eq!(clock_after, 11.0);
    assert_eq!(number(&run, "menu.ticks"), 5.0);
    assert!(run.diagnostic_lines().unwrap().is_empty());
}

#[test]
fn add_always_runs_while_paused() {
    // A game with no script: the pause is set by hand between ticks.
    let folder = Folder::new(&[]);
    let mut run = start(&folder, 1);
    steps(&mut run, 2);
    let mut state = GameState::default();
    state.pause_game(true);
    run.host.sim_mut().resources.insert(state);
    steps(&mut run, 1);
    assert!(
        paused(&run),
        "a wish set between ticks is taken after the next"
    );
    let (box_at, platform_at, always_at, _) = world_of(&mut run);
    steps(&mut run, 4);
    let (box_now, platform_now, always_now, _) = world_of(&mut run);
    assert_eq!((box_now, platform_now), (box_at, platform_at));
    assert!((always_now[0] - (always_at[0] + 0.04)).abs() < 1e-9);
    assert!(
        (platform_at[0] - (-4.0 + 0.03)).abs() < 1e-9,
        "{platform_at:?}"
    );
    let order = run.system_order().unwrap();
    assert!(order.iter().any(|s| s == "always"));
    assert_eq!(WORLD_GROUP, "world");
}

#[test]
fn pause_and_resume_replay_to_the_same_hash() {
    let folder = game();
    let mut one = start(&folder, 1);
    one.record();
    steps(&mut one, 12);
    assert!(paused(&one));
    let paused_hash = one.world_hash().unwrap();
    steps(&mut one, 8);
    assert!(!paused(&one));
    let hash = one.world_hash().unwrap();
    assert_ne!(hash, paused_hash);
    for threads in [1, 4] {
        let mut again = start(&folder, threads);
        steps(&mut again, 12);
        assert_eq!(
            again.world_hash().unwrap(),
            paused_hash,
            "{threads} threads"
        );
        steps(&mut again, 8);
        assert_eq!(again.world_hash().unwrap(), hash, "{threads} threads");
    }
    let recording = one.take_recording().unwrap();
    let mut replayed = start(&folder, 4);
    replayed.replay(&recording).unwrap();
    steps(&mut replayed, 20);
    assert_eq!(replayed.world_hash().unwrap(), hash, "the replay");
    // The pause is in the hash: the same world, paused, hashes otherwise.
    let mut state = replayed.game_state().cloned().unwrap();
    let unpaused = replayed.world_hash().unwrap();
    state.pause_game(true);
    replayed.host.sim_mut().resources.insert(state.clone());
    assert_eq!(
        replayed.world_hash().unwrap(),
        unpaused,
        "a wish is not in the hash"
    );
    steps(&mut replayed, 1);
    let mut twin = start(&folder, 1);
    steps(&mut twin, 21);
    assert_ne!(replayed.world_hash().unwrap(), twin.world_hash().unwrap());
}

#[test]
fn a_save_made_while_paused_loads_paused() {
    let folder = game();
    let mut kept = start(&folder, 1);
    steps(&mut kept, 12);
    assert!(paused(&kept));
    kept.save_slot("paused").unwrap();
    let hash = kept.world_hash().unwrap();
    let (box_at, ..) = world_of(&mut kept);

    let mut loaded = start(&folder, 1);
    steps(&mut loaded, 3);
    loaded.load_slot("paused").unwrap();
    assert!(paused(&loaded), "the load puts the pause back");
    assert_eq!(loaded.world_hash().unwrap(), hash);
    steps(&mut loaded, 1);
    assert_eq!(world_of(&mut loaded).0, box_at, "the loaded game is paused");
    steps(&mut kept, 1);
    assert_eq!(loaded.world_hash().unwrap(), kept.world_hash().unwrap());
    // A save made while running loads running.
    steps(&mut kept, 8);
    assert!(!paused(&kept));
    kept.save_slot("running").unwrap();
    loaded.load_slot("running").unwrap();
    assert!(!paused(&loaded));
    let before = world_of(&mut loaded).0;
    steps(&mut loaded, 1);
    assert!(
        world_of(&mut loaded).0[1] < before[1],
        "the loaded game runs"
    );
}

#[test]
fn the_studio_pause_and_the_game_pause_are_independent() {
    let folder = game();
    let mut run = start(&folder, 1);
    steps(&mut run, 10);
    assert!(paused(&run));
    // The game pause is not the clock's pause: the ticks go on.
    assert!(!run.host.sim().is_paused());
    // The Studio's pause stops the clock and leaves the game paused; its resume gives back
    // the paused game.
    run.host.sim_mut().set_paused(true);
    let hash = run.world_hash().unwrap();
    run.host.sim_mut().set_paused(false);
    assert!(paused(&run));
    assert_eq!(run.world_hash().unwrap(), hash);
    let (box_at, ..) = world_of(&mut run);
    steps(&mut run, 1);
    assert_eq!(world_of(&mut run).0, box_at);
    assert_eq!(number(&run, "menu.ticks"), 1.0);
}

/// The menu project of `tests/ui_project` with a modal pause screen, a script that pauses in
/// its 3rd tick and shows the pause screen, and a menu that ends the pause on accept.
#[cfg(feature = "game-ui")]
#[test]
fn the_interface_and_ui_back_work_while_paused() {
    const PAUSE_UI: &str =
        "//! atlas ui 1\n{ name: \"pause\", reference: [320, 180], modal: true, \
        elements: [ { kind: \"button\", key: \"resume\", text: \"Resume\", width: 60, \
        height: 20, event: \"resume\" } ] }\n";
    const GAME_AS: &str = "void tick(LocalTransform& t) {
    t.translation.y += 1.0;
    value_set_number(\"n\", value_number(\"n\") + 1.0);
    if (value_number(\"n\") == 2.0) { pause_game(true); ui_show(\"pause\"); }
}
void tick_paused(LocalTransform& t) {
    t.translation.x += 1.0;
    if (ui_event(\"resume\") || action_pressed(\"ui_accept\")) pause_game(false);
}
";
    let scene = include_str!("../tests/ui_project/scenes/main.atl").replace(
        "  ],",
        "    { id: \"ent_pausescreen\", UiScreen: { document: \"ui/pause.atl\", visible: false } },\n  ],",
    );
    let folder = Folder::new(&[
        ("scenes/main.atl", &scene),
        (
            "ui/menu.atl",
            include_str!("../tests/ui_project/ui/menu.atl"),
        ),
        ("ui/hud.atl", include_str!("../tests/ui_project/ui/hud.atl")),
        ("ui/pause.atl", PAUSE_UI),
        ("scripts/game.as", GAME_AS),
    ]);
    let mut run = run_project(folder.path(), |p| {
        p.threads(1);
    })
    .unwrap();
    let at = |run: &mut ProjectRun| place(run, "ent_player1");
    steps(&mut run, 3);
    assert!(paused(&run));
    assert!(run.ui_state().unwrap().visible("pause"));
    assert_eq!(at(&mut run), [0.0, 3.0, 0.0]);
    // While paused, back hides the modal screen and the menu script runs.
    run.ui_press(&["ui_back".to_owned()]);
    steps(&mut run, 1);
    assert!(!run.ui_state().unwrap().visible("pause"));
    assert!(paused(&run));
    assert_eq!(at(&mut run), [1.0, 3.0, 0.0]);
    // A button's event reaches the paused menu: the game runs from the tick after.
    run.ui_press(&["ui:resume".to_owned()]);
    steps(&mut run, 1);
    assert!(!paused(&run));
    assert_eq!(at(&mut run), [2.0, 3.0, 0.0]);
    steps(&mut run, 1);
    assert_eq!(at(&mut run), [2.0, 4.0, 0.0]);
    // The interface's accept is read too.
    run.host
        .sim_mut()
        .resources
        .get_mut::<GameState>()
        .unwrap()
        .pause_game(true);
    steps(&mut run, 1);
    run.ui_press(&["ui_accept".to_owned()]);
    steps(&mut run, 1);
    assert!(!paused(&run));
    assert_eq!(at(&mut run), [3.0, 5.0, 0.0]);
}

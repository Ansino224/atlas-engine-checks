//! A project as a game: the native template's own setup moved by recorded input, the replay of
//! that input, the scene camera that follows the walker, and the window path that feeds input.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]
#![expect(
    clippy::float_cmp,
    reason = "places are compared rounded to millimetres"
)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use atlas_input::Binding;
use atlas_math::Vec3;
use atlas_platform::{ButtonState, GamepadAxis, GamepadId, InputState, Key, PlatformEvent};
use atlas_replay::Recording;

use crate::project::{run_project, ProjectRun};
use crate::{ProjectSource, Simulation as _, ViewSource as _};

mod template {
    //! The setup of the native template, compiled from the same text the template writes.
    use crate::project::reflect;
    use crate::project::{LocalTransform, Project, System, TickInput};

    include!("native_template_setup.rs");

    pub(super) fn run(project: &mut Project) {
        setup(project);
    }
}

/// A native project made by the template, removed on drop.
struct Game(PathBuf);

impl Game {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("atlas-runtime-game-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        atlas_project::create_native_project(&root.join("game"), &root).unwrap();
        Self(root)
    }

    fn path(&self) -> PathBuf {
        self.0.join("game")
    }

    fn run(&self) -> ProjectRun {
        run_project(&self.path(), template::run).unwrap()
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

/// W held for half a second, then D for half a second; Space held from tick 10 to tick 19.
fn wasd() -> Vec<(u64, PlatformEvent)> {
    vec![
        (0, key(Key::Char('W'), ButtonState::Pressed)),
        (10, key(Key::Space, ButtonState::Pressed)),
        (20, key(Key::Space, ButtonState::Released)),
        (30, key(Key::Char('W'), ButtonState::Released)),
        (30, key(Key::Char('D'), ButtonState::Pressed)),
    ]
}

#[test]
fn the_runtime_test_compiles_the_templates_own_setup() {
    let shared = include_str!("native_template_setup.rs").replace("\r\n", "\n");
    let template = atlas_project::NATIVE_MAIN_RS.replace("\r\n", "\n");
    assert!(
        template.contains(&shared),
        "native_template_setup.rs must be the setup of the template, word for word"
    );
}

#[test]
fn native_template_moves_entity_with_wasd_from_recorded_input() {
    let game = Game::new();
    let mut run = game.run();
    assert_eq!(run.systems(), 1, "the template's one system");
    run.record();
    play(&mut run, 60, &wasd());
    // 30 ticks forward (W) at 2 m/s, then 30 ticks right (D): one metre each way.
    assert_eq!(place(&mut run, "ent_player1"), [1.0, 0.0, -1.0]);
    assert_eq!(place(&mut run, "ent_mover1"), [1.0, 0.0, 0.0], "the drift");
    let recording = run.take_recording().unwrap();
    assert!(run.take_recording().is_none(), "taken once");
    assert_eq!(recording.inputs.first().map(|e| e.tick), Some(0));
    // The recording read back from its text moves a fresh run the same way, with no device.
    let recording = Recording::from_atl(&recording.to_atl().unwrap()).unwrap();
    let mut replay = game.run();
    replay.replay(&recording).unwrap();
    assert!(replay.input_mut().is_none(), "a replay has no live input");
    play(&mut replay, 60, &[]);
    assert_eq!(place(&mut replay, "ent_player1"), [1.0, 0.0, -1.0]);
}

#[test]
fn the_jump_action_lifts_the_walker_while_held() {
    let game = Game::new();
    let mut run = game.run();
    play(&mut run, 15, &wasd());
    assert_eq!(
        place(&mut run, "ent_player1")[1],
        1.0,
        "Space held at tick 14"
    );
    let mut run = game.run();
    play(&mut run, 25, &wasd());
    assert_eq!(
        place(&mut run, "ent_player1")[1],
        0.0,
        "released at tick 20"
    );
}

#[test]
fn recorded_input_replays_to_same_world_hash() {
    let game = Game::new();
    let pad = GamepadId(1);
    let script = vec![
        (0, PlatformEvent::GamepadConnected(pad)),
        (
            3,
            PlatformEvent::GamepadAxis {
                id: pad,
                axis: GamepadAxis::LeftX,
                value: -0.8,
            },
        ),
        (40, key(Key::Char('S'), ButtonState::Pressed)),
        (
            50,
            PlatformEvent::GamepadAxis {
                id: pad,
                axis: GamepadAxis::LeftX,
                value: 0.0,
            },
        ),
    ];
    let mut run = game.run();
    run.record();
    play(&mut run, 90, &script);
    let recorded = run.report().unwrap();
    let recording = run.take_recording().unwrap();
    let mut replay = game.run();
    replay.replay(&recording).unwrap();
    play(&mut replay, 90, &[]);
    assert_eq!(
        replay.report().unwrap(),
        recorded,
        "same ticks, same world hash"
    );
    // Without the input the world is another one: the hash covers what the input did.
    let mut idle = game.run();
    play(&mut idle, 90, &[]);
    assert_ne!(idle.report().unwrap().hash, recorded.hash);
    // A recording at another rate is refused before any tick.
    let mut other = recording.clone();
    other.rate_hz = 30;
    let error = game.run().replay(&other).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-REPLAY-0005", "{error}");
    let mut seeded = recording;
    seeded.seed = 2;
    assert!(game.run().replay(&seeded).is_err());
}

#[test]
fn a_rebound_action_moves_the_walker_from_its_new_key() {
    let game = Game::new();
    let mut run = game.run();
    run.input_mut()
        .unwrap()
        .rebind(
            "gameplay",
            "move_y",
            vec![Binding::KeyPair {
                negative: Key::Down,
                positive: Key::Up,
            }],
        )
        .unwrap();
    play(
        &mut run,
        30,
        &[(0, key(Key::Char('W'), ButtonState::Pressed))],
    );
    assert_eq!(
        place(&mut run, "ent_player1"),
        [0.0, 0.0, 0.0],
        "W is no longer bound"
    );
    play(&mut run, 30, &[(0, key(Key::Up, ButtonState::Pressed))]);
    assert_eq!(place(&mut run, "ent_player1"), [0.0, 0.0, -1.0]);
}

#[test]
fn camera_follows_the_moved_entity_with_damping() {
    let game = Game::new();
    let mut run = game.run();
    let order = run.system_order().unwrap();
    assert_eq!(
        order[order.len() - 2..],
        [atlas_scene::PROPAGATE_SYSTEM, crate::project::CAMERA_SYSTEM],
        "the cameras read the matrices propagation made"
    );
    assert_eq!(run.active_camera(), None, "no camera before the first tick");
    play(&mut run, 1, &[]);
    let offset = Vec3::new(0.0, 3.0, 6.0);
    let start = run.active_camera().unwrap();
    assert!((start.position - offset).length() < 1e-9, "{start:?}");
    // The walker moves forward; the camera lags behind it and closes in.
    let mut lag = Vec::new();
    let mut raw = InputState::default();
    for tick in 0..30 {
        raw.begin_frame();
        if tick == 0 {
            raw.apply(&key(Key::Char('W'), ButtonState::Pressed));
        }
        run.feed(&raw);
        run.step().unwrap();
        let walker = Vec3::from(place(&mut run, "ent_player1"));
        let camera = run.active_camera().unwrap().position;
        lag.push((camera - (walker + offset)).length());
    }
    assert!(lag[29] > 0.05, "damped, not rigid: {lag:?}");
    raw.begin_frame();
    raw.apply(&key(Key::Char('W'), ButtonState::Released));
    run.feed(&raw);
    for _ in 0..300 {
        run.step().unwrap();
    }
    let walker = Vec3::from(place(&mut run, "ent_player1"));
    let camera = run.active_camera().unwrap();
    assert!(
        (camera.position - (walker + offset)).length() < 1e-6,
        "{camera:?}"
    );
    let look = (walker - camera.position).normalize();
    assert!(
        camera.forward().dot(look) > 1.0 - 1e-6,
        "it looks at the walker"
    );
}

#[test]
fn runtime_draw_uses_active_camera() {
    let game = Game::new();
    let mut run = game.run();
    let default = run.host().extract().camera;
    play(
        &mut run,
        1,
        &[(0, key(Key::Char('D'), ButtonState::Pressed))],
    );
    let active = run.active_camera().unwrap();
    let drawn = run.host().extract().camera;
    assert_eq!(drawn, crate::render_camera(&active));
    assert_eq!(drawn.position, active.position);
    assert_ne!(
        drawn.position, default.position,
        "not the fixed default view"
    );
    assert!((drawn.fov_y - 60.0_f64.to_radians()).abs() < 1e-12);
}

#[test]
fn a_scene_without_a_camera_draws_the_default_view() {
    let game = Game::new();
    let scene = game.path().join("scenes/main.atl");
    std::fs::write(
        &scene,
        "//! atlas scene 1\n{ entities: [ { id: \"ent_alone\", transform: { position: [0.0, 0.0, 0.0] } } ] }\n",
    )
    .unwrap();
    let mut run = game.run();
    let order = run.system_order().unwrap();
    assert!(
        !order.iter().any(|n| n == crate::project::CAMERA_SYSTEM),
        "{order:?}"
    );
    let before = run.host().extract().camera;
    run.step().unwrap();
    assert_eq!(run.active_camera(), None);
    assert_eq!(run.host().extract().camera, before);
}

#[test]
fn a_scene_shake_moves_the_camera_the_same_way_every_run() {
    let game = Game::new();
    let scene = game.path().join("scenes/main.atl");
    std::fs::write(
        &scene,
        "//! atlas scene 1
{
  entities: [
    { id: \"ent_camera\", transform: { position: [0.0, 1.0, 5.0] }, Camera: { priority: 2, fov_y: 60.0, near: 0.1, far: 100.0, ortho_height: 4.0 },
      CameraShake: { amplitude: 0.2, ticks: 30, seed: 7, start_tick: 5 } },
    { id: \"ent_lower\", transform: { position: [9.0, 9.0, 9.0] }, Camera: { priority: 1, fov_y: 60.0, near: 0.1, far: 100.0, ortho_height: 0.0 } },
  ],
}
",
    )
    .unwrap();
    let positions = || {
        let mut run = game.run();
        (0..40)
            .map(|_| {
                run.step().unwrap();
                run.active_camera().unwrap().position
            })
            .collect::<Vec<_>>()
    };
    let first = positions();
    assert_eq!(first, positions(), "seeded by the scene, not by the clock");
    let rest = Vec3::new(0.0, 1.0, 5.0);
    assert!(
        first[..5].iter().all(|p| (*p - rest).length() < 1e-12),
        "before start_tick"
    );
    assert!(
        first[5..35].iter().any(|p| (*p - rest).length() > 1e-3),
        "it shakes"
    );
    assert!(
        first[35..].iter().all(|p| (*p - rest).length() < 1e-12),
        "and stops"
    );
    let mut run = game.run();
    run.step().unwrap();
    assert!(matches!(
        run.active_camera().unwrap().lens,
        atlas_camera::Lens::Orthographic { .. }
    ));
    // Drawn as the parallel projection it is (L-runtime-14).
    let atlas_camera::Lens::Orthographic { height, far, .. } = run.active_camera().unwrap().lens
    else {
        return;
    };
    let drawn = run.host().extract().camera;
    assert_eq!((drawn.ortho_height, drawn.far), (Some(height), far));
}

#[test]
fn a_bad_camera_is_a_diagnostic_naming_the_system() {
    let game = Game::new();
    std::fs::write(
        game.path().join("scenes/main.atl"),
        "//! atlas scene 1\n{ entities: [ { id: \"ent_camera\", transform: { position: [0.0, 0.0, 0.0] }, Camera: { priority: 0, fov_y: 60.0, near: 0.0, far: 100.0, ortho_height: 0.0 } } ] }\n",
    )
    .unwrap();
    let mut run = game.run();
    run.step().unwrap();
    let lines = run.diagnostic_lines().unwrap();
    assert!(
        lines
            .iter()
            .any(|l| l.contains("system camera") && l.contains("ATL-")),
        "{lines:?}"
    );
}

#[test]
fn the_window_path_feeds_input_to_each_tick() {
    let game = Game::new();
    let mut source = ProjectSource::new(game.run()).unwrap();
    let mut raw = InputState::default();
    raw.begin_frame();
    raw.apply(&key(Key::Char('W'), ButtonState::Pressed));
    // A frame of 120 ms: 7 ticks with W held, at 2 m/s.
    let view = source
        .next_view(Duration::from_millis(120), &raw)
        .unwrap()
        .unwrap();
    assert_eq!(view.ticks, 7);
    assert_eq!(source.run().ticks(), 7);
    let z = place(source.run_mut(), "ent_player1")[2];
    assert_eq!(z, -0.233);
    // The picture is drawn through the scene camera, blended between the two latest ticks.
    let camera = source.run().active_camera().unwrap();
    assert!((view.snapshot.camera.position - camera.position).length() < 0.1);
    assert!(view.alpha >= 0.0 && view.alpha <= 1.0);
    // A frame too short for a tick runs none and draws the same pair again.
    raw.begin_frame();
    let still = source
        .next_view(Duration::from_millis(1), &raw)
        .unwrap()
        .unwrap();
    assert_eq!(still.ticks, 0);
}

/// A pad that leaves in the middle of a push stops what it moved, and the replay of the run
/// stops at the same tick.
#[test]
fn a_run_whose_pad_was_unplugged_replays_to_the_same_world() {
    let game = Game::new();
    let pad = GamepadId(0);
    let push = PlatformEvent::GamepadAxis {
        id: pad,
        axis: GamepadAxis::LeftX,
        value: 1.0,
    };
    let script = [
        (0, PlatformEvent::GamepadConnected(pad)),
        (10, push),
        (40, PlatformEvent::GamepadDisconnected(pad)),
        (70, PlatformEvent::GamepadConnected(pad)),
    ];
    // Until the tick before it leaves, then the whole run: it moves no further after.
    let mut until = game.run();
    play(&mut until, 40, &script);
    let left_at = place(&mut until, "ent_player1");
    assert!(left_at[0] > 0.5, "{left_at:?}");
    let mut run = game.run();
    run.record();
    play(&mut run, 90, &script);
    assert_eq!(place(&mut run, "ent_player1"), left_at, "nobody pushes it");
    let recorded = run.report().unwrap();
    let recording = run.take_recording().unwrap();
    let mut replay = game.run();
    replay.replay(&recording).unwrap();
    play(&mut replay, 90, &[]);
    assert_eq!(replay.report().unwrap(), recorded);
}

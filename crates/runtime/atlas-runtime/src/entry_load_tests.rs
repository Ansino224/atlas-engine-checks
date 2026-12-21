//! The start of a run that loads in the background and `preload` (BL-2, content-delivery design
//! 19.1): the window draws and closes while the models of the entry scene load, tick 0 waits for
//! them so the run is the one that waited, a model of the entry scene that fails is told and the
//! run goes on, and a preloaded prefab is drawn on the frame of its spawn.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::time::{Duration, Instant};

use atlas_ecs::Entity;
use atlas_scene::{LocalTransform, Mesh};
use atlas_scene_render::Shape;

use crate::project::{run_project, ProjectRun};
use crate::scene_load_tests::{write_model, Folder};
use crate::Drawable;

/// Waiting for something that must happen (a load to end): only a guard against a hang.
const HANG: Duration = Duration::from_mins(5);

/// Writes the entry scene of `folder`: a camera and the entity `ent_bodyone` whose `Mesh` is `model`.
#[cfg(feature = "window")]
fn scene_with(folder: &Folder, model: &str) {
    let text = format!(
        "//! atlas scene 1\n{{ entities: [ \
         {{ id: \"ent_camera\", transform: {{ position: [0.0, 1.0, 4.0] }}, Camera: {{ priority: 1, fov_y: 60.0, near: 0.1, far: 100.0, ortho_height: 0.0 }} }}, \
         {{ id: \"ent_bodyone\", transform: {{ position: [0.0, 0.0, 0.0] }}, Mesh: {{ path: \"{model}\", texture: \"\", color: [] }} }} ] }}\n"
    );
    std::fs::write(folder.path().join("scenes/main.atl"), text).unwrap();
}

/// The entity of `run` with the scene id `id`.
#[cfg(feature = "window")]
fn entity(run: &mut ProjectRun, id: &str) -> Entity {
    let mut found = None;
    let world = &mut run.host.sim_mut().world;
    world
        .for_each::<(&crate::project::SceneId,)>(|e, (scene_id,)| {
            if scene_id.0 == id {
                found = Some(e);
            }
        })
        .unwrap();
    found.unwrap()
}

/// The shapes of `entity`'s parts.
fn shapes(run: &ProjectRun, entity: Entity) -> Vec<Shape> {
    let world = &run.host().sim().world;
    let parts = world.get::<Drawable>(entity).map(|d| d.0.clone());
    let table = run.draw_table();
    parts
        .unwrap_or_default()
        .iter()
        .filter_map(|p| table.shape(p.mesh).cloned())
        .collect()
}

fn models(shapes: &[Shape]) -> usize {
    shapes
        .iter()
        .filter(|s| matches!(s, Shape::Model { .. }))
        .count()
}

/// The window loop of a project run, with a presenter that counts what it is given.
#[cfg(feature = "window")]
mod window {
    use std::time::{Duration, Instant};

    use atlas_platform::{Flow, FrameDriver};

    use super::{entity, models, shapes, HANG};
    use crate::project::ProjectRun;
    use crate::window_source::{desktop_source, WindowSource};
    use crate::{LoopOptions, Presenter, View, WindowLoop};

    /// Shows nothing and counts the pictures.
    #[derive(Default)]
    pub(super) struct Counted(pub(super) u64);

    impl Presenter for Counted {
        fn present(&mut self, _: &View, _: (u32, u32)) -> atlas_core::Result<bool> {
            self.0 += 1;
            Ok(true)
        }
    }

    pub(super) type Loop = WindowLoop<WindowSource, Counted>;

    /// The loop of `run` in a window of 64 by 64 and its driver.
    pub(super) fn window(run: ProjectRun) -> (Loop, FrameDriver) {
        let source = WindowSource::Plain(desktop_source(run).unwrap());
        let window_loop = WindowLoop::new(source, Counted::default(), LoopOptions::default());
        (window_loop, FrameDriver::new((64, 64), 1.0))
    }

    /// The run of the loop.
    pub(super) fn run_of(window_loop: &mut Loop) -> &mut ProjectRun {
        match window_loop.source_mut() {
            WindowSource::Plain(source) => source.run_mut(),
            #[cfg(feature = "game-ui")]
            WindowSource::Ui(source) => source.source_mut().run_mut(),
        }
    }

    /// Frames of 100 ms until the first tick ran (with a guard against a hang); each one goes on.
    pub(super) fn until_tick(window_loop: &mut Loop, driver: &mut FrameDriver) {
        let start = Instant::now();
        while window_loop.stats().ticks == 0 {
            assert!(start.elapsed() < HANG, "the entry scene never loaded");
            let flow = driver.step(window_loop, Duration::from_millis(100));
            assert_eq!(flow, Flow::Continue, "the window stays");
            std::thread::yield_now();
        }
    }

    /// Asks the window to close.
    #[cfg(feature = "audio")]
    pub(super) fn close(window_loop: &mut Loop, driver: &mut FrameDriver) -> Flow {
        driver.push(atlas_platform::PlatformEvent::CloseRequested);
        driver.step(window_loop, Duration::from_millis(16))
    }

    /// The models drawn by the entity `ent_bodyone` of the loop's run.
    pub(super) fn body_models(window_loop: &mut Loop) -> usize {
        let run = run_of(window_loop);
        let body = entity(run, "ent_bodyone");
        models(&shapes(run, body))
    }
}

#[cfg(all(feature = "window", feature = "audio"))]
#[test]
fn the_window_answers_while_the_scene_loads() {
    use atlas_platform::Flow;

    use self::window::{body_models, close, run_of, until_tick, window};
    use crate::content::Writes;
    use crate::project::run_source;
    use crate::scene_load_tests::packed::{pack, Gate};

    let folder = Folder::new();
    write_model(folder.path(), "body", 16, 8, false);
    scene_with(&folder, "assets/body.gltf");
    let saves = Writes::User(folder.path().join("user"));
    let in_background = |project: &mut crate::Project| {
        project.load_in_background();
    };

    // The model's read is held: the load returns, the window draws every frame and closes.
    let gate = Gate::shut();
    let run = run_source(pack(&folder, &gate), &saves, in_background).unwrap();
    assert!(
        !gate.timed_out(),
        "the load read the model of the entry scene"
    );
    let (mut window_loop, mut driver) = window(run);
    for _ in 0..5 {
        let flow = driver.step(&mut window_loop, Duration::from_millis(100));
        assert_eq!(flow, Flow::Continue);
    }
    let stats = window_loop.stats();
    assert_eq!(stats.presented, 5, "a picture every frame while it loads");
    assert_eq!(stats.ticks, 0, "tick 0 waits for the entry scene");
    assert_eq!(
        body_models(&mut window_loop),
        0,
        "a pack shows nothing meanwhile"
    );
    assert_eq!(close(&mut window_loop, &mut driver), Flow::Exit);
    assert!(
        window_loop.stats().closed,
        "closing while loading ends the run"
    );
    gate.open();
    drop(window_loop);

    // Tick 0 runs with the whole entry scene, so the run is the one that waited.
    let gate = Gate::shut();
    let run = run_source(pack(&folder, &gate), &saves, in_background).unwrap();
    let (mut window_loop, mut driver) = window(run);
    for _ in 0..3 {
        driver.step(&mut window_loop, Duration::from_millis(100));
    }
    gate.open();
    until_tick(&mut window_loop, &mut driver);
    assert_eq!(body_models(&mut window_loop), 2, "drawn at the first tick");
    let ticks = window_loop.stats().ticks;
    let late = run_of(&mut window_loop).report().unwrap().hash;
    let opened = Gate::opened();
    let mut waits = run_source(pack(&folder, &opened), &saves, |_| {}).unwrap();
    for _ in 0..ticks {
        waits.step().unwrap();
    }
    assert_eq!(late, waits.report().unwrap().hash);
    assert!(!gate.timed_out() && !opened.timed_out());
}

#[cfg(feature = "window")]
#[test]
fn a_failed_entry_scene_is_told_and_the_window_stays() {
    use self::window::{body_models, run_of, until_tick, window};

    let folder = Folder::new();
    scene_with(&folder, "assets/none.gltf");
    let mut run = run_project(folder.path(), |project| {
        project.load_in_background();
    })
    .unwrap();
    // The overlay gives a run its log tail; without that feature the test does.
    let tail = run.tail.get_or_insert_with(|| {
        std::sync::Arc::new(atlas_core::LogTail::new(crate::report::LOG_LINES))
    });
    let tail = std::sync::Arc::clone(tail);
    let (mut window_loop, mut driver) = window(run);
    until_tick(&mut window_loop, &mut driver);
    for _ in 0..3 {
        driver.step(&mut window_loop, Duration::from_millis(100));
    }
    assert!(window_loop.take_failure().is_none());
    assert!(!window_loop.stats().closed);
    let lines = tail.lines();
    let told: Vec<_> = lines
        .iter()
        .filter(|l| l.message.contains("assets/none.gltf"))
        .collect();
    assert_eq!(told.len(), 1, "{lines:?}");
    assert_eq!(told[0].level, atlas_core::Severity::Warning);
    assert!(told[0].code.starts_with("ATL-"), "{:?}", told[0]);
    assert_eq!(body_models(&mut window_loop), 0);
    let run = run_of(&mut window_loop);
    let body = entity(run, "ent_bodyone");
    assert_eq!(
        shapes(run, body),
        [Shape::Cuboid],
        "the marker of a missing model"
    );
}

/// Writes the prefab `crate` of `folder`: one entity whose `Mesh` is `assets/body.gltf`.
fn prefab(folder: &Folder) {
    std::fs::create_dir_all(folder.path().join("prefabs")).unwrap();
    std::fs::write(
        folder.path().join("prefabs/crate.atl"),
        "//! atlas prefab 1\n{ entities: [ { id: \"ent_bodyone\", transform: { position: [0.0, 0.0, 0.0] }, \
         Mesh: { path: \"assets/body.gltf\", texture: \"\", color: [] } } ] }\n",
    )
    .unwrap();
}

/// Makes an entity with the prefab's `Mesh`, as a spawn of the prefab does.
fn spawn(run: &mut ProjectRun) -> Entity {
    let mesh = Mesh {
        path: "assets/body.gltf".to_owned(),
        ..Mesh::default()
    };
    let place = LocalTransform::default();
    run.host.sim_mut().world.spawn((place, mesh)).unwrap()
}

#[test]
fn a_preloaded_prefab_spawns_without_a_load() {
    let folder = Folder::new();
    write_model(folder.path(), "body", 16, 8, false);
    prefab(&folder);
    let background = |project: &mut crate::Project| {
        project.load_in_background();
    };
    let mut run = run_project(folder.path(), background).unwrap();
    let mut other = run_project(folder.path(), background).unwrap();
    run.preload("crate");
    assert_eq!(run.loading(), (1, 0), "the model loads before any spawn");
    let start = Instant::now();
    let mut ticks = 0;
    while run.loading() != (0, 0) {
        assert!(start.elapsed() < HANG, "the preload never ended");
        run.step().unwrap();
        ticks += 1;
        std::thread::yield_now();
    }
    for _ in 0..ticks {
        other.step().unwrap();
    }
    let made = spawn(&mut run);
    spawn(&mut other);
    run.step().unwrap();
    other.step().unwrap();
    assert_eq!(
        models(&shapes(&run, made)),
        2,
        "drawn on the frame of its spawn"
    );
    assert_eq!(run.loading(), (0, 0));
    assert_eq!(
        run.report().unwrap().hash,
        other.report().unwrap().hash,
        "preload leaves the state as it was"
    );
    run.preload("none");
    let lines = run.diagnostic_lines().unwrap();
    assert!(
        lines
            .iter()
            .any(|l| l.contains("`none`") && l.contains("warning") && l.contains("ATL-SCENE-0003")),
        "{lines:?}"
    );
}

#[test]
fn steps_asked_while_the_entry_scene_loads_run_once_it_is_there() {
    use crate::ViewSource as _;
    let folder = Folder::new();
    write_model(folder.path(), "body", 16, 8, false);
    std::fs::write(
        folder.path().join("scenes/main.atl"),
        "//! atlas scene 1\n{ entities: [ { id: \"ent_bodyone\", transform: { position: [0.0, 0.0, 0.0] }, \
         Mesh: { path: \"assets/body.gltf\", texture: \"\", color: [] } } ] }\n",
    )
    .unwrap();
    let (go, gate) = std::sync::mpsc::channel::<()>();
    let gate = std::sync::Mutex::new(gate);
    let hook: atlas_scene_render::Hook = std::sync::Arc::new(move |step| {
        if let atlas_scene_render::Step::Read(_) = step {
            let _ = gate.lock().unwrap().recv_timeout(HANG);
        }
    });
    let run = run_project(folder.path(), move |p| {
        p.load_in_background().set_load_hook(hook.clone());
    })
    .unwrap();
    let mut source = crate::ProjectSource::new(run).unwrap();
    let input = atlas_platform::InputState::default();
    assert!(source.run().scene_loading(), "the read waits for the gate");
    let held = crate::view_run::loading_frame(&mut source, 2, &input);
    assert!(held.is_some(), "a frame of the load");
    assert_eq!(source.run_mut().report().unwrap().ticks, 0, "no tick yet");
    go.send(()).unwrap();
    let start = Instant::now();
    while source.run().scene_loading() {
        assert!(start.elapsed() < HANG, "the entry scene never loaded");
        let _ = crate::view_run::loading_frame(&mut source, 0, &input);
        std::thread::yield_now();
    }
    source.paused_view(Duration::ZERO, 0, &input).unwrap();
    assert_eq!(
        source.run_mut().report().unwrap().ticks,
        2,
        "the two steps asked during the load"
    );
}

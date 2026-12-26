//! Physics in a running project: scene bodies that fall and rest, poses written back before
//! propagation, bodies that follow spawns and despawns, the save and restore of the physics
//! state, the same hash on every thread count, and characters walked by recorded input over
//! stairs, a steep slope and a moving platform.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_ecs::Entity;
use atlas_math::{Quat, Vec3};
use atlas_platform::{ButtonState, InputState, Key, PlatformEvent};
use atlas_scene::{LocalTransform, WorldMatrix, PROPAGATE_SYSTEM};
use atlas_sim::System;

use crate::physics::{CharacterController, Collider, RigidBody, CHARACTER_SYSTEM, PHYSICS_SYSTEM};
use crate::project::{run_project, Project, ProjectRun, SceneId};

/// A temporary project folder, removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(scene: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("atlas-runtime-physics-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        std::fs::write(
            dir.join("project.atl"),
            "//! atlas project 1\n{ name: \"level\", engine_api: \"0.1..0.2\", trust: \"full\", \
             entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
        )
        .unwrap();
        std::fs::write(dir.join("settings.atl"), "//! atlas settings 1\n{}\n").unwrap();
        std::fs::write(dir.join("scenes/main.atl"), scene).unwrap();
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

fn v3(v: Vec3) -> String {
    format!("{{ x: {:?}, y: {:?}, z: {:?} }}", v.x, v.y, v.z)
}

fn transform(position: Vec3, rotation: Quat) -> String {
    format!(
        "transform: {{ position: [{:?}, {:?}, {:?}], rotation: [{:?}, {:?}, {:?}, {:?}] }}",
        position.x, position.y, position.z, rotation.x, rotation.y, rotation.z, rotation.w
    )
}

/// A box body entity.
fn body(id: &str, kind: &str, position: Vec3, rotation: Quat, half: Vec3) -> String {
    format!(
        "    {{ id: \"{id}\", {}, RigidBody: {{ kind: \"{kind}\", ccd: false }}, \
         Collider: {{ shape: \"box\", half_extents: {}, radius: 0.0, half_height: 0.0, boxes: [], \
         friction: 0.5, restitution: 0.0, density: 1000.0 }} }},\n",
        transform(position, rotation),
        v3(half)
    )
}

/// A character standing at `position`.
fn character(id: &str, position: Vec3) -> String {
    format!(
        "    {{ id: \"{id}\", {}, CharacterController: {{ radius: 0.3, half_height: 0.6, \
         skin: 0.02, max_step: 0.35, max_slope: 45.0, snap: 0.3, speed: 2.0, jump_speed: 5.0, \
         gravity: 9.81, up: {{ x: 0.0, y: 1.0, z: 0.0 }} }} }},\n",
        transform(position, Quat::IDENTITY)
    )
}

fn scene(entities: &str) -> String {
    format!("//! atlas scene 1\n{{\n  entities: [\n{entities}  ],\n}}\n")
}

/// Where the centre of a standing character of the scenes is above a floor at `floor`.
fn standing(floor: f64) -> f64 {
    floor + 0.6 + 0.3 + 0.02
}

const PILE: [[f64; 3]; 6] = [
    [8.0, 0.55, 8.0],
    [9.05, 0.6, 8.02],
    [10.1, 0.65, 8.0],
    [8.5, 1.7, 8.01],
    [9.55, 1.75, 8.0],
    [9.0, 2.9, 8.03],
];

fn floor() -> String {
    body(
        "ent_floor",
        "static",
        Vec3::new(0.0, -0.5, 0.0),
        Quat::IDENTITY,
        Vec3::new(20.0, 0.5, 20.0),
    )
}

fn pile() -> String {
    let mut out = String::new();
    for (i, p) in PILE.iter().enumerate() {
        out.push_str(&body(
            &format!("ent_boxes{i}"),
            "dynamic",
            Vec3::from_array(*p),
            Quat::IDENTITY,
            Vec3::splat(0.5),
        ));
    }
    out
}

/// The level of the proof: a floor, a pile of boxes, four stairs, a 60 degree slope, a moving
/// platform and three characters in front of them.
fn level() -> String {
    let mut out = floor();
    out.push_str(&pile());
    for i in 0..4u8 {
        let top = 0.25 * f64::from(i + 1);
        let depth = if i == 3 { 2.0 } else { 0.2 };
        let z = -1.0 - 0.4 * f64::from(i) - depth;
        out.push_str(&body(
            &format!("ent_stairs{i}"),
            "static",
            Vec3::new(0.0, top / 2.0, z),
            Quat::IDENTITY,
            Vec3::new(1.0, top / 2.0, depth),
        ));
    }
    // A 60 degree slope at x = 3 whose low edge lies on the floor at z = -1, rising to -z.
    let rotation = Quat::from_rotation_x(60.0_f64.to_radians());
    let half = Vec3::new(1.5, 0.1, 4.0);
    let face = Vec3::new(3.0, 0.0, -1.0) - (rotation * Vec3::Z) * 3.5;
    out.push_str(&body(
        "ent_slope",
        "static",
        face - (rotation * Vec3::Y) * half.y,
        rotation,
        half,
    ));
    out.push_str(&body(
        "ent_platform",
        "kinematic",
        Vec3::new(-4.0, 0.3, -2.0),
        Quat::IDENTITY,
        Vec3::new(1.5, 0.1, 3.0),
    ));
    out.push_str(&character(
        "ent_climber",
        Vec3::new(0.0, standing(0.0), 0.0),
    ));
    out.push_str(&character(
        "ent_blocked",
        Vec3::new(3.0, standing(0.0), 0.0),
    ));
    out.push_str(&character("ent_rider", Vec3::new(-4.0, standing(0.4), 0.0)));
    scene(&out)
}

/// Where the platform of the level is at `tick`: it slides along +x at half a metre a second.
fn platform_x(tick: u64) -> f64 {
    -4.0 + 0.5 * tick as f64 / 60.0
}

/// The project of the level: one system moves the platform from the tick.
fn level_setup(project: &mut Project) {
    project.add(System::new("platform", |ctx| {
        let x = platform_x(ctx.tick);
        ctx.world
            .for_each::<(&SceneId, &mut LocalTransform)>(|_, (id, local)| {
                if id.0 == "ent_platform" {
                    local.0.translation.x = x;
                }
            })
    }));
}

fn run_level(folder: &Folder, threads: usize) -> ProjectRun {
    run_project(folder.path(), |p| {
        p.threads(threads);
        level_setup(p);
    })
    .unwrap()
}

fn key(key: Key, state: ButtonState) -> PlatformEvent {
    PlatformEvent::Key {
        key,
        state,
        repeat: false,
    }
}

/// Runs `ticks` ticks from the run's current tick, applying the events of `script` at their
/// tick.
fn play(run: &mut ProjectRun, raw: &mut InputState, ticks: u64, script: &[(u64, PlatformEvent)]) {
    for _ in 0..ticks {
        let tick = run.ticks();
        raw.begin_frame();
        for (_, event) in script.iter().filter(|(t, _)| *t == tick) {
            raw.apply(event);
        }
        run.feed(raw);
        run.step().unwrap();
    }
}

/// W held from tick 0 to tick 90.
fn forward() -> Vec<(u64, PlatformEvent)> {
    vec![
        (0, key(Key::Char('W'), ButtonState::Pressed)),
        (90, key(Key::Char('W'), ButtonState::Released)),
    ]
}

fn entity(run: &mut ProjectRun, id: &str) -> Entity {
    let mut found = None;
    run.host
        .sim_mut()
        .world
        .for_each::<(&SceneId,)>(|entity, (scene_id,)| {
            if scene_id.0 == id {
                found = Some(entity);
            }
        })
        .unwrap();
    found.unwrap()
}

fn position(run: &mut ProjectRun, id: &str) -> Vec3 {
    let at = run
        .places()
        .unwrap()
        .into_iter()
        .find(|(name, _)| name == id)
        .unwrap()
        .1;
    Vec3::from_array(at)
}

fn bodies(run: &ProjectRun) -> usize {
    run.physics().unwrap().bodies()
}

#[test]
fn scene_rigid_bodies_fall_and_rest_in_a_run() {
    let mut text = floor();
    text.push_str(&pile());
    let folder = Folder::new(&scene(&text));
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    assert_eq!(
        run.systems(),
        0,
        "physics is the engine's, not the project's"
    );
    for _ in 0..300 {
        run.step().unwrap();
    }
    assert_eq!(bodies(&run), 7);
    let shown = format!("{:?}", run.physics().unwrap());
    assert!(
        shown.contains("rapier") && shown.contains("bodies: 7"),
        "{shown}"
    );
    for (i, start) in PILE.iter().enumerate() {
        let id = format!("ent_boxes{i}");
        let at = position(&mut run, &id);
        assert!(at.y < start[1], "{id} fell: {at:?}");
        assert!(at.y > 0.45, "{id} rests above the floor: {at:?}");
        let e = entity(&mut run, &id);
        let physics = run.physics().unwrap();
        let state = physics.backend().body(physics.body_of(e).unwrap()).unwrap();
        assert!(
            state.linear_velocity.length() < 0.05,
            "{id} is at rest: {state:?}"
        );
    }
    assert!(
        (position(&mut run, "ent_floor").y + 0.5).abs() < 1e-12,
        "the floor does not move"
    );
}

#[test]
fn poses_write_back_to_transforms_before_propagation() {
    let mut text = floor();
    text.push_str(&body(
        "ent_cube1",
        "dynamic",
        Vec3::new(0.0, 3.0, 0.0),
        Quat::IDENTITY,
        Vec3::splat(0.5),
    ));
    let folder = Folder::new(&scene(&text));
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    let order = run.system_order().unwrap();
    let at = |name: &str| order.iter().position(|n| n == name).unwrap();
    assert!(at(PHYSICS_SYSTEM) < at(CHARACTER_SYSTEM), "{order:?}");
    assert!(at(CHARACTER_SYSTEM) < at(PROPAGATE_SYSTEM), "{order:?}");
    for tick in 1..=30 {
        run.step().unwrap();
        let e = entity(&mut run, "ent_cube1");
        let physics = run.physics().unwrap();
        let pose = physics.backend().body(physics.body_of(e).unwrap()).unwrap();
        let world = &run.host.sim().world;
        let local = world.get::<LocalTransform>(e).unwrap().0;
        let matrix = world.get::<WorldMatrix>(e).unwrap().0;
        assert_eq!(physics.entity_of(physics.body_of(e).unwrap()), Some(e));
        assert_eq!(local.translation, pose.position, "tick {tick}");
        assert_eq!(local.rotation, pose.rotation, "tick {tick}");
        assert_eq!(
            matrix.w_axis.truncate(),
            pose.position,
            "tick {tick}: the world matrix of the same tick"
        );
    }
    assert!(position(&mut run, "ent_cube1").y < 3.0 - 0.5, "it falls");
}

#[test]
fn a_scene_without_bodies_runs_no_physics_system() {
    let folder = Folder::new(&scene(
        "    { id: \"ent_alone\", transform: { position: [0.0, 1.0, 0.0] } },\n",
    ));
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    assert!(run.physics().is_none());
    let order = run.system_order().unwrap();
    assert!(!order.iter().any(|n| n == PHYSICS_SYSTEM), "{order:?}");
    assert!(run.save_physics().unwrap().is_none());
}

#[test]
fn bodies_spawned_and_despawned_during_a_run_follow() {
    let folder = Folder::new(&scene(&floor()));
    let mut run = run_project(folder.path(), |p| {
        p.add(System::new("dropper", |ctx| {
            if ctx.tick == 10 {
                ctx.commands.spawn((
                    SceneId("ent_dropped".to_owned()),
                    LocalTransform(atlas_math::Transform {
                        translation: Vec3::new(0.0, 3.0, 0.0),
                        ..atlas_math::Transform::default()
                    }),
                    RigidBody {
                        kind: "dynamic".to_owned(),
                        ccd: false,
                        ..RigidBody::default()
                    },
                    Collider {
                        shape: "sphere".to_owned(),
                        radius: 0.5,
                        ..Collider::default()
                    },
                ));
            }
            if ctx.tick == 100 {
                let mut gone = Vec::new();
                ctx.world.for_each::<(&SceneId,)>(|e, (id,)| {
                    if id.0 == "ent_dropped" {
                        gone.push(e);
                    }
                })?;
                for e in gone {
                    ctx.commands.despawn(e);
                }
            }
            Ok(())
        }));
    })
    .unwrap();
    for _ in 0..10 {
        run.step().unwrap();
    }
    assert_eq!(bodies(&run), 1, "the floor");
    run.step().unwrap();
    assert_eq!(
        bodies(&run),
        2,
        "the spawned ball has a body in its own tick"
    );
    for _ in 0..60 {
        run.step().unwrap();
    }
    let dropped = position(&mut run, "ent_dropped");
    assert!(dropped.y < 2.0 && dropped.y > 0.45, "{dropped:?}");
    for _ in 71..101 {
        run.step().unwrap();
    }
    assert_eq!(bodies(&run), 1, "the despawned ball's body is removed");
    run.step().unwrap();
    assert!(run.diagnostic_lines().unwrap().is_empty());
}

#[test]
fn controller_walks_with_recorded_wasd() {
    let folder = Folder::new(&level());
    let mut run = run_level(&folder, 1);
    run.record();
    let mut raw = InputState::default();
    play(&mut run, &mut raw, 120, &forward());
    let climber = position(&mut run, "ent_climber");
    assert!(
        (climber.y - standing(1.0)).abs() < 0.05,
        "climbed the four steps: {climber:?}"
    );
    assert!(climber.z < -2.3, "{climber:?}");
    let blocked = position(&mut run, "ent_blocked");
    assert!(
        blocked.y < standing(0.0) + 0.15,
        "stopped at the steep slope: {blocked:?}"
    );
    assert!(blocked.z > -1.3, "{blocked:?}");
    let rider = position(&mut run, "ent_rider");
    assert!(
        (rider.x - platform_x(119)).abs() < 1e-6,
        "rides the platform: {rider:?}"
    );
    assert!(rider.z < -2.5, "and walks on it: {rider:?}");
    assert!((rider.y - standing(0.4)).abs() < 0.01, "{rider:?}");
    let e = entity(&mut run, "ent_rider");
    let state = *run.physics().unwrap().character(e).unwrap();
    assert!(state.grounded(), "{state:?}");
    assert!((state.position - rider).length() < 1e-9, "{state:?}");
    assert!(run.diagnostic_lines().unwrap().is_empty());
    // The recording replays to the same world and the same physics state.
    let report = run.report().unwrap();
    let hash = run.physics_hash().unwrap();
    let recording = run.take_recording().unwrap();
    let mut replay = run_level(&folder, 1);
    replay.replay(&recording).unwrap();
    play(&mut replay, &mut InputState::default(), 120, &[]);
    assert_eq!(replay.report().unwrap(), report);
    assert_eq!(replay.physics_hash(), Some(hash));
}

#[test]
fn run_hash_same_at_1_2_4_8_threads_with_physics() {
    let folder = Folder::new(&level());
    let mut results = Vec::new();
    for threads in [1, 2, 4, 8] {
        let mut run = run_level(&folder, threads);
        play(&mut run, &mut InputState::default(), 120, &forward());
        results.push((threads, run.report().unwrap(), run.physics_hash().unwrap()));
    }
    for (threads, report, hash) in &results[1..] {
        assert_eq!(*report, results[0].1, "{threads} threads");
        assert_eq!(*hash, results[0].2, "{threads} threads");
    }
}

#[test]
fn physics_state_survives_save_restore_and_replay_same_hash() {
    let folder = Folder::new(&level());
    // Run A: idle for a second, the state saved, then W for a second.
    let mut run_a = run_level(&folder, 1);
    run_a.record();
    let mut raw = InputState::default();
    play(&mut run_a, &mut raw, 60, &[]);
    let saved = run_a.save_physics().unwrap().unwrap();
    assert_eq!(saved.tick(), 60);
    let at_save = run_a.physics_hash().unwrap();
    let hold_w = [(60, key(Key::Char('W'), ButtonState::Pressed))];
    play(&mut run_a, &mut raw, 60, &hold_w);
    let report = run_a.report().unwrap();
    let hash = run_a.physics_hash().unwrap();
    // Run B walks right for a second, so its characters and their bodies are elsewhere ...
    let mut run_b = run_level(&folder, 1);
    let mut raw_b = InputState::default();
    let hold_d = [(0, key(Key::Char('D'), ButtonState::Pressed))];
    play(&mut run_b, &mut raw_b, 60, &hold_d);
    assert_ne!(run_b.physics_hash(), Some(at_save), "B went elsewhere");
    // ... then A's state is restored into it and the same second of W follows.
    run_b.restore_physics(&saved).unwrap();
    assert_eq!(run_b.physics_hash(), Some(at_save));
    let then = [
        (60, key(Key::Char('D'), ButtonState::Released)),
        (60, key(Key::Char('W'), ButtonState::Pressed)),
    ];
    play(&mut run_b, &mut raw_b, 60, &then);
    assert_eq!(run_b.report().unwrap(), report, "the same world");
    assert_eq!(run_b.physics_hash(), Some(hash), "the same physics state");
    // The saved state restores twice to the same result, and the recording replays from tick 0.
    let mut run_c = run_level(&folder, 1);
    run_c.replay(&run_a.take_recording().unwrap()).unwrap();
    play(&mut run_c, &mut InputState::default(), 120, &[]);
    assert_eq!(run_c.report().unwrap(), report);
    assert_eq!(run_c.physics_hash(), Some(hash));
    run_c.restore_physics(&saved).unwrap();
    assert_eq!(run_c.physics_hash(), Some(at_save));
}

#[test]
fn a_bad_body_is_a_diagnostic_naming_the_entity_once() {
    let mut text = floor();
    text.push_str(&body(
        "ent_badbody",
        "floating",
        Vec3::new(0.0, 1.0, 0.0),
        Quat::IDENTITY,
        Vec3::splat(0.5),
    ));
    let folder = Folder::new(&scene(&text));
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    for _ in 0..3 {
        run.step().unwrap();
    }
    let lines = run.diagnostic_lines().unwrap();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("system physics.step"), "{lines:?}");
    assert!(lines[0].contains("entity ent_badbody"), "{lines:?}");
    assert!(lines[0].contains("floating"), "{lines:?}");
    assert_eq!(bodies(&run), 1, "the floor only");
}

#[test]
fn components_give_the_backend_their_own_values() {
    let collider = Collider {
        friction: 0.1,
        restitution: 0.7,
        density: 50.0,
        ..Collider::default()
    };
    let material = crate::physics::collider_material(&collider);
    assert!((material.friction - 0.1).abs() < 1e-12, "{material:?}");
    assert!((material.restitution - 0.7).abs() < 1e-12, "{material:?}");
    assert!((material.density - 50.0).abs() < 1e-12, "{material:?}");
    let character = CharacterController {
        radius: 0.4,
        half_height: 0.8,
        skin: 0.03,
        max_step: 0.2,
        max_slope: 30.0,
        snap: 0.1,
        speed: 1.0,
        jump_speed: 2.0,
        gravity: 3.0,
        fall_multiplier: 1.5,
        up: Vec3::X,
        mass: 90.0,
        push_strength: 40.0,
        depenetration_speed: 2.5,
    };
    let s = crate::physics::character_settings(&character);
    assert!((s.max_slope - 30.0_f64.to_radians()).abs() < 1e-12, "{s:?}");
    assert!(
        [
            s.radius,
            s.half_height,
            s.skin,
            s.max_step,
            s.snap,
            s.gravity,
            s.fall_multiplier,
            s.mass,
            s.push_strength,
            s.depenetration_speed
        ]
        .iter()
        .zip([0.4, 0.8, 0.03, 0.2, 0.1, 3.0, 1.5, 90.0, 40.0, 2.5])
        .all(|(a, b)| (a - b).abs() < 1e-12),
        "{s:?}"
    );
    assert_eq!(s.up, Vec3::X);
}

/// A run of one dynamic box at height 10 with no floor, the settings text `settings`.
fn falling(settings: &str) -> atlas_core::Result<ProjectRun> {
    let folder = Folder::new(&scene(&body(
        "ent_faller",
        "dynamic",
        Vec3::new(0.0, 10.0, 0.0),
        Quat::IDENTITY,
        Vec3::splat(0.5),
    )));
    std::fs::write(folder.path().join("settings.atl"), settings).unwrap();
    run_project(folder.path(), |_| {})
}

#[test]
fn physics_gravity_setting_changes_a_fall() {
    let mut earth = falling("//! atlas settings 1\n{}\n").unwrap();
    let mut moon = falling(
        "//! atlas settings 1\n{ physics: { backend: \"rapier\", gravity: [0.5, -1.62, 0] } }\n",
    )
    .unwrap();
    for _ in 0..60 {
        earth.step().unwrap();
        moon.step().unwrap();
    }
    // One second of free fall: about g / 2 metres (the step integrates, so not exactly).
    let drop = |run: &mut ProjectRun| 10.0 - position(run, "ent_faller").y;
    let (on_earth, on_moon) = (drop(&mut earth), drop(&mut moon));
    assert!(
        (on_earth - 9.81 / 2.0).abs() < 0.2,
        "the default -9.81 on Y: {on_earth}"
    );
    assert!(
        (on_moon - 1.62 / 2.0).abs() < 0.05,
        "the setting: {on_moon}"
    );
    let side = position(&mut moon, "ent_faller").x;
    assert!((side - 0.25).abs() < 0.02, "gravity is a vector: {side}");
    assert!(position(&mut earth, "ent_faller").x.abs() < 1e-12);
}

#[test]
fn a_run_uses_the_project_solver_settings() {
    let project = atlas_project::physics_settings_of(
        "settings.atl",
        "//! atlas settings 1\n{ physics: { substeps: 3, contact_hertz: 45.0, \
         depenetration_speed: 1.5, deep_contact: 0.0 } }\n",
    )
    .unwrap();
    let settings = crate::physics::world_settings(&project, 0.25).unwrap();
    let s = settings.solver;
    assert_eq!(s.substeps, 3);
    assert!((s.contact_hertz - 45.0).abs() < 1e-12, "{s:?}");
    assert!((s.depenetration_speed - 1.5).abs() < 1e-12, "{s:?}");
    assert_eq!(s.deep_contact, None, "0 pushes at every point");
    assert!((settings.dt - 0.25).abs() < 1e-12);
    let defaults = crate::physics::world_settings(&atlas_project::ProjectPhysics::default(), 0.25)
        .unwrap()
        .solver;
    let backend = atlas_physics::SolverSettings::default();
    assert_eq!(defaults.substeps, backend.substeps);
    assert!((defaults.contact_hertz - backend.contact_hertz).abs() < 1e-12);
    assert!((defaults.depenetration_speed - backend.depenetration_speed).abs() < 1e-12);
    assert_eq!(defaults.deep_contact, backend.deep_contact);
    // A run with fewer substeps and softer contacts steps a resting box differently.
    let hashes = |settings: &str| {
        let mut text = floor();
        text.push_str(&body(
            "ent_restbox",
            "dynamic",
            Vec3::new(0.0, 0.6, 0.0),
            Quat::IDENTITY,
            Vec3::splat(0.5),
        ));
        let folder = Folder::new(&scene(&text));
        std::fs::write(folder.path().join("settings.atl"), settings).unwrap();
        let mut run = run_project(folder.path(), |_| {}).unwrap();
        (0..30)
            .map(|_| {
                run.step().unwrap();
                run.physics_hash().unwrap()
            })
            .collect::<Vec<u64>>()
    };
    assert_ne!(
        hashes("//! atlas settings 1\n{}\n"),
        hashes("//! atlas settings 1\n{ physics: { substeps: 2, contact_hertz: 20.0 } }\n"),
    );
}

#[test]
fn physics_backend_setting_accepts_rapier_and_refuses_unknown() {
    let mut run = falling("//! atlas settings 1\n{ physics: { backend: \"rapier\" } }\n").unwrap();
    run.step().unwrap();
    assert!(format!("{:?}", run.physics().unwrap()).contains("rapier"));
    let error = falling("//! atlas settings 1\n{ physics: { backend: \"jolt\" } }\n").unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PROJECT-0025", "{error}");
    let shown = error.to_string();
    assert!(
        shown.contains("physics.backend") && shown.contains("jolt"),
        "{shown}"
    );
}

#[test]
fn a_bad_body_kind_has_its_own_code() {
    let mut text = floor();
    text.push_str(&body(
        "ent_badbody",
        "floating",
        Vec3::new(0.0, 1.0, 0.0),
        Quat::IDENTITY,
        Vec3::splat(0.5),
    ));
    let folder = Folder::new(&scene(&text));
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    run.step().unwrap();
    let lines = run.diagnostic_lines().unwrap();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("ATL-PHYS-0006"), "{lines:?}");
    assert!(!lines[0].contains("ATL-PHYS-0002"), "{lines:?}");
    assert!(lines[0].contains("static, dynamic, kinematic"), "{lines:?}");

    // A collider shape that is not one of the four has the same code.
    let shape = Collider {
        shape: "cone".to_owned(),
        ..Collider::default()
    };
    let error = crate::physics::collider_shape(&shape).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PHYS-0006", "{error}");
    assert!(error.to_string().contains("cone"), "{error}");
}

#[test]
fn scene_physics_defaults_are_the_backend_defaults() {
    let same = |a: &[f64], b: &[f64]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-12);
    let material = crate::physics::collider_material(&Collider::default());
    let backend = atlas_physics::Material::default();
    assert!(same(
        &[material.friction, material.restitution, material.density],
        &[backend.friction, backend.restitution, backend.density]
    ));
    let s = crate::physics::character_settings(&CharacterController::default());
    let backend = atlas_physics::CharacterSettings::default();
    assert!(same(
        &[
            s.radius,
            s.half_height,
            s.skin,
            s.max_step,
            s.max_slope,
            s.snap,
            s.gravity,
            s.fall_multiplier,
            s.mass,
            s.push_strength,
            s.depenetration_speed
        ],
        &[
            backend.radius,
            backend.half_height,
            backend.skin,
            backend.max_step,
            backend.max_slope,
            backend.snap,
            backend.gravity,
            backend.fall_multiplier,
            backend.mass,
            backend.push_strength,
            backend.depenetration_speed
        ]
    ));
    assert_eq!(s.up, backend.up);
}

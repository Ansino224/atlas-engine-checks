//! The character pushes boxes in a running project (PH-8 of the physics plan): a character
//! walking into a light dynamic box pushes it in the tick it meets it, a heavy one does not move,
//! a box on a layer the character's own ignores is walked through and never pushed, and the
//! run is the same at 1 and 4 threads, after a restore and in a replay.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_math::Vec3;
use atlas_platform::{ButtonState, InputState, Key, PlatformEvent};
use atlas_scene::LocalTransform;

use crate::project::{run_project, ProjectRun, SceneId};

/// A temporary project folder with a settings text, removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(scene: &str, settings: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("atlas-runtime-push-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        std::fs::write(
            dir.join("project.atl"),
            "//! atlas project 1\n{ name: \"level\", engine_api: \"0.1..0.2\", trust: \"full\", \
             entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("settings.atl"),
            format!("//! atlas settings 1\n{settings}\n"),
        )
        .unwrap();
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

/// Layer 1 (`ghost`) is ignored by layer 2 (`mover`).
const LAYERS: &str = "{ collision: { layer_names: \"solid, ghost, mover\", \
     response: \"mover:ghost=ignore\" } }";

/// Where a standing character's centre is above a floor at height 0.
const STANDING: f64 = 0.6 + 0.3 + 0.02; // fixed: the capsule of `CHARACTER` plus its skin

const CHARACTER: &str = "CharacterController: { radius: 0.3, half_height: 0.6, skin: 0.02, \
     max_step: 0.35, max_slope: 45.0, snap: 0.3, speed: 2.0, jump_speed: 5.0, gravity: 9.81, \
     up: { x: 0.0, y: 1.0, z: 0.0 } }";

/// An entity line of the scene.
fn entity_line(id: &str, position: Vec3, components: &[&str]) -> String {
    let mut fields = vec![
        format!("id: \"{id}\""),
        format!(
            "transform: {{ position: [{:?}, {:?}, {:?}] }}",
            position.x, position.y, position.z
        ),
    ];
    fields.extend(components.iter().map(|c| (*c).to_owned()));
    format!("    {{ {} }},\n", fields.join(", "))
}

/// `RigidBody` and `Collider` of a box of half size `half` and `density`.
fn body_box(kind: &str, half: f64, density: f64) -> String {
    format!(
        "RigidBody: {{ kind: \"{kind}\", ccd: false }}, Collider: {{ shape: \"box\", \
         half_extents: {{ x: {half:?}, y: {half:?}, z: {half:?} }}, radius: 0.0, \
         half_height: 0.0, boxes: [], friction: 0.5, restitution: 0.0, density: {density:?} }}"
    )
}

fn layers(on: &str) -> String {
    format!("CollisionLayers: {{ layers: \"{on}\", mask: \"\", contact_events: false }}")
}

/// A floor; three lanes along -z, each a walker and a box 1 m ahead of it: a 1 kg box, a
/// 1 000 kg box, and a 1 kg box on the `ghost` layer with a walker on `mover`.
fn lanes() -> String {
    let mut text = entity_line(
        "ent_floor",
        Vec3::new(0.0, -0.5, 0.0),
        &[&body_box("static", 20.0, 1000.0).replace(
            "half_extents: { x: 20.0, y: 20.0, z: 20.0 }",
            "half_extents: { x: 20.0, y: 0.5, z: 20.0 }",
        )],
    );
    let light = body_box("dynamic", 0.25, 8.0);
    let heavy = body_box("dynamic", 0.25, 8000.0);
    let (ghost, mover) = (layers("ghost"), layers("mover"));
    for (lane, x, cargo, walker) in [
        ("light", 0.0, vec![light.as_str()], vec![CHARACTER]),
        ("heavy", 3.0, vec![heavy.as_str()], vec![CHARACTER]),
        (
            "ghost",
            -3.0,
            vec![light.as_str(), ghost.as_str()],
            vec![CHARACTER, mover.as_str()],
        ),
    ] {
        text.push_str(&entity_line(
            &format!("ent_box{lane}"),
            Vec3::new(x, 0.25, -1.0),
            &cargo,
        ));
        text.push_str(&entity_line(
            &format!("ent_walk{lane}"),
            Vec3::new(x, STANDING, 0.0),
            &walker,
        ));
    }
    format!("//! atlas scene 1\n{{\n  entities: [\n{text}  ],\n}}\n")
}

fn position(run: &mut ProjectRun, id: &str) -> Vec3 {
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
    run.host
        .sim()
        .world
        .get::<LocalTransform>(found.unwrap())
        .unwrap()
        .0
        .translation
}

/// Steps `ticks` ticks, walking forward (W held) from tick 10, and gives the physics hash of
/// every tick.
fn play(run: &mut ProjectRun, raw: &mut InputState, ticks: u64) -> Vec<u64> {
    let mut out = Vec::new();
    for _ in 0..ticks {
        let tick = run.ticks();
        raw.begin_frame();
        if tick == 10 {
            raw.apply(&PlatformEvent::Key {
                key: Key::Char('W'),
                state: ButtonState::Pressed,
                repeat: false,
            });
        }
        run.feed(raw);
        run.step().unwrap();
        out.push(run.physics_hash().unwrap());
    }
    out
}

fn run_lanes(folder: &Folder, threads: usize) -> ProjectRun {
    run_project(folder.path(), |p| {
        p.threads(threads);
    })
    .unwrap()
}

#[test]
fn a_character_pushes_a_light_box_and_not_a_heavy_one() {
    let folder = Folder::new(&lanes(), LAYERS);
    let mut run = run_lanes(&folder, 1);
    let mut raw = InputState::default();
    let _ = play(&mut run, &mut raw, 10);
    let start = ["light", "heavy", "ghost"].map(|l| position(&mut run, &format!("ent_box{l}")));
    let _ = play(&mut run, &mut raw, 110);
    let light = position(&mut run, "ent_boxlight");
    assert!(light.z < start[0].z - 1.5, "pushed ahead: {light:?}");
    assert!(position(&mut run, "ent_walklight").z < -1.5);
    let heavy = position(&mut run, "ent_boxheavy") - start[1];
    assert!(heavy.length() < 0.01, "1 000 kg barely moves: {heavy:?}");
    assert!(position(&mut run, "ent_walkheavy").z > -1.0 + 0.25);
    // The `mover` walker ignores `ghost`: it walks through the box and never pushes it.
    let ghost = position(&mut run, "ent_boxghost") - start[2];
    assert!(ghost.length() < 0.01, "{ghost:?}");
    assert!(position(&mut run, "ent_walkghost").z < -2.0);
}

#[test]
fn character_push_strength_from_the_scene_reaches_the_controller() {
    // The light lane with a walker that pushes with no force: the box stays where it was and
    // the walker stops at it. An old scene line (no push field) pushes, as the first test shows.
    let weak = CHARACTER.replace(
        "up: { x: 0.0, y: 1.0, z: 0.0 } }",
        "up: { x: 0.0, y: 1.0, z: 0.0 }, mass: 70.0, push_strength: 0.0, \
         depenetration_speed: 5.0 }",
    );
    assert_ne!(weak, CHARACTER);
    let mut text = entity_line(
        "ent_floor",
        Vec3::new(0.0, -0.5, 0.0),
        &[&body_box("static", 20.0, 1000.0).replace(
            "half_extents: { x: 20.0, y: 20.0, z: 20.0 }",
            "half_extents: { x: 20.0, y: 0.5, z: 20.0 }",
        )],
    );
    text.push_str(&entity_line(
        "ent_boxlight",
        Vec3::new(0.0, 0.25, -1.0),
        &[&body_box("dynamic", 0.25, 8.0)],
    ));
    text.push_str(&entity_line(
        "ent_walklight",
        Vec3::new(0.0, STANDING, 0.0),
        &[&weak],
    ));
    let scene = format!("//! atlas scene 1\n{{\n  entities: [\n{text}  ],\n}}\n");
    let folder = Folder::new(&scene, LAYERS);
    let mut run = run_lanes(&folder, 1);
    let mut raw = InputState::default();
    let _ = play(&mut run, &mut raw, 10);
    let start = position(&mut run, "ent_boxlight");
    let _ = play(&mut run, &mut raw, 110);
    let moved = position(&mut run, "ent_boxlight") - start;
    assert!(moved.length() < 0.01, "no strength, no push: {moved:?}");
    assert!(position(&mut run, "ent_walklight").z > -1.0 + 0.25);
}

#[test]
fn pushing_is_the_same_at_1_and_4_threads_after_a_restore_and_in_a_replay() {
    let folder = Folder::new(&lanes(), LAYERS);
    let mut one = run_lanes(&folder, 1);
    one.record();
    let mut raw = InputState::default();
    let mut all = play(&mut one, &mut raw, 40);
    let saved = one.save_physics().unwrap().unwrap();
    let after = play(&mut one, &mut raw, 50);
    all.extend(after.iter().copied());
    let mut four = run_lanes(&folder, 4);
    assert_eq!(
        play(&mut four, &mut InputState::default(), 90),
        all,
        "4 threads"
    );
    // A run restored at tick 40 (the light box already moving) steps the same from there.
    let mut restored = run_lanes(&folder, 1);
    let mut raw = InputState::default();
    let _ = play(&mut restored, &mut raw, 40);
    restored.restore_physics(&saved).unwrap();
    assert_eq!(play(&mut restored, &mut raw, 50), after, "after a restore");
    let mut replay = run_lanes(&folder, 1);
    replay.replay(&one.take_recording().unwrap()).unwrap();
    assert_eq!(
        play(&mut replay, &mut InputState::default(), 90),
        all,
        "a replay"
    );
}

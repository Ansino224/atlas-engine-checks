//! Root motion in a project run (AN-7): the clip of an entity with a `RootMotion` walks and
//! turns it through its `CharacterController`, which still stops at walls; the same world at
//! any thread count, at any frame rate and in a replay; and nothing without the component.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::anim_root::RootMotion;
use atlas_math::{Quat, Vec3};
use atlas_platform::{ButtonState, InputState, Key, PlatformEvent};
use atlas_scene::LocalTransform;

use crate::anim::{Animations, Animator};
use crate::project::{run_project, ProjectRun, SceneId};

/// The skin of `rig.gltf` with three clips of one second: `Stride` (the hip goes 1.5 m along -z
/// at an even speed, starting 0.1 m to the side), `Turn` (a quarter turn to the left in place)
/// and `Stand`.
const WALKER: &str = include_str!("../tests/data/walker.gltf");

/// A stride that becomes a turn after one length, then stands.
const GRAPH: &str = "//! atlas anim_graph 1
{
  states: [ { name: \"go\", clip: \"Stride\", loop: false }, { name: \"turn\", clip: \"Turn\", loop: false }, { name: \"rest\", clip: \"Stand\" } ],
  transitions: [
    { from: \"go\", to: \"turn\", when: [], exit_time: 1.0 },
    { from: \"turn\", to: \"rest\", when: [], exit_time: 1.0 },
  ],
}
";

/// A temporary project, removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(entities: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "atlas-runtime-anim-root-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        for sub in ["scenes", "models", "anims"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        std::fs::write(
            dir.join("project.atl"),
            "//! atlas project 1\n{ name: \"walker\", engine_api: \"0.1..0.2\", trust: \"full\", \
             entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
        )
        .unwrap();
        std::fs::write(dir.join("settings.atl"), "//! atlas settings 1\n{}\n").unwrap();
        std::fs::write(dir.join("models/walker.gltf"), WALKER).unwrap();
        std::fs::write(dir.join("anims/walk.atl"), GRAPH).unwrap();
        let scene = format!("//! atlas scene 1\n{{\n  entities: [\n{entities}  ],\n}}\n");
        std::fs::write(dir.join("scenes/main.atl"), scene).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    /// A run on `threads` threads of the project as data alone: nothing is registered.
    fn run(&self, threads: usize) -> ProjectRun {
        let mut run = run_project(self.path(), |p| {
            p.threads(threads);
        })
        .unwrap();
        assert!(run.diagnostic_lines().unwrap().is_empty());
        run
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A static box.
fn block(id: &str, at: [f64; 3], half: [f64; 3]) -> String {
    format!(
        "    {{ id: \"{id}\", transform: {{ position: {at:?} }}, \
         RigidBody: {{ kind: \"static\", ccd: false }}, \
         Collider: {{ shape: \"box\", half_extents: {{ x: {:?}, y: {:?}, z: {:?} }}, radius: 0.0, \
         half_height: 0.0, boxes: [], friction: 0.5, restitution: 0.0, density: 1000.0 }} }},\n",
        half[0], half[1], half[2]
    )
}

/// A floor whose top is at 0.
fn floor() -> String {
    block("ent_floor", [0.0, -0.5, 0.0], [20.0, 0.5, 20.0])
}

/// A character standing at `x` that plays `plays` (fields of the `Animator`), with the fields
/// `rest` after it.
fn walker(id: &str, x: f64, transform: &str, plays: &str, rest: &str) -> String {
    format!(
        "    {{ id: \"{id}\", transform: {{ position: [{x:?}, 0.92, 0.0]{transform} }}, \
         CharacterController: {{ radius: 0.3, half_height: 0.6, skin: 0.02, max_step: 0.35, \
         max_slope: 45.0, snap: 0.3, speed: 2.0, jump_speed: 5.0, gravity: 9.81, \
         up: {{ x: 0.0, y: 1.0, z: 0.0 }} }}, \
         Animator: {{ skeleton: \"models/walker.gltf\", {plays}, time: 0.0, playing: true, \
         looping: true, pose_hash: 0 }}{rest} }},\n"
    )
}

const STRIDE: &str = "clip: \"Stride\", speed: 1.0";
const DRIVEN: &str = ", RootMotion: { states: \"\" }";

fn entity(run: &mut ProjectRun, id: &str) -> atlas_ecs::Entity {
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

fn place(run: &mut ProjectRun, id: &str) -> (Vec3, Quat) {
    let mut found = None;
    run.host
        .sim_mut()
        .world
        .for_each::<(&SceneId, &LocalTransform)>(|_, (scene_id, local)| {
            if scene_id.0 == id {
                found = Some((local.0.translation, local.0.rotation));
            }
        })
        .unwrap();
    found.unwrap()
}

fn hash(run: &mut ProjectRun, id: &str) -> u64 {
    let mut found = None;
    run.host
        .sim_mut()
        .world
        .for_each::<(&SceneId, &Animator)>(|_, (scene_id, animator)| {
            if scene_id.0 == id {
                found = Some(animator.pose_hash);
            }
        })
        .unwrap();
    found.unwrap()
}

fn steps(run: &mut ProjectRun, n: usize) {
    for _ in 0..n {
        run.step().unwrap();
    }
}

#[track_caller]
fn near(got: Vec3, want: [f64; 3]) {
    let want = Vec3::from_array(want);
    assert!((got - want).length() < 1e-3, "{got:?} against {want:?}");
}

fn yaw(degrees: f64) -> Quat {
    Quat::from_rotation_y(degrees.to_radians())
}

#[track_caller]
fn faces(got: Quat, want: Quat) {
    assert!(got.dot(want).abs() > 1.0 - 1e-9, "{got:?} against {want:?}");
}

/// The proof of AN-8: what `atlas run` and Studio Play do with a project without Rust code.
#[test]
fn a_data_only_project_runs_root_motion() {
    let mut text = floor();
    text.push_str(&walker("ent_hero1", 0.0, "", STRIDE, DRIVEN));
    // Every field has a default, so a scene may leave them out.
    text.push_str(&walker("ent_short1", 3.0, "", STRIDE, ", RootMotion: {}"));
    let folder = Folder::new(&text);
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    steps(&mut run, 60);
    near(place(&mut run, "ent_hero1").0, [0.0, 0.92, -1.5]);
    near(place(&mut run, "ent_short1").0, [3.0, 0.92, -1.5]);
    assert!(run.diagnostic_lines().unwrap().is_empty());
}

/// The hash was recorded before the component was in the engine's list, and again when the
/// colliders gained their surface (PH-14) and for world hash version 6 (EO-2).
#[test]
fn a_scene_without_root_motion_keeps_its_world_hash() {
    let mut text = floor();
    text.push_str(&walker("ent_hero1", 0.0, "", STRIDE, ""));
    let graph = "clip: \"\", graph: \"anims/walk.atl\", speed: 1.0";
    text.push_str(&walker("ent_other1", 3.0, "", graph, ""));
    let folder = Folder::new(&text);
    let mut run = folder.run(1);
    forward(&mut run, 60);
    assert_eq!(run.world_hash().unwrap(), 11_592_821_050_276_649_056);
}

#[test]
fn root_motion_drives_the_controller_and_collides() {
    let mut text = floor();
    text.push_str(&walker("ent_free1", 0.0, "", STRIDE, DRIVEN));
    text.push_str(&walker("ent_walled1", 4.0, "", STRIDE, DRIVEN));
    // A wall whose face is at z = -1: the capsule stops 0.32 m before it.
    text.push_str(&block("ent_wall1", [4.0, 1.0, -1.5], [1.0, 1.0, 0.5]));
    // Turned a quarter to the left and twice the size: it goes along -x, twice as far.
    let turned = format!(
        ", rotation: {:?}, scale: [2.0, 2.0, 2.0]",
        yaw(90.0).to_array()
    );
    text.push_str(&walker("ent_turned1", -4.0, &turned, STRIDE, DRIVEN));
    let folder = Folder::new(&text);
    let mut run = folder.run(1);
    steps(&mut run, 30);
    near(place(&mut run, "ent_free1").0, [0.0, 0.92, -0.75]);
    steps(&mut run, 90);
    // Two seconds of 1.5 m each, across the loop's wrap.
    near(place(&mut run, "ent_free1").0, [0.0, 0.92, -3.0]);
    let (at, _) = place(&mut run, "ent_walled1");
    assert!((at.x - 4.0).abs() < 1e-6, "{at:?}");
    assert!((at.z + 0.68).abs() < 0.01, "it stops at the wall: {at:?}");
    near(place(&mut run, "ent_turned1").0, [-10.0, 0.92, 0.0]);
    faces(place(&mut run, "ent_turned1").1, yaw(90.0));
}

#[test]
fn root_motion_turns_the_character() {
    let mut text = floor();
    let turn = "clip: \"Turn\", speed: 1.0";
    text.push_str(&walker("ent_turner1", 0.0, "", turn, DRIVEN));
    // The turn is about the entity's own up.
    let tilt = Quat::from_rotation_x(0.5);
    let tilted = format!(", rotation: {:?}", tilt.to_array());
    text.push_str(&walker("ent_tilted1", 4.0, &tilted, turn, DRIVEN));
    let folder = Folder::new(&text);
    let mut run = folder.run(1);
    steps(&mut run, 60);
    let (at, rotation) = place(&mut run, "ent_turner1");
    near(at, [0.0, 0.92, 0.0]);
    faces(rotation, yaw(90.0));
    steps(&mut run, 60);
    faces(place(&mut run, "ent_turner1").1, yaw(180.0));
    let (_, rotation) = place(&mut run, "ent_tilted1");
    faces(rotation, tilt * yaw(180.0));
}

#[test]
fn a_driven_pose_stays_in_place() {
    let mut text = floor();
    text.push_str(&walker("ent_hero1", 0.0, "", STRIDE, DRIVEN));
    text.push_str(&walker("ent_plain1", 3.0, "", STRIDE, ""));
    let folder = Folder::new(&text);
    let mut run = folder.run(1);
    steps(&mut run, 30);
    let (hero, plain) = (
        entity(&mut run, "ent_hero1"),
        entity(&mut run, "ent_plain1"),
    );
    let animations = run.host.sim().resources.get::<Animations>().unwrap();
    let root = |e| animations.pose(e).unwrap().translations()[0];
    let (hero, plain) = (root(hero), root(plain));
    assert!(
        (hero[0] - 0.1).abs() < 1e-6 && hero[2].abs() < 1e-6,
        "{hero:?}"
    );
    assert!((plain[2] + 0.75).abs() < 1e-5, "{plain:?}");
    assert_eq!(hero[1].to_bits(), plain[1].to_bits(), "it keeps its height");
}

#[test]
fn a_character_that_stops_following_its_clip_walks_by_input_again() {
    let mut text = floor();
    let graph = "clip: \"\", graph: \"anims/walk.atl\", speed: 0.5";
    text.push_str(&walker("ent_freed1", 0.0, "", graph, DRIVEN));
    text.push_str(&walker("ent_broken1", 3.0, "", STRIDE, DRIVEN));
    let folder = Folder::new(&text);
    let mut run = folder.run(1);
    steps(&mut run, 30);
    near(place(&mut run, "ent_freed1").0, [0.0, 0.92, -0.375]);
    near(place(&mut run, "ent_broken1").0, [3.0, 0.92, -0.75]);
    let (freed, broken) = (
        entity(&mut run, "ent_freed1"),
        entity(&mut run, "ent_broken1"),
    );
    let world = &mut run.host.sim_mut().world;
    assert!(world.remove::<RootMotion>(freed));
    "Gallop".clone_into(&mut world.get_mut::<Animator>(broken).unwrap().clip);
    // The clip that is not there fails its first tick, once.
    let _ = run.step();
    let before = place(&mut run, "ent_freed1").0.z;
    forward(&mut run, 30);
    near(place(&mut run, "ent_freed1").0, [0.0, 0.92, before - 1.0]);
    let animations = run.host.sim().resources.get::<Animations>().unwrap();
    assert_eq!(animations.root_motion(freed), None);
    assert_eq!(animations.root_motion(broken), None);
    // The pose has its own motion back.
    let pose = animations.pose(freed).unwrap().translations()[0];
    assert!(pose[2] < -0.5, "{pose:?}");
}

/// W held from the first tick.
fn forward(run: &mut ProjectRun, ticks: usize) {
    let mut raw = InputState::default();
    for tick in 0..ticks {
        raw.begin_frame();
        if tick == 0 {
            raw.apply(&PlatformEvent::Key {
                key: Key::Char('W'),
                state: ButtonState::Pressed,
                repeat: false,
            });
        }
        run.feed(&raw);
        run.step().unwrap();
    }
}

#[test]
fn a_character_without_root_motion_walks_by_its_input_as_before() {
    let scene = |rest: &str| {
        let mut text = floor();
        text.push_str(&walker("ent_hero1", 0.0, "", STRIDE, rest));
        Folder::new(&text)
    };
    let plain = scene("");
    let mut without = plain.run(1);
    forward(&mut without, 60);
    near(place(&mut without, "ent_hero1").0, [0.0, 0.92, -2.0]);
    // Driven, the stride decides the speed, not the input; its pose stays in place.
    let driven = scene(DRIVEN);
    let mut run = driven.run(1);
    forward(&mut run, 60);
    near(place(&mut run, "ent_hero1").0, [0.0, 0.92, -1.5]);
    steps(&mut run, 10);
    steps(&mut without, 10);
    assert_ne!(hash(&mut run, "ent_hero1"), hash(&mut without, "ent_hero1"));
}

#[test]
fn the_states_of_a_graph_choose_their_root_motion() {
    let graph = "clip: \"\", graph: \"anims/walk.atl\", speed: 1.0";
    let mut text = floor();
    for (id, x, states) in [
        ("ent_every1", 0.0, ""),
        ("ent_going1", 3.0, "go"),
        ("ent_turning1", 6.0, "turn , rest"),
    ] {
        let rest = format!(", RootMotion: {{ states: \"{states}\" }}");
        text.push_str(&walker(id, x, "", graph, &rest));
    }
    let folder = Folder::new(&text);
    let mut run = folder.run(1);
    steps(&mut run, 150);
    let (at, rotation) = place(&mut run, "ent_every1");
    near(at, [0.0, 0.92, -1.5]);
    faces(rotation, yaw(90.0));
    let (at, rotation) = place(&mut run, "ent_going1");
    near(at, [3.0, 0.92, -1.5]);
    faces(rotation, Quat::IDENTITY);
    let (at, rotation) = place(&mut run, "ent_turning1");
    near(at, [6.0, 0.92, 0.0]);
    faces(rotation, yaw(90.0));
    assert!(run.diagnostic_lines().unwrap().is_empty());
}

#[test]
fn a_state_the_graph_does_not_have_is_named_once() {
    let graph = "clip: \"\", graph: \"anims/walk.atl\", speed: 1.0";
    let rest = ", RootMotion: { states: \"go, gallop\" }";
    let mut text = floor();
    text.push_str(&walker("ent_hero1", 0.0, "", graph, rest));
    let folder = Folder::new(&text);
    let mut run = folder.run(1);
    steps(&mut run, 60);
    let lines = run.diagnostic_lines().unwrap();
    let named: Vec<&String> = lines
        .iter()
        .filter(|l| l.contains("ATL-ANIM-0010"))
        .collect();
    assert_eq!(named.len(), 1, "{lines:?}");
    assert!(
        named[0].contains("gallop") && named[0].contains("ent_hero1"),
        "{lines:?}"
    );
    // The states it does have still drive it.
    near(place(&mut run, "ent_hero1").0, [0.0, 0.92, -1.5]);
}

#[test]
fn playback_speed_direction_and_pause_drive_the_character() {
    let mut text = floor();
    let plays = |speed: f64| format!("clip: \"Stride\", speed: {speed:?}");
    text.push_str(&walker("ent_back1", 0.0, "", &plays(-2.0), DRIVEN));
    let once = walker("ent_once1", 3.0, "", &plays(1.0), DRIVEN);
    text.push_str(&once.replace("looping: true", "looping: false"));
    let still = walker("ent_still1", 6.0, "", &plays(1.0), DRIVEN);
    let still = still.replace("playing: true", "playing: false");
    // A time past the end: it falls in the loop, and a paused one moves nothing.
    text.push_str(&still.replace("time: 0.0", "time: 2.25"));
    let late = walker("ent_late1", -3.0, "", &plays(1.0), DRIVEN);
    text.push_str(&late.replace("time: 0.0", "time: 2.25"));
    let folder = Folder::new(&text);
    let mut run = folder.run(1);
    forward(&mut run, 100);
    near(place(&mut run, "ent_back1").0, [0.0, 0.92, 5.0]);
    near(place(&mut run, "ent_once1").0, [3.0, 0.92, -1.5]);
    near(place(&mut run, "ent_still1").0, [6.0, 0.92, 0.0]);
    near(place(&mut run, "ent_late1").0, [-3.0, 0.92, -2.5]);
}

/// A crowd of walkers, turners and animation graphs.
fn crowd() -> Folder {
    let mut text = floor();
    for i in 0..9_u8 {
        let plays = match i % 3 {
            0 => STRIDE,
            1 => "clip: \"Turn\", speed: 0.7",
            _ => "clip: \"\", graph: \"anims/walk.atl\", speed: 1.3",
        };
        let x = f64::from(i) * 0.8 - 3.0;
        text.push_str(&walker(&format!("ent_crowd{i}"), x, "", plays, DRIVEN));
    }
    text.push_str(&block("ent_wall1", [-3.0, 1.0, -1.5], [1.0, 1.0, 0.5]));
    Folder::new(&text)
}

#[test]
fn root_motion_world_hash_same_at_1_and_n_threads() {
    let folder = crowd();
    let hashes = |run: &mut ProjectRun| -> Vec<u64> {
        (0..90)
            .map(|_| {
                run.step().unwrap();
                run.world_hash().unwrap()
            })
            .collect()
    };
    let mut recorded = folder.run(1);
    recorded.record();
    let one = hashes(&mut recorded);
    assert!(one.windows(2).all(|w| w[0] != w[1]));
    near(place(&mut recorded, "ent_crowd3").0, [-0.6, 0.92, -2.25]);
    for threads in [2, 4, 8] {
        assert_eq!(hashes(&mut folder.run(threads)), one, "{threads} threads");
    }
    let mut replayed = folder.run(4);
    replayed
        .replay(&recorded.take_recording().unwrap())
        .unwrap();
    assert_eq!(hashes(&mut replayed), one);
}

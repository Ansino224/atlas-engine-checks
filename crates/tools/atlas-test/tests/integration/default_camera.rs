//! The default character and follow camera of the samples (`samples/third-person`, which
//! `samples/feature-lab` shares), owner report 2026-12-11: Q and E belong to the game, the mouse
//! orbits the camera freely (yaw and pitch) at once while the idle character keeps its facing,
//! and a walking character turns smoothly to face where the camera looks. The run is the lab's,
//! whose character starts standing still on flat ground.

#![allow(
    clippy::unwrap_used,
    reason = "a test unwraps what its own setup must give"
)]

use std::path::Path;

use crate::common::Scratch;
use crate::third_person::copy;

use atlas_ecs::Entity;
use atlas_math::Vec3;
use atlas_runtime::project::{run_project, ProjectRun};
use atlas_runtime::{ActiveCamera, SceneId};
use atlas_scene::{CameraFollow, WorldMatrix};
use atlas_test::Scenario;

/// The samples, from this package's folder.
fn samples() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../samples")
}

/// The files of the default character and camera, the same in both samples: the input map and
/// the scripts that read the look actions (the camera's and the character's).
fn shared() -> Vec<String> {
    let mut files = vec!["input.atl".to_owned()];
    let scripts = samples().join("third-person").join("scripts");
    for entry in std::fs::read_dir(&scripts).unwrap() {
        let path = entry.unwrap().path();
        if std::fs::read_to_string(&path).unwrap().contains("look_x") {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            files.push(format!("scripts/{name}"));
        }
    }
    files.sort();
    files
}

/// A run of a copy of the lab, given the actions of `steps` (scenario steps).
fn lab_run(tag: &str, steps: &str) -> (Scratch, ProjectRun, u64) {
    let scratch = Scratch::new(tag);
    copy(&samples().join("feature-lab"), scratch.path());
    let text = format!(
        "//! atlas scenario 1\n{{ name: \"{tag}\", tags: [\"camera\"], threads: [1], steps: [ {steps} ] }}\n"
    );
    let scenario = Scenario::from_atl("default_camera", &text).unwrap();
    let mut run = run_project(scratch.path(), |_| {}).unwrap();
    run.replay(&scenario.recording().unwrap()).unwrap();
    (scratch, run, scenario.total_ticks())
}

/// The entity with the scene id `id`.
fn entity(run: &ProjectRun, id: &str) -> Entity {
    let world = &run.host().sim().world;
    let found = world
        .iter_entities()
        .find(|&e| world.get::<SceneId>(e).is_some_and(|s| s.0 == id));
    found.unwrap()
}

/// What the test reads after a tick: where the character is, the way its mannequin faces (the
/// model's front, +z, flat), where the live camera stands and the follow offset.
struct Seen {
    character: Vec3,
    facing: Vec3,
    camera: Vec3,
    offset: Vec3,
}

fn seen(run: &ProjectRun) -> Seen {
    let sim = run.host().sim();
    let matrix = |id: &str| sim.world.get::<WorldMatrix>(entity(run, id)).unwrap().0;
    let front = matrix("ent_mannequin1").z_axis.truncate();
    let camera = sim.resources.get::<ActiveCamera>().unwrap().0.unwrap();
    let offset = sim
        .world
        .get::<CameraFollow>(entity(run, "ent_camera1"))
        .unwrap()
        .offset;
    Seen {
        character: matrix("ent_player1").w_axis.truncate(),
        facing: Vec3::new(front.x, 0.0, front.z).normalize(),
        camera: camera.position,
        offset,
    }
}

/// The way the camera looks, flat.
fn looking(seen: &Seen) -> Vec3 {
    let back = seen.camera - seen.character;
    Vec3::new(-back.x, 0.0, -back.z).normalize()
}

/// A quarter turn to the right with the mouse over 30 ticks, in radians a tick (`mouse_x` is
/// the turn in radians: its binding's scale is the sensitivity), dragged with `orbit` (the right
/// mouse button) down, which holds the pointer.
const QUARTER: &str = "{ input: { action: \"orbit\", value: 1.0 } }, \
    { input: { action: \"mouse_x\", value: 0.05235987755982988 } }, \
    { wait: { ticks: 30 } }, { input: { action: \"mouse_x\", value: 0.0 } }, \
    { input: { action: \"orbit\", value: 0.0 } }";

#[test]
fn the_default_input_map_leaves_q_and_e_to_the_game() {
    for sample in ["third-person", "feature-lab"] {
        let text = std::fs::read_to_string(samples().join(sample).join("input.atl")).unwrap();
        let map = atlas_project::input_map_of("input.atl", &text).unwrap();
        for context in &map.contexts {
            for action in context.actions.names() {
                for binding in &context.actions.get(action).unwrap().bindings {
                    let text = binding.to_string();
                    let keys = text.strip_prefix("key:").or(text.strip_prefix("keys:"));
                    let taken = keys.is_some_and(|k| k.split('/').any(|k| k == "Q" || k == "E"));
                    assert!(!taken, "{sample}: `{action}` takes {text}");
                }
            }
        }
    }
}

#[test]
fn both_samples_share_the_default_character_and_camera() {
    let files = shared();
    assert_eq!(files.len(), 3, "{files:?}");
    for file in &files {
        let read = |sample: &str| std::fs::read_to_string(samples().join(sample).join(file));
        assert_eq!(
            read("third-person").unwrap(),
            read("feature-lab").unwrap(),
            "{file}"
        );
    }
}

#[test]
fn the_mouse_orbits_the_camera_at_once_and_the_idle_body_stays() {
    // Yaw by the mouse, then pitch by the look stick (a quarter second looking down, 0.39
    // radians) and by the mouse (0.2 radians more), both mouse moves with `orbit` down; then the
    // mouse moves with the button up, the pointer free, and turns nothing.
    let steps = format!(
        "{{ wait: {{ ticks: 30 }} }}, {QUARTER}, \
         {{ input: {{ action: \"look_y\", value: -1.0 }} }}, {{ wait: {{ ticks: 15 }} }}, \
         {{ input: {{ action: \"look_y\", value: 0.0 }} }}, \
         {{ input: {{ action: \"orbit\", value: 1.0 }} }}, \
         {{ input: {{ action: \"mouse_y\", value: -0.02 }} }}, {{ wait: {{ ticks: 10 }} }}, \
         {{ input: {{ action: \"mouse_y\", value: 0.0 }} }}, \
         {{ input: {{ action: \"orbit\", value: 0.0 }} }}, \
         {{ input: {{ action: \"mouse_x\", value: 0.05 }} }}, {{ wait: {{ ticks: 10 }} }}, \
         {{ input: {{ action: \"mouse_x\", value: 0.0 }} }}"
    );
    let (_scratch, mut run, ticks) = lab_run("default-camera-orbit", &steps);
    let mut first = None;
    for tick in 1..=ticks {
        run.step().unwrap();
        let now = seen(&run);
        let start = first.get_or_insert_with(|| (now.facing, now.offset.length()));
        // The camera stands on its offset every tick: it never lags the turn.
        let off = now.camera - now.character - now.offset;
        assert!(off.length() < 1e-6, "tick {tick}: {off:?}");
        // The offset turns about the character at the same distance, and the idle body keeps
        // its facing.
        assert!((now.offset.length() - start.1).abs() < 1e-6, "tick {tick}");
        assert!(now.facing.dot(start.0) > 1.0 - 1e-9, "tick {tick}");
    }
    let end = seen(&run);
    // A quarter turn to the right: the camera looks along +x (the free mouse added nothing).
    assert!(
        looking(&end).dot(Vec3::X) > 1.0 - 1e-6,
        "{:?}",
        looking(&end)
    );
    // Looking down raised the camera from the 3 m it starts at: to 5.07 m by the stick alone,
    // 5.84 m with the mouse (a pitch of 1.056 radians at 6.71 m).
    assert!((end.offset.y - 5.84).abs() < 0.01, "{:?}", end.offset);
}

#[test]
fn walking_turns_the_body_smoothly_to_where_the_camera_looks() {
    let steps = format!(
        "{QUARTER}, \
         {{ input: {{ action: \"move\", value: [0.0, 1.0] }} }}, \
         {{ input: {{ action: \"move_y\", value: 1.0 }} }}, {{ wait: {{ ticks: 30 }} }}"
    );
    let (_scratch, mut run, ticks) = lab_run("default-camera-walk", &steps);
    let walk = ticks - 30;
    for _ in 0..walk {
        run.step().unwrap();
    }
    let still = seen(&run);
    assert!(
        still.facing.dot(Vec3::NEG_Z) > 1.0 - 1e-9,
        "{:?}",
        still.facing
    );
    let mut facings = Vec::new();
    for _ in 0..30 {
        run.step().unwrap();
        facings.push(seen(&run).facing);
    }
    let end = seen(&run);
    // The walk goes where the camera looks (+x) from its first tick.
    let went = end.character - still.character;
    let went = Vec3::new(went.x, 0.0, went.z).normalize();
    assert!(went.dot(Vec3::X) > 1.0 - 1e-6, "{went:?}");
    // The body turns over several ticks, never past the camera, and then faces it.
    assert!(facings[0].dot(Vec3::X) < 0.9, "{:?}", facings[0]);
    assert!(facings[0].dot(Vec3::NEG_Z) < 1.0 - 1e-6, "{:?}", facings[0]);
    for pair in facings.windows(2) {
        assert!(
            pair[1].dot(Vec3::X) >= pair[0].dot(Vec3::X) - 1e-12,
            "{pair:?}"
        );
    }
    assert!(end.facing.dot(Vec3::X) > 1.0 - 1e-9, "{:?}", end.facing);
    assert!(end.facing.dot(looking(&end)) > 1.0 - 1e-6);
}

/// A press of `action` over one tick (on, then off), as a key gives it.
fn press(action: &str) -> String {
    format!(
        "{{ input: {{ action: \"{action}\", value: 1.0 }} }}, {{ wait: {{ ticks: 1 }} }}, \
         {{ input: {{ action: \"{action}\", value: 0.0 }} }}"
    )
}

/// Whether the scripts want the pointer held after each tick of `steps` (a headless run keeps
/// the wish in the share: no window answers it).
fn wishes(tag: &str, steps: &str) -> Vec<bool> {
    let (_scratch, mut run, ticks) = lab_run(tag, steps);
    let pointer = run.pointer();
    let mut wished = Vec::new();
    for _ in 0..ticks {
        run.step().unwrap();
        wished.push(pointer.wished());
    }
    assert!(run.diagnostic_lines().unwrap().is_empty());
    wished
}

#[test]
fn shift_lock_off_lets_the_pointer_go() {
    // Owner report 2026-12-11: with shift lock off the mouse stayed locked. The pointer is free
    // before the lock, held while it is on and free again at once when it goes off.
    let steps = format!(
        "{{ wait: {{ ticks: 5 }} }}, {on}, {{ wait: {{ ticks: 4 }} }}, {off}, \
         {{ wait: {{ ticks: 4 }} }}",
        on = press("shift_lock"),
        off = press("shift_lock")
    );
    let wished = wishes("shift-lock-pointer", &steps);
    assert_eq!(wished.len(), 15);
    assert!(!wished[4], "free before the lock: {wished:?}");
    assert!(wished[9], "held with the lock on: {wished:?}");
    assert!(!wished[14], "free once the lock is off: {wished:?}");
}

#[test]
fn every_pointer_owner_lets_it_go_on_its_own_toggle() {
    // Each owner of the pointer: what takes it and what gives it back. Shift lock is a toggle,
    // the right-button orbit a drag, and the pause menu ends shift lock.
    let owners = [
        ("shift-lock", press("shift_lock"), press("shift_lock")),
        (
            "orbit",
            "{ input: { action: \"orbit\", value: 1.0 } }".to_owned(),
            "{ input: { action: \"orbit\", value: 0.0 } }".to_owned(),
        ),
        ("pause", press("shift_lock"), press("pause")),
    ];
    for (owner, take, give) in owners {
        let steps = format!(
            "{{ wait: {{ ticks: 2 }} }}, {take}, {{ wait: {{ ticks: 3 }} }}, {give}, \
             {{ wait: {{ ticks: 3 }} }}"
        );
        let wished = wishes(&format!("pointer-owner-{owner}"), &steps);
        let last = wished.len() - 1;
        assert!(!wished[1], "{owner}: free before: {wished:?}");
        assert!(
            wished[last - 4],
            "{owner}: held while it owns it: {wished:?}"
        );
        assert!(!wished[last], "{owner}: free after its toggle: {wished:?}");
    }
}

#[test]
fn shift_lock_walks_straight_away_from_the_camera() {
    // Owner report 2026-12-11: with shift lock on the camera over the shoulder looked at the
    // character, so forward walked across the picture. Forward must go where the camera looks,
    // with the character left of the middle of the picture.
    let steps = format!(
        "{lock}, {QUARTER}, {{ wait: {{ ticks: 2 }} }}, \
         {{ input: {{ action: \"move\", value: [0.0, 1.0] }} }}, \
         {{ input: {{ action: \"move_y\", value: 1.0 }} }}, {{ wait: {{ ticks: 30 }} }}",
        lock = press("shift_lock")
    );
    let (_scratch, mut run, ticks) = lab_run("shift-lock-walk", &steps);
    for _ in 0..ticks - 30 {
        run.step().unwrap();
    }
    let still = seen(&run);
    for _ in 0..30 {
        run.step().unwrap();
    }
    let end = seen(&run);
    let state = run
        .host()
        .sim()
        .resources
        .get::<ActiveCamera>()
        .unwrap()
        .0
        .unwrap();
    let ahead = state.rotation * Vec3::NEG_Z;
    let ahead = Vec3::new(ahead.x, 0.0, ahead.z).normalize();
    let went = end.character - still.character;
    let went = Vec3::new(went.x, 0.0, went.z).normalize();
    // A quarter turn to the right: the camera looks along +x, and forward walks along it.
    assert!(ahead.dot(Vec3::X) > 1.0 - 1e-6, "camera looks {ahead:?}");
    assert!(
        went.dot(ahead) > 1.0 - 1e-6,
        "walked {went:?}, looks {ahead:?}"
    );
    // The camera stands over the right shoulder: the character is left of the middle.
    let right = state.rotation * Vec3::X;
    assert!(
        (end.character - end.camera).dot(right) < -1.0,
        "{:?}",
        end.character - end.camera
    );
}

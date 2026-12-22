//! Teleport in a running project (EP-2 of `engine-pitfalls.md`): a project system moves a
//! dynamic box and a character by hand between steps with `Physics::teleport`; the box lands at
//! the new place, the picture of that tick shows it only there, and the teleport is part of the
//! physics hash, the same at every thread count and in a replay.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_ecs::Entity;
use atlas_math::{Quat, Vec3};
use atlas_physics::TeleportVelocity;
use atlas_platform::InputState;
use atlas_sim::System;

use crate::physics::Physics;
use crate::project::{run_project, ProjectRun, SceneId};
use crate::{entity_key, Renderable, Snapshot};

/// The tick whose systems teleport.
const AT: u64 = 30;
/// Where the box goes.
const BOX_TO: Vec3 = Vec3::new(4.0, 5.0, 1.0);
/// Where the character goes.
const WALKER_TO: Vec3 = Vec3::new(-3.0, 2.0, 0.0);

/// A temporary project folder, removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(scene: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("atlas-runtime-teleport-{}-{n}", std::process::id()));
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

fn place(position: Vec3) -> String {
    format!(
        "transform: {{ position: [{:?}, {:?}, {:?}] }}",
        position.x, position.y, position.z
    )
}

fn body(id: &str, kind: &str, position: Vec3, half: Vec3) -> String {
    format!(
        "    {{ id: \"{id}\", {}, RigidBody: {{ kind: \"{kind}\", ccd: false }}, \
         Collider: {{ shape: \"box\", half_extents: {{ x: {:?}, y: {:?}, z: {:?} }}, radius: 0.0, \
         half_height: 0.0, boxes: [], friction: 0.5, restitution: 0.0, density: 1000.0 }} }},\n",
        place(position),
        half.x,
        half.y,
        half.z
    )
}

fn level() -> String {
    let mut out = body(
        "ent_floor",
        "static",
        Vec3::new(0.0, -0.5, 0.0),
        Vec3::new(20.0, 0.5, 20.0),
    );
    out.push_str(&body(
        "ent_crate",
        "dynamic",
        Vec3::new(0.0, 0.5, 0.0),
        Vec3::splat(0.5),
    ));
    let walker = place(Vec3::new(3.0, 0.92, -3.0));
    out.push_str("    { id: \"ent_walker\", ");
    out.push_str(&walker);
    out.push_str(
        ", CharacterController: { radius: 0.3, half_height: 0.6, skin: 0.02, max_step: 0.35, \
         max_slope: 45.0, snap: 0.3, speed: 2.0, jump_speed: 5.0, gravity: 9.81, \
         up: { x: 0.0, y: 1.0, z: 0.0 } } },\n",
    );
    format!("//! atlas scene 1\n{{\n  entities: [\n{out}  ],\n}}\n")
}

fn find(world: &mut atlas_ecs::World, id: &str) -> Option<Entity> {
    let mut found = None;
    let _ = world.for_each::<(&SceneId,)>(|entity, (scene_id,)| {
        if scene_id.0 == id {
            found = Some(entity);
        }
    });
    found
}

/// A run of the level whose project teleports the box and the character at tick [`AT`] when
/// `teleport` is set.
fn run_level(folder: &Folder, threads: usize, teleport: bool) -> ProjectRun {
    let mut run = run_project(folder.path(), |p| {
        p.threads(threads);
        p.add(System::new("respawn", move |ctx| {
            if !teleport || ctx.tick != AT {
                return Ok(());
            }
            let physics = ctx
                .resources
                .get_mut::<Physics>()
                .ok_or_else(|| atlas_core::AtlasError::NotFound("physics".to_owned()))?;
            for (id, to) in [("ent_crate", BOX_TO), ("ent_walker", WALKER_TO)] {
                let entity = find(ctx.world, id)
                    .ok_or_else(|| atlas_core::AtlasError::NotFound(id.to_owned()))?;
                physics.teleport(
                    ctx.world,
                    entity,
                    to,
                    Quat::IDENTITY,
                    TeleportVelocity::Clear,
                )?;
            }
            Ok(())
        }));
    })
    .unwrap();
    let world = &mut run.host.sim_mut().world;
    let e = find(world, "ent_crate").unwrap();
    world.insert(
        e,
        Renderable {
            mesh: 0,
            color: [1.0; 4],
        },
    );
    run
}

fn x_of(snapshot: &Snapshot, key: u64) -> Vec3 {
    let item = snapshot.items().iter().find(|i| i.key == key).unwrap();
    item.item.matrix.w_axis.truncate()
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

fn play(run: &mut ProjectRun, ticks: u64) {
    let mut raw = InputState::default();
    for _ in 0..ticks {
        raw.begin_frame();
        run.feed(&raw);
        run.step().unwrap();
    }
}

#[test]
fn a_teleported_box_lands_at_its_new_place_and_is_not_blended() {
    let folder = Folder::new(&level());
    let mut run = run_level(&folder, 1, true);
    play(&mut run, AT);
    let before = run.extract();
    let key = entity_key(find(&mut run.host.sim_mut().world, "ent_crate").unwrap());
    assert!(!before.is_cut(key));
    play(&mut run, 1);
    let cut = run.extract();
    assert!(cut.is_cut(key), "the picture of the teleport tick marks it");
    let shown = x_of(&Snapshot::interpolate(&before, &cut, 0.5), key);
    assert!(
        (shown.x - BOX_TO.x).abs() < 1e-9 && (shown.z - BOX_TO.z).abs() < 1e-9,
        "half way it is only at the new place: {shown:?}"
    );
    assert!(shown.y > BOX_TO.y - 0.1 && shown.y <= BOX_TO.y, "{shown:?}");
    play(&mut run, 1);
    assert!(!run.extract().is_cut(key), "one tick only");
    let walker = position(&mut run, "ent_walker");
    assert!(
        (walker.x - WALKER_TO.x).abs() < 1e-9 && (walker.z - WALKER_TO.z).abs() < 1e-9,
        "the character was moved and stays: {walker:?}"
    );
    play(&mut run, 240);
    let rest = position(&mut run, "ent_crate");
    assert!(
        (rest.y - 0.5).abs() < 0.02,
        "the box rests on the floor: {rest:?}"
    );
    assert!(
        (rest.x - BOX_TO.x).abs() < 0.05 && (rest.z - BOX_TO.z).abs() < 0.05,
        "{rest:?}"
    );
    let walker = position(&mut run, "ent_walker");
    assert!(
        (walker.y - 0.92).abs() < 0.05,
        "the character stands again: {walker:?}"
    );
}

#[test]
fn physics_teleport_is_in_the_hash_and_replays() {
    let folder = Folder::new(&level());
    let mut plain = run_level(&folder, 1, false);
    play(&mut plain, 120);
    let mut moved = run_level(&folder, 1, true);
    moved.record();
    play(&mut moved, 120);
    let hash = moved.physics_hash().unwrap();
    let report = moved.report().unwrap();
    assert_ne!(
        plain.physics_hash(),
        Some(hash),
        "the teleport is in the hash"
    );
    let mut threads = run_level(&folder, 4, true);
    play(&mut threads, 120);
    assert_eq!(threads.physics_hash(), Some(hash), "the same at 4 threads");
    assert_eq!(threads.report().unwrap(), report);
    let mut replay = run_level(&folder, 1, true);
    replay.replay(&moved.take_recording().unwrap()).unwrap();
    play(&mut replay, 120);
    assert_eq!(
        replay.physics_hash(),
        Some(hash),
        "a replay teleports the same"
    );
    assert_eq!(replay.report().unwrap(), report);
}

#[test]
fn teleport_of_an_entity_without_a_body_is_an_error() {
    let folder = Folder::new(&level());
    let mut run = run_level(&folder, 1, false);
    play(&mut run, 1);
    let sim = run.host.sim_mut();
    let stray = sim
        .world
        .spawn((SceneId("ent_strays".to_owned()),))
        .unwrap();
    let physics = sim.resources.get_mut::<Physics>().unwrap();
    let error = physics
        .teleport(
            &mut sim.world,
            stray,
            Vec3::ZERO,
            Quat::IDENTITY,
            TeleportVelocity::Clear,
        )
        .unwrap_err();
    assert!(error.to_string().contains("body"), "{error}");
}

/// The level with what a character carries: a part of its body and three cameras, one on it, one
/// that follows it rigidly and one of a layer.
fn carried(cameras: &str) -> String {
    let children = "    { id: \"ent_part1\", transform: { position: [0.0, 1.0, 0.0] } },\n";
    let scene = level().replace("  ],\n}\n", "");
    let relations: Vec<String> = ["ent_part1", "ent_eyes1", "ent_over1"]
        .iter()
        .filter(|id| **id == "ent_part1" || cameras.contains(**id))
        .map(|id| format!("    {{ kind: \"parent\", from: \"{id}\", to: \"ent_crate\" }},\n"))
        .collect();
    let relations = relations.concat();
    format!("{scene}{children}{cameras}  ],\n  relations: [\n{relations}  ],\n}}\n")
}

/// The pictures before and at the tick of the teleport, half way between the two.
fn half_way(cameras: &str) -> (Snapshot, u64) {
    let folder = Folder::new(&carried(cameras));
    let mut run = run_level(&folder, 1, true);
    let world = &mut run.host.sim_mut().world;
    let part = find(world, "ent_part1").unwrap();
    let drawn = Renderable {
        mesh: 0,
        color: [1.0; 4],
    };
    world.insert(part, drawn);
    let part = entity_key(part);
    play(&mut run, AT);
    let before = run.extract();
    play(&mut run, 1);
    let after = run.extract();
    // One tick only: the next picture is blended again.
    play(&mut run, 1);
    let next = run.extract();
    let (a, b) = (after.camera.position, next.camera.position);
    let between = Snapshot::interpolate(&after, &next, 0.5).camera.position;
    assert!((between - (a + b) / 2.0).length() < 1e-9, "{between:?}");
    (Snapshot::interpolate(&before, &after, 0.5), part)
}

fn near_the_new_place(at: Vec3, what: &str) {
    assert!((at.x - BOX_TO.x).abs() < 1e-6, "{what} is at {at:?}");
}

const EYE: &str = "    { id: \"ent_eyes1\", transform: { position: [0.0, 1.0, 4.0] }, \
                   Camera: { priority: 1, fov_y: 60.0, near: 0.1, far: 1000.0, \
                   ortho_height: 0.0 } },\n";

#[test]
fn what_a_teleported_body_carries_goes_with_it_and_is_not_blended() {
    let (shown, part) = half_way(EYE);
    near_the_new_place(x_of(&shown, part), "the part");
    near_the_new_place(shown.camera.position, "the camera");
}

#[test]
fn a_camera_that_follows_a_teleported_body_rigidly_is_not_blended() {
    let (shown, _) = half_way(
        "    { id: \"ent_after1\", transform: { }, Camera: { priority: 1, fov_y: 60.0, \
         near: 0.1, far: 1000.0, ortho_height: 0.0 }, CameraFollow: { target: \"ent_crate\", \
         offset: { x: 0.0, y: 3.0, z: 6.0 }, half_life: 0.0 } },\n",
    );
    near_the_new_place(shown.camera.position, "the camera");
}

#[test]
fn a_layered_camera_on_a_teleported_body_is_not_blended() {
    let over = "    { id: \"ent_over1\", transform: { position: [0.0, 1.0, 4.0] }, \
                Camera: { priority: 0, fov_y: 60.0, near: 0.1, far: 1000.0, ortho_height: 0.0 }, \
                CameraLayer: { order: 1 } },\n";
    let (shown, _) = half_way(&format!("{EYE}{over}"));
    near_the_new_place(shown.stack.cameras[0].camera.position, "the layered camera");
}

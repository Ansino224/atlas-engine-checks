//! World bounds in a running project (EP-6 of `engine-pitfalls.md`, L-runtime-36): a dynamic
//! body past the project's `physics.kill_height` (or outside its `physics.bounds`) is named once
//! and removed with its children; a character past them stays and is listed in
//! [`OutOfBounds`] for the project's systems; a project without the settings runs exactly as
//! before.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_ecs::{Entity, World};
use atlas_math::{Quat, StateHasher, Vec3};
use atlas_physics::TeleportVelocity;
use atlas_platform::InputState;
use atlas_scene::LocalTransform;
use atlas_sim::System;

use crate::physics::{OutOfBounds, Physics};
use crate::project::{run_project, ProjectRun, SceneId};

/// The code of a body removed by the world bounds.
const CODE: &str = "ATL-PROJECT-0036";

/// A temporary project folder with its own settings, removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(scene: &str, settings: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("atlas-runtime-bounds-{}-{n}", std::process::id()));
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

fn place(position: Vec3) -> String {
    format!(
        "transform: {{ position: [{:?}, {:?}, {:?}] }}",
        position.x, position.y, position.z
    )
}

fn body(id: &str, kind: &str, position: Vec3, half: f64) -> String {
    format!(
        "    {{ id: \"{id}\", {}, RigidBody: {{ kind: \"{kind}\", ccd: false }}, \
         Collider: {{ shape: \"box\", half_extents: {{ x: {half:?}, y: {half:?}, z: {half:?} }}, \
         radius: 0.0, half_height: 0.0, boxes: [], friction: 0.5, restitution: 0.0, \
         density: 1000.0 }} }},\n",
        place(position),
    )
}

fn character(id: &str, position: Vec3) -> String {
    format!(
        "    {{ id: \"{id}\", {}, CharacterController: {{ radius: 0.3, half_height: 0.6, \
         skin: 0.02, max_step: 0.35, max_slope: 45.0, snap: 0.3, speed: 2.0, jump_speed: 5.0, \
         gravity: 9.81, up: {{ x: 0.0, y: 1.0, z: 0.0 }} }} }},\n",
        place(position)
    )
}

/// A floor 120 m wide, a box resting on it, a box past its edge that falls, with a child
/// marker (no body of its own), a kinematic platform and a static post far below the floor
/// (only dynamic bodies are removed).
fn falling() -> String {
    let mut out = body("ent_floor", "static", Vec3::new(0.0, -0.5, 0.0), 60.0);
    out.push_str(&body("ent_crate", "dynamic", Vec3::new(0.0, 0.6, 0.0), 0.5));
    out.push_str(&body(
        "ent_faller",
        "dynamic",
        Vec3::new(80.0, 2.0, 0.0),
        0.5,
    ));
    out.push_str("    { id: \"ent_marker\", ");
    out.push_str(&place(Vec3::new(0.0, 1.0, 0.0)));
    out.push_str(" },\n");
    out.push_str(&body(
        "ent_liftpad",
        "kinematic",
        Vec3::new(-80.0, -30.0, 0.0),
        1.0,
    ));
    out.push_str(&body(
        "ent_postal",
        "static",
        Vec3::new(-90.0, -40.0, 0.0),
        1.0,
    ));
    format!(
        "//! atlas scene 1\n{{\n  entities: [\n{out}  ],\n  relations: [ {{ kind: \"parent\", \
         from: \"ent_marker\", to: \"ent_faller\" }} ],\n}}\n"
    )
}

fn scene(entities: &str) -> String {
    format!("//! atlas scene 1\n{{\n  entities: [\n{entities}  ],\n}}\n")
}

fn find(world: &mut World, id: &str) -> Option<Entity> {
    let mut found = None;
    let _ = world.for_each::<(&SceneId,)>(|entity, (scene_id,)| {
        if scene_id.0 == id {
            found = Some(entity);
        }
    });
    found
}

fn start(folder: &Folder, threads: usize) -> ProjectRun {
    run_project(folder.path(), |p| {
        p.threads(threads);
    })
    .unwrap()
}

fn play(run: &mut ProjectRun, ticks: u64) {
    let mut raw = InputState::default();
    for _ in 0..ticks {
        raw.begin_frame();
        run.feed(&raw);
        run.step().unwrap();
    }
}

fn lines_with(run: &mut ProjectRun, code: &str) -> Vec<String> {
    run.diagnostic_lines()
        .unwrap()
        .into_iter()
        .filter(|l| l.contains(code))
        .collect()
}

/// A hash of the physics world and of the scene id and local transform of every scene entity.
fn state_hash(run: &mut ProjectRun) -> u64 {
    let physics = run.physics_hash().unwrap();
    let world = &mut run.host.sim_mut().world;
    let mut rows = Vec::new();
    world
        .for_each::<(&SceneId, &LocalTransform)>(|_, (id, local)| {
            rows.push((id.0.clone(), local.0));
        })
        .unwrap();
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    let mut hasher = StateHasher::new();
    hasher.write_u64(physics);
    for (id, local) in rows {
        hasher.write(id.as_bytes());
        let t = local.translation.to_array().map(f64::from);
        let r = local.rotation.to_array().map(f64::from);
        for v in t.iter().chain(&r) {
            hasher.write_f64(*v);
        }
    }
    hasher.finish()
}

#[test]
fn a_body_below_the_kill_height_is_reported_and_removed() {
    let folder = Folder::new(&falling(), "{ physics: { kill_height: -10.0 } }");
    let mut run = start(&folder, 1);
    play(&mut run, 30);
    assert!(
        lines_with(&mut run, CODE).is_empty(),
        "nothing has fallen yet"
    );
    assert_eq!(run.physics().unwrap().bodies(), 5);
    play(&mut run, 150);
    let lines = lines_with(&mut run, CODE);
    assert_eq!(lines.len(), 1, "named once: {lines:?}");
    assert!(
        lines[0].contains("ent_faller"),
        "names the entity: {lines:?}"
    );
    assert!(lines[0].contains("kill height"), "says why: {lines:?}");
    let world = &mut run.host.sim_mut().world;
    assert_eq!(find(world, "ent_faller"), None, "removed");
    assert_eq!(find(world, "ent_marker"), None, "with its child");
    for stays in ["ent_floor", "ent_crate", "ent_liftpad", "ent_postal"] {
        assert!(find(world, stays).is_some(), "{stays} stays");
    }
    let crate_box = find(world, "ent_crate").unwrap();
    let y = world
        .get::<LocalTransform>(crate_box)
        .unwrap()
        .0
        .translation
        .y;
    assert!(y > 0.0, "the resting box is untouched: {y}");
    assert_eq!(run.physics().unwrap().bodies(), 4, "its body is gone");
    play(&mut run, 60);
    assert!(lines_with(&mut run, CODE).is_empty(), "and not named again");
}

#[test]
fn a_body_outside_the_bounds_is_reported_and_removed() {
    let mut entities = body("ent_floor", "static", Vec3::new(0.0, -0.5, 0.0), 60.0);
    entities.push_str(&body(
        "ent_inside",
        "dynamic",
        Vec3::new(0.0, 2.0, 0.0),
        0.5,
    ));
    entities.push_str(&body(
        "ent_faraway",
        "dynamic",
        Vec3::new(30.0, 2.0, 0.0),
        0.5,
    ));
    let folder = Folder::new(
        &scene(&entities),
        "{ physics: { bounds: [[-20, -50, -20], [20, 50, 20]] } }",
    );
    let mut run = start(&folder, 1);
    play(&mut run, 3);
    let lines = lines_with(&mut run, CODE);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("ent_faraway"), "{lines:?}");
    assert!(lines[0].contains("bounds"), "{lines:?}");
    let world = &mut run.host.sim_mut().world;
    assert_eq!(find(world, "ent_faraway"), None);
    assert!(find(world, "ent_inside").is_some());
    assert!(
        find(world, "ent_floor").is_some(),
        "a static body is never removed"
    );
}

#[test]
fn no_kill_height_changes_nothing() {
    let none = Folder::new(&falling(), "{}");
    // Limits no body reaches: the bounds check runs every tick and must not touch anything.
    let far = Folder::new(
        &falling(),
        "{ physics: { kill_height: -1e9, bounds: [[-1e9, -1e9, -1e9], [1e9, 1e9, 1e9]] } }",
    );
    let mut plain = start(&none, 1);
    let mut checked = start(&far, 1);
    assert!(
        plain.host.sim().resources.get::<OutOfBounds>().is_none(),
        "no setting: no event list"
    );
    for tick in 0..300 {
        play(&mut plain, 1);
        play(&mut checked, 1);
        assert_eq!(
            state_hash(&mut plain),
            state_hash(&mut checked),
            "tick {tick}"
        );
    }
    assert!(lines_with(&mut plain, CODE).is_empty());
    assert!(lines_with(&mut checked, CODE).is_empty());
    let world = &mut plain.host.sim_mut().world;
    let faller = find(world, "ent_faller").expect("no setting: it is never removed");
    let y = world.get::<LocalTransform>(faller).unwrap().0.translation.y;
    assert!(y < -100.0, "it falls for ever: {y}");
    assert!(find(world, "ent_marker").is_some());
    assert_eq!(plain.physics().unwrap().bodies(), 5);
}

#[test]
fn a_character_below_the_kill_height_raises_an_event_and_stays() {
    let mut entities = body("ent_floor", "static", Vec3::new(0.0, -0.5, 0.0), 5.0);
    // The runner also carries a dynamic body: a character wins over a body, and is never removed.
    let runner = character("ent_runner", Vec3::new(20.0, 2.0, 0.0)).replace(
        "CharacterController:",
        "RigidBody: { kind: \"dynamic\", ccd: false }, Collider: { shape: \"box\", \
         half_extents: { x: 0.3, y: 0.9, z: 0.3 }, radius: 0.0, half_height: 0.0, boxes: [], \
         friction: 0.5, restitution: 0.0, density: 1000.0 }, CharacterController:",
    );
    entities.push_str(&runner);
    entities.push_str(&character("ent_other", Vec3::new(0.0, 0.92, 0.0)));
    let folder = Folder::new(&scene(&entities), "{ physics: { kill_height: -10.0 } }");
    let mut run = start(&folder, 1);
    let hero = find(&mut run.host.sim_mut().world, "ent_runner").unwrap();
    let mut first = None;
    for tick in 0..240_u64 {
        play(&mut run, 1);
        let out = run.host.sim().resources.get::<OutOfBounds>().unwrap();
        let listed = out.characters().to_vec();
        match first {
            None if !listed.is_empty() => {
                assert_eq!(listed, vec![hero], "only the one that fell");
                first = Some(tick);
            }
            None => {}
            Some(_) => assert_eq!(listed, vec![hero], "listed while it is past it"),
        }
    }
    assert!(first.is_some(), "the fall raised the event");
    assert!(
        lines_with(&mut run, CODE).is_empty(),
        "a character is not removed"
    );
    let world = &mut run.host.sim_mut().world;
    assert_eq!(find(world, "ent_runner"), Some(hero), "it stays");
    let y = world.get::<LocalTransform>(hero).unwrap().0.translation.y;
    assert!(y < -10.0, "it keeps falling until the project acts: {y}");
    assert!(run.physics().unwrap().character(hero).is_some());

    // A project that handles the event puts the character back; the list empties.
    let handled = Folder::new(&scene(&entities), "{ physics: { kill_height: -10.0 } }");
    let mut run = run_project(handled.path(), |p| {
        p.add(System::new("respawn", |ctx| {
            let fallen = ctx
                .resources
                .get::<OutOfBounds>()
                .map(|o| o.characters().to_vec())
                .unwrap_or_default();
            let Some(physics) = ctx.resources.get_mut::<Physics>() else {
                return Ok(());
            };
            for entity in fallen {
                physics.teleport(
                    ctx.world,
                    entity,
                    Vec3::new(0.0, 3.0, 0.0),
                    Quat::IDENTITY,
                    TeleportVelocity::Clear,
                )?;
            }
            Ok(())
        }));
    })
    .unwrap();
    let mut seen = 0;
    for _ in 0..240 {
        play(&mut run, 1);
        let out = run.host.sim().resources.get::<OutOfBounds>().unwrap();
        seen += out.characters().len();
    }
    assert!(seen >= 1, "the event came");
    let world = &mut run.host.sim_mut().world;
    let hero = find(world, "ent_runner").unwrap();
    let y = world.get::<LocalTransform>(hero).unwrap().0.translation.y;
    assert!(y > -1.0, "the project put it back on the floor: {y}");
    let out = run.host.sim().resources.get::<OutOfBounds>().unwrap();
    assert!(out.characters().is_empty());
}

#[test]
fn kill_height_is_the_same_at_every_thread_count() {
    let folder = Folder::new(&falling(), "{ physics: { kill_height: -10.0 } }");
    let mut hashes: Vec<Vec<u64>> = Vec::new();
    let mut removed_at = Vec::new();
    for threads in [1, 4] {
        let mut run = start(&folder, threads);
        let mut row = Vec::new();
        let mut at = None;
        for tick in 0..200_u64 {
            play(&mut run, 1);
            row.push(state_hash(&mut run));
            if at.is_none() && find(&mut run.host.sim_mut().world, "ent_faller").is_none() {
                at = Some(tick);
            }
        }
        assert!(at.is_some(), "removed at {threads} threads");
        assert_eq!(lines_with(&mut run, CODE).len(), 1);
        hashes.push(row);
        removed_at.push(at);
    }
    assert_eq!(removed_at[0], removed_at[1], "removed on the same tick");
    for (tick, (one, four)) in hashes[0].iter().zip(&hashes[1]).enumerate() {
        assert_eq!(one, four, "tick {tick}");
    }
}

//! The physics part of a save (L-save-06, L-runtime-19): a run that saves after N ticks and
//! goes on for M more ticks ends bit for bit where a fresh run of the same scene ends after it
//! loads that save and steps M ticks: the velocities of the bodies, their sleep, and the state of
//! the characters (in the air with their vertical speed, or standing on a body) are saved and
//! put back, not started again at rest. A body asleep on another is the exception: its contacts
//! are not in the save, so the load finds them anew and wakes it (Rapier wakes a body whose
//! contact starts); it settles again where it was, within a hair (L-save-06).

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_ecs::{Entity, World};
use atlas_math::Vec3;
use atlas_scene::LocalTransform;
use atlas_sim::System;

use crate::project::{run_project, ProjectRun, SceneId};

/// Ticks before the save: enough for the resting and the floating box to fall asleep.
const BEFORE: u32 = 150;
/// Ticks after the save (or after the load).
const AFTER: u32 = 30;

/// A temporary project folder, removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(scene: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "atlas-runtime-physics-save-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        std::fs::write(
            dir.join("project.atl"),
            "//! atlas project 1\n{ name: \"resume\", engine_api: \"0.1..0.2\", trust: \"full\", \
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
    body_with(id, kind, "", position, half)
}

fn body_with(id: &str, kind: &str, more: &str, position: Vec3, half: Vec3) -> String {
    format!(
        "    {{ id: \"{id}\", {}, RigidBody: {{ kind: \"{kind}\", ccd: false{more} }}, \
         Collider: {{ shape: \"box\", half_extents: {{ x: {:?}, y: {:?}, z: {:?} }}, radius: 0.0, \
         half_height: 0.0, boxes: [], friction: 0.5, restitution: 0.0, density: 1000.0 }} }},\n",
        place(position),
        half.x,
        half.y,
        half.z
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

/// A floor, a box resting on it (asleep by the save), a box floating without gravity (asleep
/// by the save, touching nothing), a box thrown high up (moving and turning), a character
/// standing on the floor and one falling from high up.
fn level() -> String {
    let mut out = body(
        "ent_floor",
        "static",
        Vec3::new(0.0, -0.5, 0.0),
        Vec3::new(20.0, 0.5, 20.0),
    );
    out.push_str(&body(
        "ent_resting",
        "dynamic",
        Vec3::new(0.0, 0.5, 0.0),
        Vec3::splat(0.5),
    ));
    out.push_str(&body_with(
        "ent_floating",
        "dynamic",
        ", gravity_scale: 0.0",
        Vec3::new(-8.0, 30.0, 6.0),
        Vec3::splat(0.5),
    ));
    out.push_str(&body(
        "ent_thrown",
        "dynamic",
        Vec3::new(5.0, 60.0, 0.0),
        Vec3::splat(0.5),
    ));
    out.push_str(&character("ent_stander", Vec3::new(3.0, 0.92, -3.0)));
    out.push_str(&character("ent_faller", Vec3::new(-5.0, 100.0, 0.0)));
    format!("//! atlas scene 1\n{{\n  entities: [\n{out}  ],\n}}\n")
}

fn find(world: &mut World, id: &str) -> Entity {
    let mut found = None;
    world
        .for_each::<(&SceneId,)>(|entity, (scene_id,)| {
            if scene_id.0 == id {
                found = Some(entity);
            }
        })
        .unwrap();
    found.unwrap()
}

/// Throws the box at world tick 1 (a loaded world is past it, so a load does not throw again).
fn thrower() -> System {
    System::new("thrower", |ctx| {
        if ctx.world.tick() != 1 {
            return Ok(());
        }
        let entity = find(ctx.world, "ent_thrown");
        let physics = ctx.resources.get_mut::<crate::physics::Physics>().unwrap();
        let Some(body) = physics.body_of(entity) else {
            return Ok(());
        };
        physics
            .backend_mut()
            .set_velocity(body, Vec3::new(1.0, 3.0, 0.0), Vec3::new(0.5, 1.0, 0.2))
    })
}

fn start(folder: &Folder) -> ProjectRun {
    run_project(folder.path(), |p| {
        p.add(thrower());
    })
    .unwrap()
}

fn bits(out: &mut Vec<u64>, values: &[f64]) {
    out.extend(values.iter().map(|v| v.to_bits()));
}

/// Every number of the physics a game sees: each entity's local transform, its body's pose,
/// velocities and sleep, and each character's place, vertical speed and ground.
fn snapshot(run: &mut ProjectRun) -> Vec<u64> {
    let mut out = Vec::new();
    for id in [
        "ent_floor",
        "ent_floating",
        "ent_thrown",
        "ent_stander",
        "ent_faller",
    ] {
        let entity = find(&mut run.host.sim_mut().world, id);
        let local = *run.host.sim().world.get::<LocalTransform>(entity).unwrap();
        bits(&mut out, &local.0.translation.to_array());
        bits(&mut out, &local.0.rotation.to_array());
        let physics = run.physics().unwrap();
        let state = physics
            .backend()
            .body(physics.body_of(entity).unwrap())
            .unwrap();
        bits(&mut out, &state.position.to_array());
        bits(&mut out, &state.rotation.to_array());
        bits(&mut out, &state.linear_velocity.to_array());
        bits(&mut out, &state.angular_velocity.to_array());
        out.push(u64::from(state.sleeping));
        if let Some(character) = physics.character(entity) {
            bits(&mut out, &character.position.to_array());
            bits(&mut out, &[character.vertical_speed]);
            match character.ground {
                Some(ground) => {
                    let owner = physics.entity_of(ground.body).unwrap();
                    out.push(u64::from(owner.index()));
                    bits(&mut out, &ground.normal.to_array());
                    bits(&mut out, &ground.position.to_array());
                    bits(&mut out, &ground.rotation.to_array());
                }
                None => out.push(u64::MAX),
            }
        }
    }
    out
}

#[test]
fn a_loaded_save_goes_on_bit_for_bit_as_the_run_that_never_saved() {
    let folder = Folder::new(&level());
    let mut kept = start(&folder);
    for _ in 0..BEFORE {
        kept.step().unwrap();
    }
    {
        let world = &mut kept.host.sim_mut().world;
        let (floating, resting, thrown, stander, faller) = (
            find(world, "ent_floating"),
            find(world, "ent_resting"),
            find(world, "ent_thrown"),
            find(world, "ent_stander"),
            find(world, "ent_faller"),
        );
        let physics = kept.physics().unwrap();
        let state = |e| physics.backend().body(physics.body_of(e).unwrap()).unwrap();
        assert!(state(resting).sleeping, "the resting box is asleep");
        assert!(state(floating).sleeping, "the floating box is asleep");
        assert!(state(thrown).angular_velocity.length_squared() > 0.1);
        assert!(physics.character(stander).unwrap().grounded());
        assert!(physics.character(faller).unwrap().vertical_speed < -10.0);
    }
    {
        // The section keeps the dynamic bodies and the characters, nothing else.
        let motion = kept.physics().unwrap().motion().unwrap();
        let world = &mut kept.host.sim_mut().world;
        let key = |world: &mut World, id: &str| {
            let e = find(world, id);
            (e.index(), e.generation())
        };
        let bodies: Vec<_> = ["ent_resting", "ent_floating", "ent_thrown"]
            .iter()
            .map(|id| key(world, id))
            .collect();
        let mut listed: Vec<_> = motion.bodies.keys().copied().collect();
        let mut wanted = bodies.clone();
        listed.sort_unstable();
        wanted.sort_unstable();
        assert_eq!(listed, wanted);
        assert_eq!(motion.characters.len(), 2);
    }
    kept.save_slot("middle").unwrap();
    for _ in 0..AFTER {
        kept.step().unwrap();
    }
    let expected = snapshot(&mut kept);
    let resting = local_at(&mut kept, "ent_resting");

    let mut loaded = start(&folder);
    loaded.load_slot("middle").unwrap();
    let bodies = body_ids(&mut loaded);
    loaded.step().unwrap();
    assert_eq!(
        body_ids(&mut loaded),
        bodies,
        "a loaded body with its motion is not taken as changed and made again"
    );
    for _ in 1..AFTER {
        loaded.step().unwrap();
    }
    assert_eq!(
        snapshot(&mut loaded),
        expected,
        "the loaded run goes on as the run that never saved"
    );
    // Woken by its new contact with the floor, the resting box settles again where it was.
    let settled = local_at(&mut loaded, "ent_resting");
    assert!(
        (settled - resting).length() < 1e-3,
        "{settled:?} against {resting:?}"
    );
}

fn local_at(run: &mut ProjectRun, id: &str) -> Vec3 {
    let world = &mut run.host.sim_mut().world;
    let entity = find(world, id);
    world.get::<LocalTransform>(entity).unwrap().0.translation
}

fn body_ids(run: &mut ProjectRun) -> Vec<Option<atlas_physics::BodyId>> {
    let ids = ["ent_floating", "ent_thrown", "ent_stander", "ent_faller"];
    let entities: Vec<Entity> = ids
        .iter()
        .map(|id| find(&mut run.host.sim_mut().world, id))
        .collect();
    let physics = run.physics().unwrap();
    entities.into_iter().map(|e| physics.body_of(e)).collect()
}

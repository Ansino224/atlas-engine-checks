//! Teleport from a script (L-runtime-42): an `.as` and a Lua script move a falling dynamic box
//! with `teleport` (and `teleport_rotated`); the box lands at the new place with its velocity
//! cleared, and the run is the same at every thread count.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_ecs::Entity;
use atlas_math::{Quat, Vec3};
use atlas_platform::InputState;
use atlas_scene::LocalTransform;

use crate::project::{run_project, ProjectRun, SceneId};

/// The tick of the script call that teleports (the 30th the box is seen in).
const AT: u64 = 30;

/// A `.as` script that teleports the box (the one body with continuous collision) at its 30th
/// tick.
const RESPAWN_AS: &str = "int seen = 0;
void tick(const RigidBody& body) {
    if (body.ccd) {
        seen += 1;
        if (seen == 30) { teleport(4.0, 5.0, 1.0); }
    }
}
";

/// The same in Lua.
const RESPAWN_LUA: &str = "access = { reads = { \"RigidBody\" } }
local seen = 0
function tick(e)
    if e.RigidBody.ccd then
        seen = seen + 1
        if seen == 30 then teleport(4.0, 5.0, 1.0) end
    end
end
";

/// A `.as` script that teleports the box turned a quarter about y.
const TURN_AS: &str = "int seen = 0;
void tick(const RigidBody& body) {
    if (body.ccd) {
        seen += 1;
        if (seen == 30) {
            teleport_rotated(4.0, 5.0, 1.0, 0.0, 0.7071067811865476, 0.0, 0.7071067811865476);
        }
    }
}
";

/// A temporary project folder with a floor, a box falling from 10 m and the script `file`,
/// removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(file: &str, script: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "atlas-runtime-script-teleport-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        std::fs::create_dir_all(dir.join("scripts")).unwrap();
        std::fs::write(
            dir.join("project.atl"),
            "//! atlas project 1\n{ name: \"level\", engine_api: \"0.1..0.2\", trust: \"full\", \
             entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
        )
        .unwrap();
        std::fs::write(dir.join("settings.atl"), "//! atlas settings 1\n{}\n").unwrap();
        std::fs::write(dir.join("scenes/main.atl"), level()).unwrap();
        std::fs::write(dir.join("scripts").join(file), script).unwrap();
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

fn body(id: &str, kind: &str, ccd: bool, position: Vec3, half: Vec3) -> String {
    format!(
        "    {{ id: \"{id}\", transform: {{ position: [{:?}, {:?}, {:?}] }}, \
         RigidBody: {{ kind: \"{kind}\", ccd: {ccd} }}, \
         Collider: {{ shape: \"box\", half_extents: {{ x: {:?}, y: {:?}, z: {:?} }}, radius: 0.0, \
         half_height: 0.0, boxes: [], friction: 0.5, restitution: 0.0, density: 1000.0 }} }},\n",
        position.x, position.y, position.z, half.x, half.y, half.z
    )
}

fn level() -> String {
    let mut out = body(
        "ent_floor",
        "static",
        false,
        Vec3::new(0.0, -0.5, 0.0),
        Vec3::new(20.0, 0.5, 20.0),
    );
    out.push_str(&body(
        "ent_crate",
        "dynamic",
        true,
        Vec3::new(0.0, 10.0, 0.0),
        Vec3::splat(0.5),
    ));
    format!("//! atlas scene 1\n{{\n  entities: [\n{out}  ],\n}}\n")
}

fn find(run: &mut ProjectRun, id: &str) -> Entity {
    let mut found = None;
    let world = &mut run.host.sim_mut().world;
    world
        .for_each::<(&SceneId,)>(|entity, (scene_id,)| {
            if scene_id.0 == id {
                found = Some(entity);
            }
        })
        .unwrap();
    found.unwrap()
}

fn pose(run: &mut ProjectRun) -> (Vec3, Quat) {
    let entity = find(run, "ent_crate");
    let local = run
        .host
        .sim()
        .world
        .get::<LocalTransform>(entity)
        .unwrap()
        .0;
    (local.translation, local.rotation)
}

fn play(run: &mut ProjectRun, ticks: u64) {
    let mut raw = InputState::default();
    for _ in 0..ticks {
        raw.begin_frame();
        run.feed(&raw);
        run.step().unwrap();
    }
}

fn start(folder: &Folder, threads: usize) -> ProjectRun {
    run_project(folder.path(), |p| {
        p.threads(threads);
    })
    .unwrap()
}

#[test]
fn a_script_teleports_a_falling_body_with_its_velocity_cleared() {
    for (file, script) in [("respawn.as", RESPAWN_AS), ("respawn.lua", RESPAWN_LUA)] {
        let folder = Folder::new(file, script);
        let mut run = start(&folder, 1);
        play(&mut run, AT - 1);
        let (before, _) = pose(&mut run);
        assert!(
            before.y > 6.0 && before.y < 10.0,
            "{file}: falling {before:?}"
        );
        play(&mut run, 1);
        let (moved, _) = pose(&mut run);
        assert!(
            (moved.x - 4.0).abs() < 1e-9 && (moved.z - 1.0).abs() < 1e-9,
            "{file}: at the new place {moved:?}"
        );
        // One step of gravity from rest is about 3 mm; the speed of the fall (about 4.8 m/s,
        // 80 mm a tick) is gone.
        assert!(
            moved.y <= 5.0 && moved.y > 5.0 - 0.01,
            "{file}: its velocity was cleared {moved:?}"
        );
        play(&mut run, 240);
        let (rest, _) = pose(&mut run);
        assert!((rest.y - 0.5).abs() < 0.02, "{file}: rests {rest:?}");
        assert!(
            (rest.x - 4.0).abs() < 0.05 && (rest.z - 1.0).abs() < 0.05,
            "{file}: {rest:?}"
        );
    }
}

#[test]
fn a_script_teleport_is_the_same_at_every_thread_count() {
    for (file, script) in [("respawn.as", RESPAWN_AS), ("respawn.lua", RESPAWN_LUA)] {
        let folder = Folder::new(file, script);
        let mut one = start(&folder, 1);
        play(&mut one, 120);
        let hash = one.physics_hash().unwrap();
        let report = one.report().unwrap();
        let mut four = start(&folder, 4);
        play(&mut four, 120);
        assert_eq!(four.physics_hash(), Some(hash), "{file}: 4 threads");
        assert_eq!(four.report().unwrap(), report, "{file}");
        let still = Folder::new(file, &script.replace("30", "1000"));
        let mut plain = start(&still, 1);
        play(&mut plain, 120);
        assert_ne!(
            plain.physics_hash(),
            Some(hash),
            "{file}: the teleport is in the hash"
        );
    }
}

#[test]
fn a_script_teleport_can_turn_the_body() {
    let folder = Folder::new("turn.as", TURN_AS);
    let mut run = start(&folder, 1);
    play(&mut run, AT);
    let (moved, rotation) = pose(&mut run);
    assert!((moved.x - 4.0).abs() < 1e-9, "{moved:?}");
    let quarter = Quat::from_rotation_y(std::f64::consts::FRAC_PI_2);
    assert!(
        rotation.dot(quarter).abs() > 1.0 - 1e-6,
        "{rotation:?} is a quarter turn about y"
    );
}

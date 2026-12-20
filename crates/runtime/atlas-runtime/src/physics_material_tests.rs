//! Physics materials in a run (PX-2): a collider that names a `physics_material` document uses
//! its values instead of its own, colliders share one read of it, a path that does not exist or
//! a document that does not read is `ATL-PHYS-0015` naming the entity, and a collider without one
//! keeps the state hash it had before.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use atlas_assets::{reach, CookRules, PackManifest, PackWriter, Project};
use atlas_ecs::World;
use atlas_format::Limits;
use atlas_math::{Transform, Vec3};
use atlas_physics::rapier::RapierBackend;
use atlas_physics::{CombineRule, Material, PhysicsSettings};
use atlas_project::ProjectRules;
use atlas_scene::LocalTransform;

use crate::content::{ContentSource, PackSource, Writes};
use crate::physics::{
    wanted, Collider, ColliderPart, Colliders, PhysicsMaterials, RigidBody, Wanted,
};
use crate::physics_world::Physics;
use crate::project::{run_project, run_source, ProjectRun};

/// A temporary project folder with a scene and the files `extra` (path, text), removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(scene: &str, extra: &[(&str, &str)]) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "atlas-runtime-physics-material-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        std::fs::write(
            dir.join("project.atl"),
            "//! atlas project 1\n{ name: \"surfaces\", engine_api: \"0.1..0.2\", trust: \"full\", \
             entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
        )
        .unwrap();
        std::fs::write(dir.join("settings.atl"), "//! atlas settings 1\n{}\n").unwrap();
        std::fs::write(dir.join("scenes/main.atl"), scene).unwrap();
        for (path, text) in extra {
            let file = dir.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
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

const RUBBER: &str =
    "//! atlas physics_material 1\n{ friction: 1.5, restitution: 0.8, density: 300.0, \
                      friction_combine: \"average\", restitution_combine: \"average\" }\n";

/// A collider body; `surface` is the text after `boxes: [],` in the `Collider` (the
/// `material` and the own values).
fn body(id: &str, kind: &str, y: f64, half: f64, surface: &str) -> String {
    format!(
        "    {{ id: \"{id}\", transform: {{ position: [0.0, {y:?}, 0.0] }}, \
         RigidBody: {{ kind: \"{kind}\", ccd: false }}, Collider: {{ shape: \"box\", \
         half_extents: {{ x: {half:?}, y: 0.5, z: {half:?} }}, radius: 0.0, half_height: 0.0, \
         boxes: [], {surface} }} }},\n"
    )
}

const OWN: &str = "friction: 0.5, restitution: 0.0, density: 1000.0";

fn scene(entities: &str) -> String {
    format!(
        "//! atlas scene 1\n{{\n  entities: [\n{}{entities}  ],\n}}\n",
        body("ent_floor", "static", -0.5, 20.0, OWN)
    )
}

fn run(folder: &Folder, threads: usize, ticks: u32) -> ProjectRun {
    let mut run = run_project(folder.path(), |p| {
        p.threads(threads);
    })
    .unwrap();
    for _ in 0..ticks {
        run.step().unwrap();
    }
    run
}

fn rubber() -> Material {
    Material {
        friction: 1.5,
        restitution: 0.8,
        density: 300.0,
        ..Material::default()
    }
}

fn at(x: f64) -> LocalTransform {
    LocalTransform(Transform {
        translation: Vec3::new(x, 0.0, 0.0),
        ..Transform::default()
    })
}

/// The materials of the colliders of the one body `wanted` builds for `world`.
fn materials_of(world: &mut World, physics: &Physics) -> Vec<Material> {
    let built = wanted(world, physics).unwrap();
    let (_, desc) = built.into_iter().next().unwrap();
    match desc {
        Ok(Wanted::Body(desc)) => desc.colliders.iter().map(|c| c.material).collect(),
        _ => Vec::new(),
    }
}

#[test]
fn a_collider_with_a_material_uses_its_values() {
    let ice = Material {
        friction: 0.02,
        restitution: 0.1,
        density: 917.0,
        friction_combine: CombineRule::Min,
        restitution_combine: CombineRule::Multiply,
    };
    let backend = RapierBackend::new(PhysicsSettings::default()).unwrap();
    let materials = PhysicsMaterials::default().with("materials/ice.atl", Ok(ice));
    let physics = Physics::new(Box::new(backend)).with_materials(materials);
    let mut world = World::new();
    let own = Collider {
        friction: 0.9,
        restitution: 0.5,
        density: 10.0,
        ..Collider::default()
    };
    let part = ColliderPart {
        friction: 0.7,
        restitution: 0.3,
        density: 50.0,
        ..ColliderPart::default()
    };
    world
        .spawn((
            RigidBody::default(),
            Collider {
                material: "materials/ice.atl".to_owned(),
                ..own.clone()
            },
            Colliders {
                parts: vec![
                    ColliderPart {
                        material: "materials/ice.atl".to_owned(),
                        ..part.clone()
                    },
                    part,
                ],
            },
            at(0.0),
        ))
        .unwrap();
    let found = materials_of(&mut world, &physics);
    let part_own = Material {
        friction: 0.7,
        restitution: 0.3,
        density: 50.0,
        ..Material::default()
    };
    assert_eq!(found, vec![ice, ice, part_own], "named, named, own");

    // Without a material the collider keeps its own values.
    let mut world = World::new();
    world
        .spawn((RigidBody::default(), own.clone(), at(0.0)))
        .unwrap();
    let own_material = Material {
        friction: 0.9,
        restitution: 0.5,
        density: 10.0,
        ..Material::default()
    };
    assert_eq!(materials_of(&mut world, &physics), vec![own_material]);

    // In a run: a box of the rubber document moves as a box with the same values of its own,
    // and not as a box of the defaults.
    let named = Folder::new(
        &scene(&body(
            "ent_rubber",
            "dynamic",
            3.0,
            0.5,
            &format!("material: \"materials/rubber.atl\", {OWN}"),
        )),
        &[("materials/rubber.atl", RUBBER)],
    );
    let inline = Folder::new(
        &scene(&body(
            "ent_rubber",
            "dynamic",
            3.0,
            0.5,
            "friction: 1.5, restitution: 0.8, density: 300.0",
        )),
        &[],
    );
    let plain = Folder::new(&scene(&body("ent_rubber", "dynamic", 3.0, 0.5, OWN)), &[]);
    let mut named_run = run(&named, 1, 90);
    assert!(named_run.diagnostic_lines().unwrap().is_empty());
    let hash = named_run.physics_hash().unwrap();
    assert_eq!(run(&inline, 1, 90).physics_hash(), Some(hash));
    assert_ne!(run(&plain, 1, 90).physics_hash(), Some(hash));
    assert_eq!(
        run(&named, 4, 90).physics_hash(),
        Some(hash),
        "the same at 4 threads"
    );
    assert_eq!(
        named_run
            .physics()
            .unwrap()
            .materials()
            .get("materials/rubber.atl"),
        Some(rubber())
    );
}

#[test]
fn an_unknown_material_path_is_a_coded_error() {
    let missing = body(
        "ent_lostbox",
        "dynamic",
        2.0,
        0.5,
        &format!("material: \"materials/none.atl\", {OWN}"),
    );
    let folder = Folder::new(&scene(&missing), &[]);
    let mut run = run(&folder, 1, 3);
    let lines = run.diagnostic_lines().unwrap();
    assert_eq!(lines.len(), 1, "named once: {lines:?}");
    for part in [
        "ATL-PHYS-0015",
        "materials/none.atl",
        "entity ent_lostbox",
        "system physics.step",
    ] {
        assert!(lines[0].contains(part), "{part}: {lines:?}");
    }
    assert_eq!(run.physics().unwrap().bodies(), 1, "the floor only");

    // A body spawned later that names a material the scene did not name at load is refused
    // the same way.
    run.host
        .sim_mut()
        .world
        .spawn((
            RigidBody::default(),
            Collider {
                material: "materials/later.atl".to_owned(),
                ..Collider::default()
            },
            at(5.0),
        ))
        .unwrap();
    run.step().unwrap();
    let lines = run.diagnostic_lines().unwrap();
    assert!(
        lines
            .iter()
            .any(|l| l.contains("ATL-PHYS-0015") && l.contains("materials/later.atl")),
        "{lines:?}"
    );
    assert_eq!(run.physics().unwrap().bodies(), 1, "still the floor only");

    // A document that does not read, and one out of range, are the same code.
    for text in [
        "friction 0.4",
        "//! atlas physics_material 1\n{ restitution: 2.0 }\n",
    ] {
        let folder = Folder::new(
            &scene(&body(
                "ent_bentbox",
                "dynamic",
                2.0,
                0.5,
                &format!("material: \"materials/bent.atl\", {OWN}"),
            )),
            &[("materials/bent.atl", text)],
        );
        let mut run = self::run(&folder, 1, 1);
        let lines = run.diagnostic_lines().unwrap();
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(
            lines[0].contains("ATL-PHYS-0015") && lines[0].contains("materials/bent.atl"),
            "{lines:?}"
        );
        assert_eq!(run.physics().unwrap().bodies(), 1, "the floor only");
    }
}

#[test]
fn two_colliders_share_one_material() {
    let named = format!("material: \"materials/rubber.atl\", {OWN}");
    let entities = body("ent_first", "dynamic", 2.0, 0.5, &named)
        + &format!(
            "    {{ id: \"ent_second\", transform: {{ position: [3.0, 2.0, 0.0] }}, \
         RigidBody: {{ kind: \"dynamic\", ccd: false }}, Colliders: {{ parts: [{{ shape: \
         \"sphere\", half_extents: {{ x: 0.5, y: 0.5, z: 0.5 }}, radius: 0.5, half_height: 0.0, \
         position: {{ x: 0.0, y: 0.0, z: 0.0 }}, rotation: {{ x: 0.0, y: 0.0, z: 0.0, w: 1.0 }}, \
         {named}, sensor: false, layers: \"\", mask: \"\" }}] }} }},\n"
        );
    let folder = Folder::new(&scene(&entities), &[("materials/rubber.atl", RUBBER)]);
    let mut one = run(&folder, 1, 60);
    assert!(one.diagnostic_lines().unwrap().is_empty());
    let physics = one.physics().unwrap();
    assert_eq!(physics.bodies(), 3);
    assert_eq!(physics.materials().len(), 1, "one read for both");
    assert!(!physics.materials().is_empty());
    assert_eq!(
        physics.materials().get("materials/rubber.atl"),
        Some(rubber())
    );
    assert_eq!(
        run(&folder, 4, 60).physics_hash(),
        one.physics_hash(),
        "the same at 4 threads"
    );
}

/// A pack of everything the cook rules of a project reach from the manifest of `folder`.
fn pack_of(folder: &Folder) -> Arc<dyn ContentSource> {
    let project = Project::open(folder.path()).unwrap();
    let rules: [&dyn CookRules; 1] = [&ProjectRules];
    let reached = reach(&project, &["project.atl"], &rules, &Limits::default()).unwrap();
    assert!(reached.problems.is_empty(), "{:?}", reached.problems);
    let mut writer = PackWriter::new(PackManifest {
        engine_version: "0.1.0".to_owned(),
        entry_scene: "scenes/main.atl".to_owned(),
        seed: crate::project::RUN_SEED,
        tick_rate: crate::project::RATE_HZ,
        features: Vec::new(),
    });
    for (path, kind) in &reached.files {
        let bytes = std::fs::read(folder.path().join(path.as_str())).unwrap();
        writer.add(path.as_str(), *kind, bytes).unwrap();
    }
    Arc::new(PackSource::open("game.atlaspack", writer.finish().unwrap()).unwrap())
}

/// L-runtime-56: the floor of an export whose `Colliders` part names a material is there.
#[test]
fn a_pack_run_uses_the_material_of_a_collider_part() {
    let floor = format!(
        "    {{ id: \"ent_ground\", transform: {{ position: [0.0, 1.0, 0.0] }}, RigidBody: {{ \
         kind: \"static\", ccd: false }}, Colliders: {{ parts: [{{ shape: \"box\", half_extents: {{ x: 5.0, \
         y: 0.5, z: 5.0 }}, material: \"materials/rubber.atl\", {OWN}, sensor: false, layers: \
         \"\", mask: \"\" }}] }} }},\n{}",
        body("ent_crate", "dynamic", 2.5, 0.5, OWN)
    );
    let folder = Folder::new(&scene(&floor), &[("materials/rubber.atl", RUBBER)]);
    let user = folder.path().join("user");
    let mut packed = run_source(pack_of(&folder), &Writes::User(user), |_| {}).unwrap();
    for _ in 0..60 {
        packed.step().unwrap();
    }
    assert!(packed.diagnostic_lines().unwrap().is_empty());
    assert_eq!(packed.physics().unwrap().bodies(), 3);
    assert_eq!(
        packed.physics_hash(),
        run(&folder, 1, 60).physics_hash(),
        "the pack plays as the folder"
    );
}

#[test]
fn a_collider_without_a_material_keeps_the_state_hash() {
    let with_key = Folder::new(
        &scene(&body(
            "ent_plain",
            "dynamic",
            3.0,
            0.5,
            &format!("material: \"\", {OWN}"),
        )),
        &[],
    );
    let without = Folder::new(&scene(&body("ent_plain", "dynamic", 3.0, 0.5, OWN)), &[]);
    let hash = run(&without, 1, 60).physics_hash();
    assert_eq!(run(&with_key, 1, 60).physics_hash(), hash);
    let plain = run(&without, 1, 0);
    assert_eq!(
        plain.physics().unwrap().materials().len(),
        0,
        "nothing read"
    );
    assert!(plain.physics().unwrap().materials().is_empty());
}

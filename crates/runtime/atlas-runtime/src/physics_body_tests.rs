//! Body parameters in a run (PX-3): a `RigidBody`'s mass, gravity scale, damping, sleep and
//! locked axes reach its body, an unknown axis is `ATL-PHYS-0006` naming the entity, and a scene
//! written before them keeps its state hash.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]
#![expect(
    clippy::float_cmp,
    reason = "a value given is the value the body gets, bit for bit"
)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_ecs::World;
use atlas_math::Transform;
use atlas_physics::rapier::RapierBackend;
use atlas_physics::{Axes, BodyDesc, Mass, PhysicsBackend, PhysicsSettings};
use atlas_scene::LocalTransform;

use crate::physics::{lock_axes, wanted, Collider, RigidBody, Wanted};
use crate::physics_world::Physics;
use crate::project::{run_project, ProjectRun};

/// A temporary project folder with one scene, removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(scene: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "atlas-runtime-physics-body-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        std::fs::write(
            dir.join("project.atl"),
            "//! atlas project 1\n{ name: \"bodies\", engine_api: \"0.1..0.2\", trust: \"full\", \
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

/// The description `wanted` builds for one entity of `body` and a default `Collider`.
fn desc_of(body: RigidBody) -> BodyDesc {
    let backend = RapierBackend::new(PhysicsSettings::default()).unwrap();
    let physics = Physics::new(Box::new(backend));
    let mut world = World::new();
    world
        .spawn((
            body,
            Collider::default(),
            LocalTransform(Transform::default()),
        ))
        .unwrap();
    let built = wanted(&mut world, &physics).unwrap();
    let (_, desc) = built.into_iter().next().unwrap();
    let body = match desc.unwrap() {
        Wanted::Body(desc) => Some(desc),
        Wanted::Character(_) => None,
    };
    body.unwrap()
}

#[test]
fn rigid_body_mass_overrides_density() {
    let shaped = desc_of(RigidBody::default());
    assert_eq!(
        shaped.mass,
        Mass::FromShape,
        "0 takes the colliders' density"
    );
    let heavy = desc_of(RigidBody {
        mass: 5.0,
        ..RigidBody::default()
    });
    assert_eq!(heavy.mass, Mass::Total(5.0));
    let mut world = RapierBackend::new(PhysicsSettings::default()).unwrap();
    let id = world.add_body(&heavy).unwrap();
    assert!((world.body(id).unwrap().mass - 5.0).abs() < 1e-9);
    let id = world.add_body(&shaped).unwrap();
    assert!((world.body(id).unwrap().mass - 1000.0).abs() < 1e-9);
}

#[test]
fn rigid_body_parameters_reach_the_body() {
    let desc = desc_of(RigidBody {
        gravity_scale: -0.5,
        linear_damping: 0.25,
        angular_damping: 3.0,
        can_sleep: false,
        lock_position: "y".to_owned(),
        lock_rotation: " x ,z".to_owned(),
        ..RigidBody::default()
    });
    assert_eq!(desc.gravity_scale, -0.5);
    assert_eq!(desc.linear_damping, 0.25);
    assert_eq!(desc.angular_damping, 3.0);
    assert!(!desc.can_sleep);
    let y = Axes {
        x: false,
        y: true,
        z: false,
    };
    let xz = Axes {
        x: true,
        y: false,
        z: true,
    };
    assert_eq!((desc.lock_position, desc.lock_rotation), (y, xz));

    let plain = desc_of(RigidBody::default());
    assert_eq!(plain.gravity_scale, 1.0);
    assert_eq!(plain.linear_damping, 0.0);
    assert_eq!(plain.angular_damping, 0.0);
    assert!(plain.can_sleep);
    assert_eq!(plain.lock_position, Axes::default());
    assert_eq!(plain.lock_rotation, Axes::default());

    let all = Axes {
        x: true,
        y: true,
        z: true,
    };
    assert_eq!(lock_axes("z, y, x").unwrap(), all);
    assert!(lock_axes("x,x").unwrap().x);
    assert_eq!(lock_axes("").unwrap(), Axes::default());
    assert_eq!(lock_axes(" , ").unwrap(), Axes::default());
}

#[test]
fn an_unknown_lock_axis_is_a_coded_error() {
    for list in ["w", "x, up", "X", "xy"] {
        let error = lock_axes(list).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-PHYS-0006", "{list}");
        assert!(error.to_string().contains("x, y, z"), "{error}");
    }
    let folder = Folder::new(&scene(
        "RigidBody: { kind: \"dynamic\", ccd: false, lock_rotation: \"w\" }",
    ));
    let mut run = run(&folder, 1, 2);
    let lines = run.diagnostic_lines().unwrap();
    assert_eq!(lines.len(), 1, "named once: {lines:?}");
    for part in ["ATL-PHYS-0006", "`w`", "entity ent_turner"] {
        assert!(lines[0].contains(part), "{part}: {lines:?}");
    }
    assert_eq!(run.physics().unwrap().bodies(), 0);
}

fn scene(rigid_body: &str) -> String {
    format!(
        "//! atlas scene 1\n{{\n  entities: [\n    {{ id: \"ent_turner\", transform: {{ \
         position: [0.0, 3.0, 0.0] }}, {rigid_body}, Collider: {{ shape: \"box\", half_extents: \
         {{ x: 0.5, y: 0.5, z: 0.5 }}, radius: 0.0, half_height: 0.0, boxes: [], friction: 0.5, \
         restitution: 0.0, density: 1000.0 }} }},\n  ],\n}}\n"
    )
}

#[test]
fn a_scene_without_body_parameters_keeps_its_hash() {
    let old = Folder::new(&scene("RigidBody: { kind: \"dynamic\", ccd: false }"));
    let spelled = Folder::new(&scene(
        "RigidBody: { kind: \"dynamic\", ccd: false, mass: 0.0, gravity_scale: 1.0, \
         linear_damping: 0.0, angular_damping: 0.0, can_sleep: true, lock_position: \"\", \
         lock_rotation: \"\" }",
    ));
    let floating = Folder::new(&scene(
        "RigidBody: { kind: \"dynamic\", ccd: false, gravity_scale: 0.0 }",
    ));
    let mut first = run(&old, 1, 30);
    assert!(first.diagnostic_lines().unwrap().is_empty());
    let hash = first.physics_hash();
    assert!(hash.is_some());
    assert_eq!(run(&spelled, 1, 30).physics_hash(), hash);
    assert_eq!(
        run(&old, 4, 30).physics_hash(),
        hash,
        "the same at 4 threads"
    );
    let other = run(&floating, 1, 30).physics_hash();
    assert_ne!(other, hash, "the parameters reach the run");
    assert_eq!(run(&floating, 4, 30).physics_hash(), other);
}

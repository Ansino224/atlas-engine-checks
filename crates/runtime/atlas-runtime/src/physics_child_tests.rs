//! Bodies under a parent and components changed at run time (L-runtime-19): a body entity with
//! a `Parent` takes part in the run at its world place (its local transform composed with its
//! parents'), a dynamic one writes its local place back, a kinematic one follows its parent, and
//! a `RigidBody` or `Collider` changed by a system after the body was made is read again, the
//! body keeping its place and velocity.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]
#![expect(
    clippy::float_cmp,
    reason = "the places are exact: whole numbers and half turns"
)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_ecs::{Entity, World};
use atlas_math::{Quat, Vec3};
use atlas_physics::{BodyKind, BodyState};
use atlas_scene::LocalTransform;
use atlas_sim::System;

use crate::physics::{CharacterController, Collider, Physics, RigidBody};
use crate::project::{run_project, ProjectRun, SceneId};

/// A temporary project folder, removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(scene: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("atlas-runtime-child-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        std::fs::write(
            dir.join("project.atl"),
            "//! atlas project 1\n{ name: \"family\", engine_api: \"0.1..0.2\", trust: \"full\", \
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

fn body(id: &str, kind: &str, transform: &str) -> String {
    format!(
        "    {{ id: \"{id}\", transform: {{ {transform} }}, RigidBody: {{ kind: \"{kind}\", \
         ccd: false }}, Collider: {{ shape: \"box\", half_extents: {{ x: 0.5, y: 0.5, z: 0.5 }}, \
         radius: 0.0, half_height: 0.0, boxes: [], friction: 0.5, restitution: 0.0, \
         density: 1000.0 }} }},\n"
    )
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

/// The state of the body of the entity `id`.
fn state(run: &mut ProjectRun, id: &str) -> BodyState {
    let entity = find(&mut run.host.sim_mut().world, id);
    let physics = run.physics().unwrap();
    let body = physics.body_of(entity).unwrap();
    physics.backend().body(body).unwrap()
}

fn local(run: &mut ProjectRun, id: &str) -> LocalTransform {
    let world = &mut run.host.sim_mut().world;
    let entity = find(world, id);
    *world.get::<LocalTransform>(entity).unwrap()
}

/// A holder turned half a turn about y at x = 10 with a dynamic box 2 m along its x and 20 m
/// up, and a mover at the origin (moved by the test's system) with a kinematic box 5 m along z.
fn family() -> String {
    let mut out = String::from(
        "    { id: \"ent_holder\", transform: { position: [10.0, 0.0, 0.0], \
         rotation: [0.0, 1.0, 0.0, 0.0] } },\n",
    );
    out.push_str(&body(
        "ent_dropped",
        "dynamic",
        "position: [2.0, 20.0, 0.0]",
    ));
    out.push_str("    { id: \"ent_mover\", transform: { position: [0.0, 0.0, 0.0] } },\n");
    out.push_str(&body(
        "ent_carried",
        "kinematic",
        "position: [0.0, 0.0, 5.0]",
    ));
    format!(
        "//! atlas scene 1\n{{\n  entities: [\n{out}  ],\n  relations: [\n    \
         {{ kind: \"parent\", from: \"ent_dropped\", to: \"ent_holder\" }},\n    \
         {{ kind: \"parent\", from: \"ent_carried\", to: \"ent_mover\" }},\n  ],\n}}\n"
    )
}

/// Moves the entity `ent_mover` one metre along x each tick.
fn mover() -> System {
    System::new("mover", |ctx| {
        let entity = find(ctx.world, "ent_mover");
        if let Some(local) = ctx.world.get_mut::<LocalTransform>(entity) {
            local.0.translation.x += 1.0;
        }
        Ok(())
    })
}

#[test]
fn a_child_body_is_placed_and_moved_in_the_world_of_its_parents() {
    let folder = Folder::new(&family());
    let mut run = run_project(folder.path(), |p| {
        p.add(mover());
    })
    .unwrap();
    run.step().unwrap();
    let dropped = state(&mut run, "ent_dropped");
    // Half a turn about y maps the local x = 2 to x = -2 from the holder at x = 10.
    assert_eq!(
        (dropped.position.x, dropped.position.z),
        (8.0, 0.0),
        "the body starts at its world place"
    );
    assert!(dropped.position.y < 20.0 && dropped.position.y > 19.9);
    assert_eq!(dropped.rotation, Quat::from_xyzw(0.0, 1.0, 0.0, 0.0));
    // The write-back is local: back through the holder's place.
    let back = local(&mut run, "ent_dropped");
    assert_eq!(back.0.translation.x, 2.0, "{back:?}");
    assert_eq!(back.0.translation.y, dropped.position.y);
    assert_eq!(back.0.rotation, Quat::IDENTITY);
    for tick in 1..=3 {
        let carried = state(&mut run, "ent_carried");
        assert_eq!(
            carried.position,
            Vec3::new(f64::from(tick), 0.0, 5.0),
            "the kinematic child follows its parent (tick {tick})"
        );
        run.step().unwrap();
    }
    assert_eq!(
        local(&mut run, "ent_carried").0.translation,
        Vec3::new(0.0, 0.0, 5.0),
        "a kinematic body's local transform is its own"
    );
}

/// At tick 3 the box's collider doubles in size; at tick 6 the box becomes static.
fn changer() -> System {
    System::new("changer", |ctx| {
        let entity = find(ctx.world, "ent_dropped");
        if ctx.tick == 3 {
            if let Some(collider) = ctx.world.get_mut::<Collider>(entity) {
                collider.half_extents = Vec3::splat(1.0);
            }
        }
        if ctx.tick == 6 {
            if let Some(body) = ctx.world.get_mut::<RigidBody>(entity) {
                "static".clone_into(&mut body.kind);
            }
        }
        Ok(())
    })
}

#[test]
fn a_rigid_body_or_collider_changed_in_a_run_is_read_again() {
    let scene = format!(
        "//! atlas scene 1\n{{\n  entities: [\n{}  ],\n}}\n",
        body("ent_dropped", "dynamic", "position: [0.0, 20.0, 0.0]")
    );
    let folder = Folder::new(&scene);
    let mut run = run_project(folder.path(), |p| {
        p.add(changer());
    })
    .unwrap();
    for _ in 0..3 {
        run.step().unwrap();
    }
    let before = state(&mut run, "ent_dropped");
    assert_eq!(before.mass, 1000.0, "a 1 m box of density 1000");
    run.step().unwrap();
    let after = state(&mut run, "ent_dropped");
    assert_eq!(
        after.mass, 8000.0,
        "the 2 m box: the collider was read again"
    );
    let fall = before.linear_velocity.y - after.linear_velocity.y;
    assert!(
        (fall - 9.81 / 60.0).abs() < 1e-9,
        "the velocity is kept across the rebuild: {before:?} then {after:?}"
    );
    assert!(
        after.position.y < before.position.y,
        "it falls on from where it was"
    );
    for _ in 0..3 {
        run.step().unwrap();
    }
    let stopped = state(&mut run, "ent_dropped");
    assert_eq!(stopped.kind, BodyKind::Static, "the kind was read again");
    run.step().unwrap();
    assert_eq!(state(&mut run, "ent_dropped").position, stopped.position);
    let physics: &Physics = run.physics().unwrap();
    assert_eq!(physics.bodies(), 1, "the old body left the world");
}

#[test]
fn a_dynamic_body_under_a_dynamic_body_is_written_after_its_parent() {
    // The child comes first in the scene, so its entity is the lower one: the write-back must
    // still take the parent's pose of this step.
    let mut out = body("ent_upper", "dynamic", "position: [0.0, 3.0, 0.0]");
    out.push_str(&body("ent_lower", "dynamic", "position: [0.0, 20.0, 0.0]"));
    let scene = format!(
        "//! atlas scene 1\n{{\n  entities: [\n{out}  ],\n  relations: [\n    \
         {{ kind: \"parent\", from: \"ent_upper\", to: \"ent_lower\" }},\n  ],\n}}\n"
    );
    let folder = Folder::new(&scene);
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    for _ in 0..5 {
        run.step().unwrap();
        let (upper, lower) = (state(&mut run, "ent_upper"), state(&mut run, "ent_lower"));
        let local = local(&mut run, "ent_upper");
        assert_eq!(local.0.translation, upper.position - lower.position);
    }
}

/// Each tick writes the box's collider back unchanged; at tick 3 the broken box gets a shape
/// that exists, and at tick 5 the walker's capsule grows.
fn fixer() -> System {
    System::new("fixer", |ctx| {
        let kept = find(ctx.world, "ent_steady");
        if let Some(collider) = ctx.world.get_mut::<Collider>(kept) {
            collider.friction = 0.5;
        }
        if ctx.tick == 3 {
            let broken = find(ctx.world, "ent_broken");
            if let Some(collider) = ctx.world.get_mut::<Collider>(broken) {
                "box".clone_into(&mut collider.shape);
            }
        }
        if ctx.tick == 5 {
            let walker = find(ctx.world, "ent_walker");
            if let Some(character) = ctx.world.get_mut::<CharacterController>(walker) {
                character.radius = 0.5;
                character.up = Vec3::Z;
            }
        }
        Ok(())
    })
}

#[test]
fn a_refused_body_is_made_once_fixed_and_an_unchanged_write_rebuilds_nothing() {
    let mut out = body("ent_steady", "dynamic", "position: [0.0, 20.0, 0.0]");
    out.push_str(
        &body("ent_broken", "dynamic", "position: [5.0, 20.0, 0.0]").replace("\"box\"", "\"cone\""),
    );
    out.push_str(
        "    { id: \"ent_walker\", transform: { position: [-5.0, 30.0, 0.0] }, \
         CharacterController: { radius: 0.3, half_height: 0.6, skin: 0.02, max_step: 0.35, \
         max_slope: 45.0, snap: 0.3, speed: 2.0, jump_speed: 5.0, gravity: 9.81, \
         up: { x: 0.0, y: 1.0, z: 0.0 } } },\n",
    );
    let scene = format!("//! atlas scene 1\n{{\n  entities: [\n{out}  ],\n}}\n");
    let folder = Folder::new(&scene);
    let mut run = run_project(folder.path(), |p| {
        p.add(fixer());
    })
    .unwrap();
    let body_of = |run: &mut ProjectRun, id: &str| {
        let entity = find(&mut run.host.sim_mut().world, id);
        run.physics().unwrap().body_of(entity)
    };
    run.step().unwrap();
    let kept = body_of(&mut run, "ent_steady").unwrap();
    let walker = body_of(&mut run, "ent_walker").unwrap();
    assert_eq!(
        body_of(&mut run, "ent_broken"),
        None,
        "an unknown shape is refused"
    );
    for _ in 0..3 {
        run.step().unwrap();
    }
    assert!(
        body_of(&mut run, "ent_broken").is_some(),
        "made once its shape exists"
    );
    assert_eq!(
        body_of(&mut run, "ent_steady"),
        Some(kept),
        "the same collider: the same body"
    );
    assert_eq!(body_of(&mut run, "ent_walker"), Some(walker));
    let entity = find(&mut run.host.sim_mut().world, "ent_walker");
    let before = *run.physics().unwrap().character(entity).unwrap();
    for _ in 0..2 {
        run.step().unwrap();
        if body_of(&mut run, "ent_walker") != Some(walker) {
            // Right after it is made again the capsule stands along the new up, not the old.
            let capsule = run.physics().unwrap().body_of(entity).unwrap();
            let turn = run
                .physics()
                .unwrap()
                .backend()
                .body(capsule)
                .unwrap()
                .rotation;
            assert!(turn.dot(Quat::IDENTITY).abs() < 0.9, "{turn:?}");
            break;
        }
    }
    let after = *run.physics().unwrap().character(entity).unwrap();
    assert_ne!(
        body_of(&mut run, "ent_walker"),
        Some(walker),
        "the capsule is made again"
    );
    assert!(
        after.vertical_speed < before.vertical_speed,
        "the character keeps falling: {before:?} then {after:?}"
    );
    let capsule = run.physics().unwrap().body_of(entity).unwrap();
    let state = run.physics().unwrap().backend().body(capsule).unwrap();
    assert_eq!(state.kind, BodyKind::Kinematic);
}

#[test]
fn a_description_carries_the_mask_and_its_text_tells_asks_apart() {
    use crate::physics::{wanted, CollisionLayers, Wanted};
    use crate::physics_desc::{asked_text, made_of, made_text};
    use atlas_math::Transform;
    use atlas_physics::rapier::RapierBackend;
    use atlas_physics::PhysicsSettings;

    let physics = Physics::new(Box::new(
        RapierBackend::new(PhysicsSettings::default()).unwrap(),
    ));
    let mut world = World::new();
    let layers = CollisionLayers {
        layers: "1".to_owned(),
        mask: "2".to_owned(),
        contact_events: false,
    };
    let local = LocalTransform(Transform::default());
    let crate_box = world
        .spawn((
            RigidBody::default(),
            Collider::default(),
            local,
            layers.clone(),
        ))
        .unwrap();
    let walker = world
        .spawn((CharacterController::default(), local, layers))
        .unwrap();
    let mut asked = wanted(&mut world, &physics).unwrap();
    let Ok(Wanted::Body(body)) = asked.remove(&crate_box).unwrap() else {
        panic!("a body");
    };
    let Ok(Wanted::Character(capsule)) = asked.remove(&walker).unwrap() else {
        panic!("a character");
    };
    assert_eq!((body.colliders[0].layers, body.colliders[0].mask), (2, 4));
    assert_eq!(
        (capsule.colliders[0].layers, capsule.colliders[0].mask),
        (2, 4)
    );
    // The text of an ask: the same description gives the same text, another one another.
    let text = asked_text(&Ok(Wanted::Body(body.clone())));
    assert_eq!(text, made_text(false, &made_of(&body)));
    assert_ne!(text, made_text(true, &made_of(&body)));
    assert_ne!(text, asked_text(&Ok(Wanted::Body(capsule.clone()))));
    assert_ne!(text, asked_text(&Ok(Wanted::Character(capsule))));
}

/// The mover's local transform turns non-finite at tick 2; the platform becomes dynamic at tick
/// 4 (its parent's place is finite again then).
fn breaker() -> System {
    System::new("breaker", |ctx| {
        let mover = find(ctx.world, "ent_mover");
        if let Some(local) = ctx.world.get_mut::<LocalTransform>(mover) {
            local.0.translation.x = match ctx.tick {
                2 => f64::NAN,
                3 => 3.0,
                _ => local.0.translation.x + 1.0,
            };
        }
        if ctx.tick == 4 {
            let carried = find(ctx.world, "ent_carried");
            if let Some(body) = ctx.world.get_mut::<RigidBody>(carried) {
                "dynamic".clone_into(&mut body.kind);
            }
        }
        Ok(())
    })
}

#[test]
fn a_parent_that_is_not_finite_holds_its_bodies_and_a_platform_made_dynamic_starts_still() {
    let mut out =
        String::from("    { id: \"ent_mover\", transform: { position: [0.0, 0.0, 0.0] } },\n");
    out.push_str(&body(
        "ent_carried",
        "kinematic",
        "position: [0.0, 10.0, 5.0]",
    ));
    out.push_str(&body(
        "ent_dropped",
        "dynamic",
        "position: [0.0, 20.0, 0.0]",
    ));
    let scene = format!(
        "//! atlas scene 1\n{{\n  entities: [\n{out}  ],\n  relations: [\n    \
         {{ kind: \"parent\", from: \"ent_carried\", to: \"ent_mover\" }},\n    \
         {{ kind: \"parent\", from: \"ent_dropped\", to: \"ent_mover\" }},\n  ],\n}}\n"
    );
    let folder = Folder::new(&scene);
    let mut run = run_project(folder.path(), |p| {
        p.add(breaker());
    })
    .unwrap();
    for _ in 0..3 {
        run.step().unwrap();
        for id in ["ent_carried", "ent_dropped"] {
            let state = state(&mut run, id);
            assert!(state.position.is_finite(), "{id}: {state:?}");
            assert!(local(&mut run, id).is_finite(), "{id}");
        }
    }
    let lines = run.diagnostic_lines().unwrap();
    assert!(
        !lines.iter().any(|l| l.contains("ATL-PHYS-0002")),
        "the step never fails on the parent: {lines:?}"
    );
    run.step().unwrap();
    run.step().unwrap();
    let made = state(&mut run, "ent_carried");
    assert_eq!(made.kind, BodyKind::Dynamic);
    assert!(
        made.linear_velocity.x.abs() < 1e-9,
        "a platform made dynamic does not keep the speed of its pushes: {made:?}"
    );
}

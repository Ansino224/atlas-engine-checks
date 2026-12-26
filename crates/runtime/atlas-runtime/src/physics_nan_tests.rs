//! Non-finite values in a running project (EP-5 of `engine-pitfalls.md`): a body that turns
//! non-finite in a step is taken out of the physics world and named once, the other bodies move
//! exactly as in a run without it, and a NaN local transform written by a project system is
//! refused and named once.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use atlas_core::Result;
use atlas_ecs::{Entity, World};
use atlas_math::{Quat, Real, StateHasher, Vec3};
use atlas_physics::rapier::RapierBackend;
use atlas_physics::{
    BodyDesc, BodyId, BodyState, Capabilities, ContactEvent, ContactImpulse, JointDesc, JointId,
    JointImpulse, Motor, PhysicsBackend, PhysicsSettings, PhysicsState, QueryFilter, RayHit, Shape,
    ShapeHit, StepReport, TeleportVelocity,
};
use atlas_platform::InputState;
use atlas_scene::{LocalTransform, WorldMatrix};
use atlas_sim::System;

use crate::physics::Physics;
use crate::project::{run_project, ProjectRun, SceneId};

/// Which body the [`Poisoned`] backend corrupts: `armed` by a project system, then `broken`
/// from the next step on.
#[derive(Default)]
struct Poison {
    armed: Option<BodyId>,
    broken: Option<BodyId>,
}

/// A backend that runs Rapier but, from the step after a body is armed, reports that body's
/// state as NaN: what a backend whose solver blew up would give. Rapier 0.36 itself resets a
/// velocity that overflows in its solver (measured: a set velocity of `f64::MAX` or `1e200`
/// leaves a finite, still body), so the quarantine is tested through the trait, the way any
/// backend would reach it.
struct Poisoned {
    inner: RapierBackend,
    poison: Arc<Mutex<Poison>>,
}

impl PhysicsBackend for Poisoned {
    fn name(&self) -> &'static str {
        self.inner.name()
    }
    fn capabilities(&self) -> Capabilities {
        self.inner.capabilities()
    }
    fn settings(&self) -> PhysicsSettings {
        self.inner.settings()
    }
    fn tick(&self) -> u64 {
        self.inner.tick()
    }
    fn add_body(&mut self, desc: &BodyDesc) -> Result<BodyId> {
        self.inner.add_body(desc)
    }
    fn remove_body(&mut self, body: BodyId) -> Result<()> {
        self.inner.remove_body(body)
    }
    fn body(&self, body: BodyId) -> Result<BodyState> {
        let mut state = self.inner.body(body)?;
        if self.poison.lock().unwrap().broken == Some(body) {
            state.position.y = Real::NAN;
        }
        Ok(state)
    }
    fn take_moved(&mut self, out: &mut Vec<BodyId>) {
        self.inner.take_moved(out);
    }
    fn set_velocity(&mut self, body: BodyId, linear: Vec3, angular: Vec3) -> Result<()> {
        self.inner.set_velocity(body, linear, angular)
    }
    fn set_kinematic_target(&mut self, body: BodyId, position: Vec3, rotation: Quat) -> Result<()> {
        self.inner.set_kinematic_target(body, position, rotation)
    }
    fn set_pose(
        &mut self,
        body: BodyId,
        position: Vec3,
        rotation: Quat,
        velocity: TeleportVelocity,
    ) -> Result<()> {
        self.inner.set_pose(body, position, rotation, velocity)
    }
    fn apply_force(&mut self, body: BodyId, force: Vec3) -> Result<()> {
        self.inner.apply_force(body, force)
    }
    fn add_loads(&mut self, loads: &[(BodyId, atlas_physics::BodyLoad)]) -> Result<()> {
        self.inner.add_loads(loads)
    }
    fn apply_impulse(&mut self, body: BodyId, impulse: Vec3) -> Result<()> {
        self.inner.apply_impulse(body, impulse)
    }
    fn apply_impulse_at_point(&mut self, body: BodyId, impulse: Vec3, point: Vec3) -> Result<()> {
        self.inner.apply_impulse_at_point(body, impulse, point)
    }
    fn add_joint(&mut self, desc: &JointDesc) -> Result<JointId> {
        self.inner.add_joint(desc)
    }
    fn remove_joint(&mut self, joint: JointId) -> Result<()> {
        self.inner.remove_joint(joint)
    }
    fn joint_bodies(&self, joint: JointId) -> Result<(BodyId, BodyId)> {
        self.inner.joint_bodies(joint)
    }
    fn set_joint_motor(&mut self, joint: JointId, motor: Motor) -> Result<()> {
        self.inner.set_joint_motor(joint, motor)
    }
    fn joint_impulses(&self) -> Vec<JointImpulse> {
        self.inner.joint_impulses()
    }
    fn step(&mut self) -> Result<StepReport> {
        let report = self.inner.step()?;
        let mut poison = self.poison.lock().unwrap();
        if let Some(body) = poison.armed.take() {
            poison.broken = Some(body);
        }
        Ok(report)
    }
    fn contact_impulses(&self) -> &[ContactImpulse] {
        self.inner.contact_impulses()
    }
    fn contact_events(&self) -> &[ContactEvent] {
        self.inner.contact_events()
    }
    fn cast_ray(
        &self,
        origin: Vec3,
        direction: Vec3,
        max_distance: Real,
        filter: QueryFilter,
    ) -> Result<Option<RayHit>> {
        self.inner.cast_ray(origin, direction, max_distance, filter)
    }
    fn cast_shape(
        &self,
        shape: &Shape,
        position: Vec3,
        rotation: Quat,
        direction: Vec3,
        max_distance: Real,
        filter: QueryFilter,
    ) -> Result<Option<ShapeHit>> {
        self.inner
            .cast_shape(shape, position, rotation, direction, max_distance, filter)
    }
    fn overlap(
        &self,
        shape: &Shape,
        position: Vec3,
        rotation: Quat,
        filter: QueryFilter,
    ) -> Result<Vec<BodyId>> {
        self.inner.overlap(shape, position, rotation, filter)
    }
    fn save_state(&self) -> Result<PhysicsState> {
        self.inner.save_state()
    }
    fn restore_state(&mut self, state: &PhysicsState) -> Result<()> {
        self.inner.restore_state(state)
    }
    fn encode_state(&self, state: &PhysicsState) -> Result<Vec<u8>> {
        self.inner.encode_state(state)
    }
    fn decode_state(&self, bytes: &[u8]) -> Result<PhysicsState> {
        self.inner.decode_state(bytes)
    }
    fn state_hash(&self) -> u64 {
        self.inner.state_hash()
    }
}

/// The tick whose project system breaks something.
const AT: u64 = 20;
/// The code of a body taken out of the step.
const BODY_CODE: &str = "ATL-PHYS-0007";
/// The code of a refused local transform.
const TRANSFORM_CODE: &str = "ATL-SCENE-0018";

/// A temporary project folder, removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(scene: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("atlas-runtime-nan-{}-{n}", std::process::id()));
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

fn scene(entities: &str) -> String {
    format!("//! atlas scene 1\n{{\n  entities: [\n{entities}  ],\n}}\n")
}

/// A floor, two boxes that fall and settle, and (with `bad`) a box high in the air far from
/// them, listed last so the other entities keep their slots.
fn falling(bad: bool) -> String {
    let mut out = body(
        "ent_floor",
        "static",
        Vec3::new(0.0, -0.5, 0.0),
        Vec3::new(60.0, 0.5, 60.0),
    );
    out.push_str(&body(
        "ent_crate",
        "dynamic",
        Vec3::new(0.0, 3.0, 0.0),
        Vec3::splat(0.5),
    ));
    out.push_str(&body(
        "ent_block",
        "dynamic",
        Vec3::new(-3.0, 1.5, 2.0),
        Vec3::splat(0.4),
    ));
    if bad {
        out.push_str(&body(
            "ent_broken",
            "dynamic",
            Vec3::new(30.0, 80.0, 0.0),
            Vec3::splat(0.5),
        ));
    }
    scene(&out)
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

/// A run on the [`Poisoned`] backend whose project, at tick [`AT`], arms `ent_broken` (when
/// the scene has it): its state is no longer finite after that tick's step.
fn run_breaking(folder: &Folder, threads: usize) -> ProjectRun {
    let poison = Arc::new(Mutex::new(Poison::default()));
    let arm = Arc::clone(&poison);
    let mut run = run_project(folder.path(), |p| {
        p.threads(threads);
        p.add(System::new("breaker", move |ctx| {
            if ctx.tick != AT {
                return Ok(());
            }
            let Some(entity) = find(ctx.world, "ent_broken") else {
                return Ok(());
            };
            let physics = ctx
                .resources
                .get::<Physics>()
                .ok_or_else(|| atlas_core::AtlasError::NotFound("physics".to_owned()))?;
            arm.lock().unwrap().armed = physics.body_of(entity);
            Ok(())
        }));
    })
    .unwrap();
    let resources = &mut run.host.sim_mut().resources;
    let settings = resources.get::<Physics>().unwrap().backend().settings();
    let inner = RapierBackend::new(settings).unwrap();
    resources.insert(Physics::new(Box::new(Poisoned { inner, poison })));
    run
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

/// A hash of the local transform and world matrix of every scene entity but `ent_broken`, by
/// scene id.
fn others_hash(run: &mut ProjectRun) -> u64 {
    let world = &mut run.host.sim_mut().world;
    let mut rows = Vec::new();
    world
        .for_each::<(&SceneId, &LocalTransform, &WorldMatrix)>(|_, (id, local, matrix)| {
            if id.0 != "ent_broken" {
                rows.push((id.0.clone(), local.0, matrix.0));
            }
        })
        .unwrap();
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    let mut hasher = StateHasher::new();
    for (id, local, matrix) in rows {
        hasher.write(id.as_bytes());
        let t = local.translation.to_array();
        let r = local.rotation.to_array();
        let s = local.scale.to_array();
        for v in t.iter().chain(&r).chain(&s).chain(&matrix.to_cols_array()) {
            hasher.write_f64(*v);
        }
    }
    hasher.finish()
}

fn finite(local: &LocalTransform) -> bool {
    local.0.translation.is_finite() && local.0.rotation.is_finite() && local.0.scale.is_finite()
}

#[test]
fn a_body_that_becomes_non_finite_is_quarantined_and_named() {
    let folder = Folder::new(&falling(true));
    let mut run = run_breaking(&folder, 1);
    play(&mut run, AT);
    assert!(lines_with(&mut run, BODY_CODE).is_empty());
    let world = &mut run.host.sim_mut().world;
    let broken = find(world, "ent_broken").unwrap();
    let before = *world.get::<LocalTransform>(broken).unwrap();
    play(&mut run, 3);
    let lines = lines_with(&mut run, BODY_CODE);
    assert_eq!(lines.len(), 1, "named once: {lines:?}");
    assert!(lines[0].contains("ent_broken"), "{lines:?}");
    assert!(lines[0].contains("(position)"), "{lines:?}");
    let physics = run.physics().unwrap();
    assert_eq!(physics.body_of(broken), None, "out of the step");
    assert_eq!(physics.bodies(), 3, "the others stay");
    let world = &mut run.host.sim_mut().world;
    let local = *world.get::<LocalTransform>(broken).unwrap();
    assert!(finite(&local), "never written back: {local:?}");
    assert!(
        local.0.translation.y <= before.0.translation.y,
        "the last finite pose is kept: {local:?}"
    );
    play(&mut run, 60);
    assert!(
        lines_with(&mut run, BODY_CODE).is_empty(),
        "and not named again"
    );
    assert_eq!(run.physics().unwrap().body_of(broken), None, "nor put back");
    // A restore makes the next sync read every chunk: the quarantine is part of what is saved.
    let save = run.save_physics().unwrap().unwrap();
    run.restore_physics(&save).unwrap();
    play(&mut run, 2);
    assert_eq!(
        run.physics().unwrap().body_of(broken),
        None,
        "nor put back by a full sync"
    );
    assert_eq!(run.physics().unwrap().bodies(), 3);
}

#[test]
fn the_other_bodies_keep_their_hash_without_the_bad_body() {
    let with = Folder::new(&falling(true));
    let without = Folder::new(&falling(false));
    for threads in [1, 4] {
        let mut broken = run_breaking(&with, threads);
        let mut clean = run_breaking(&without, threads);
        for tick in 0..(AT + 90) {
            play(&mut broken, 1);
            play(&mut clean, 1);
            assert_eq!(
                others_hash(&mut broken),
                others_hash(&mut clean),
                "tick {tick} at {threads} threads"
            );
        }
        assert_eq!(lines_with(&mut broken, BODY_CODE).len(), 1);
        assert!(lines_with(&mut clean, BODY_CODE).is_empty());
    }
}

/// A floor, a dynamic box, a kinematic lift, a character and a plain marker with no body.
fn mixed() -> String {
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
    out.push_str(&body(
        "ent_elevator",
        "kinematic",
        Vec3::new(5.0, 1.0, 0.0),
        Vec3::new(1.0, 0.1, 1.0),
    ));
    out.push_str("    { id: \"ent_walker\", ");
    out.push_str(&place(Vec3::new(-4.0, 0.92, 3.0)));
    out.push_str(
        ", CharacterController: { radius: 0.3, half_height: 0.6, skin: 0.02, max_step: 0.35, \
         max_slope: 45.0, snap: 0.3, speed: 2.0, jump_speed: 5.0, gravity: 9.81, \
         up: { x: 0.0, y: 1.0, z: 0.0 } } },\n",
    );
    out.push_str("    { id: \"ent_marker\", ");
    out.push_str(&place(Vec3::new(2.0, 3.0, -1.0)));
    out.push_str(" },\n");
    scene(&out)
}

/// What the vandal writes into each entity's local transform from tick [`AT`] on.
fn vandalise(id: &str, local: &mut LocalTransform) {
    match id {
        "ent_marker" => local.0.translation.x = f64::NAN,
        "ent_elevator" => local.0.rotation = Quat::from_xyzw(f64::NAN, 0.0, 0.0, 1.0),
        "ent_crate" => local.0.translation.y = f64::INFINITY,
        "ent_walker" => local.0.scale.z = f64::NAN,
        _ => {}
    }
}

#[test]
fn a_nan_local_transform_is_refused_and_named() {
    const BROKEN: [&str; 4] = ["ent_marker", "ent_elevator", "ent_crate", "ent_walker"];
    let folder = Folder::new(&mixed());
    let mut run = run_project(folder.path(), |p| {
        p.add(System::new("vandal", move |ctx| {
            if ctx.tick < AT {
                return Ok(());
            }
            for id in BROKEN {
                if let Some(entity) = find(ctx.world, id) {
                    if let Some(local) = ctx.world.get_mut::<LocalTransform>(entity) {
                        vandalise(id, local);
                    }
                }
            }
            Ok(())
        }));
    })
    .unwrap();
    play(&mut run, AT);
    assert!(run.diagnostic_lines().unwrap().is_empty());
    let marker = find(&mut run.host.sim_mut().world, "ent_marker").unwrap();
    let marker_before = run.host.sim().world.get::<WorldMatrix>(marker).unwrap().0;
    play(&mut run, 5);
    let lines = run.diagnostic_lines().unwrap();
    let named: Vec<&String> = lines
        .iter()
        .filter(|l| l.contains(TRANSFORM_CODE))
        .collect();
    assert_eq!(named.len(), BROKEN.len(), "{lines:?}");
    for id in BROKEN {
        assert_eq!(
            named.iter().filter(|l| l.contains(id)).count(),
            1,
            "{id} named once: {lines:?}"
        );
    }
    assert!(
        !lines.iter().any(|l| l.contains("ATL-PHYS-0002")),
        "the bodies never pass a bad value on: {lines:?}"
    );
    assert_eq!(
        run.physics().unwrap().bodies(),
        4,
        "every body stays in the world"
    );
    let world = &mut run.host.sim_mut().world;
    for id in BROKEN {
        let entity = find(world, id).unwrap();
        let matrix = world.get::<WorldMatrix>(entity).unwrap().0;
        assert!(matrix.is_finite(), "{id}: {matrix:?}");
        let local = *world.get::<LocalTransform>(entity).unwrap();
        assert_eq!(
            finite(&local),
            id != "ent_marker",
            "a body entity is put back on its body, the marker keeps the bad value: {id}"
        );
    }
    let kept = world.get::<WorldMatrix>(marker).unwrap().0;
    assert_eq!(kept, marker_before, "the marker keeps its last place");
    play(&mut run, 30);
    assert!(
        lines_with(&mut run, TRANSFORM_CODE).is_empty(),
        "not named again while the bad value stays"
    );
}

#[test]
fn every_part_of_a_body_state_is_checked() {
    use crate::physics_world::non_finite_state;
    let fine = BodyState {
        position: Vec3::new(1.0, 2.0, 3.0),
        rotation: Quat::IDENTITY,
        linear_velocity: Vec3::new(0.0, -9.0, 0.0),
        angular_velocity: Vec3::new(0.0, 1.0, 0.0),
        sleeping: false,
        kind: atlas_physics::BodyKind::Dynamic,
        mass: 1.0,
    };
    assert_eq!(non_finite_state(&fine), None);
    let mut position = fine;
    position.position.z = Real::NAN;
    let mut rotation = fine;
    rotation.rotation = Quat::from_xyzw(0.0, 0.0, Real::INFINITY, 1.0);
    let mut linear = fine;
    linear.linear_velocity.x = Real::NEG_INFINITY;
    let mut angular = fine;
    angular.angular_velocity.y = Real::NAN;
    assert_eq!(non_finite_state(&position), Some("position"));
    assert_eq!(non_finite_state(&rotation), Some("rotation"));
    assert_eq!(non_finite_state(&linear), Some("linear velocity"));
    assert_eq!(non_finite_state(&angular), Some("angular velocity"));
}

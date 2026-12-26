//! The character controller on the Rapier backend: stairs, slopes, sticking to the floor, moving
//! ground, jumping, pushing dynamic bodies (PH-8), and the proof that it moves through the
//! trait's casts only.

use crate::common::tol;
use std::sync::atomic::{AtomicU32, Ordering};

use atlas_core::Result;
use atlas_math::{Quat, Real, Vec3};
use atlas_physics::rapier::RapierBackend;
use atlas_physics::{
    BodyDesc, BodyId, BodyKind, BodyState, Capabilities, CharacterController, CharacterMove,
    CharacterSettings, CharacterState, ContactEvent, ContactImpulse, Ground, JointDesc, JointId,
    JointImpulse, Motor, PhysicsBackend, PhysicsSettings, PhysicsState, QueryFilter, RayHit, Shape,
    ShapeHit, StepReport,
};

use crate::common::{ground, world};

pub(crate) const DT: Real = 1.0 / 60.0;

/// Where the centre of a standing character is above a floor at height `floor`.
pub(crate) fn standing(floor: Real) -> Real {
    let s = CharacterSettings::default();
    floor + s.half_height + s.radius + s.skin
}

pub(crate) fn controller() -> CharacterController {
    CharacterController::new(CharacterSettings::default()).unwrap()
}

fn fixed_box(world: &mut dyn PhysicsBackend, center: Vec3, half: Vec3, rotation: Quat) -> BodyId {
    let mut desc = BodyDesc::new(BodyKind::Static, Shape::Box { half_extents: half }, center);
    desc.rotation = rotation;
    world.add_body(&desc).unwrap()
}

/// A ramp of `angle` radians whose low edge lies on the floor (y = 0) at `z_low`; it rises
/// towards -z when `rises_to_minus_z`, else towards +z.
fn ramp(world: &mut dyn PhysicsBackend, x: Real, z_low: Real, angle: Real, rises_to_minus_z: bool) {
    let half = Vec3::new(1.5, 0.1, 4.0);
    let sign = if rises_to_minus_z { 1.0 } else { -1.0 };
    let rotation = Quat::from_rotation_x(sign * angle);
    let normal = rotation * Vec3::Y;
    let long = rotation * Vec3::Z;
    // The top face meets the floor at `low`, 3.5 m from the face centre towards the low end
    // (the low end is `sign * long` from the centre; it goes 0.5 m under the floor).
    let low = Vec3::new(x, 0.0, z_low);
    let face = low - long * (sign * 3.5);
    fixed_box(world, face - normal * half.y, half, rotation);
}

/// Steps the world, then the controller, `ticks` times, moving at `velocity`, and applies the
/// controller's pushes between the steps.
pub(crate) fn walk(
    world: &mut dyn PhysicsBackend,
    controller: &CharacterController,
    state: &mut CharacterState,
    velocity: Vec3,
    ticks: u32,
) {
    crate::push::walk_filtered(
        world,
        controller,
        state,
        velocity,
        ticks,
        QueryFilter::default(),
    );
}

#[test]
fn controller_climbs_stairs_up_to_step_height() {
    let mut world = world();
    ground(&mut world);
    // Four steps of 0.25 m (below the 0.35 m step height), 0.4 m deep, the last one long.
    for i in 0..4u8 {
        let top = 0.25 * Real::from(i + 1);
        let depth = if i == 3 { 2.0 } else { 0.2 };
        let z = -1.0 - 0.4 * Real::from(i) - depth;
        fixed_box(
            &mut world,
            Vec3::new(0.0, top / 2.0, z),
            Vec3::new(1.0, top / 2.0, depth),
            Quat::IDENTITY,
        );
    }
    // One riser of 0.5 m, above the step height, at x = 5.
    fixed_box(
        &mut world,
        Vec3::new(5.0, 0.25, -3.0),
        Vec3::new(1.0, 0.25, 2.0),
        Quat::IDENTITY,
    );
    let c = controller();
    let mut climber = CharacterState::new(Vec3::new(0.0, standing(0.0), 0.0));
    walk(&mut world, &c, &mut climber, Vec3::new(0.0, 0.0, -2.0), 120);
    assert!(climber.grounded(), "{climber:?}");
    assert!(
        climber.position.z < -2.6,
        "walked up the stairs: {climber:?}"
    );
    assert!(
        (climber.position.y - standing(1.0)).abs() < 0.03,
        "on the top step: {climber:?}"
    );
    let mut blocked = CharacterState::new(Vec3::new(5.0, standing(0.0), 0.0));
    walk(&mut world, &c, &mut blocked, Vec3::new(0.0, 0.0, -2.0), 120);
    assert!(
        (blocked.position.y - standing(0.0)).abs() < 0.03,
        "a riser above the step height is a wall: {blocked:?}"
    );
    let radius = CharacterSettings::default().radius;
    assert!(
        blocked.position.z > -1.0 + radius - 0.01,
        "it stops at the riser: {blocked:?}"
    );
}

#[test]
fn controller_stops_at_steep_slope() {
    let mut world = world();
    ground(&mut world);
    ramp(&mut world, 0.0, -1.0, (60.0 as Real).to_radians(), true);
    ramp(&mut world, 5.0, -1.0, (20.0 as Real).to_radians(), true);
    let c = controller();
    let mut steep = CharacterState::new(Vec3::new(0.0, standing(0.0), 0.0));
    walk(&mut world, &c, &mut steep, Vec3::new(0.0, 0.0, -2.0), 120);
    assert!(
        steep.position.y < standing(0.0) + 0.15,
        "60 degrees is steeper than the 45 degree limit: {steep:?}"
    );
    assert!(steep.position.z > -1.3, "{steep:?}");
    let mut gentle = CharacterState::new(Vec3::new(5.0, standing(0.0), 0.0));
    walk(&mut world, &c, &mut gentle, Vec3::new(0.0, 0.0, -2.0), 120);
    assert!(
        gentle.position.y > standing(0.0) + 0.5,
        "20 degrees is walked up: {gentle:?}"
    );
    assert!(gentle.grounded(), "{gentle:?}");
}

#[test]
fn controller_sticks_to_floor_going_down_a_ramp() {
    let mut world = world();
    ground(&mut world);
    // A 30 degree ramp whose low edge is at z = -2, rising towards +z: walked down at 6 m/s it
    // drops 6 cm a tick, more than the skin, so only the snap keeps the character on it.
    ramp(&mut world, 0.0, -2.0, (30.0 as Real).to_radians(), false);
    let c = controller();
    let mut state = CharacterState::new(Vec3::new(0.0, 3.0, 0.5));
    walk(&mut world, &c, &mut state, Vec3::ZERO, 60);
    assert!(state.grounded(), "settled on the ramp: {state:?}");
    let start = state.position;
    let mut lowest = start.y;
    for tick in 0..30 {
        walk(&mut world, &c, &mut state, Vec3::new(0.0, 0.0, -6.0), 1);
        assert!(state.grounded(), "tick {tick}: left the ramp: {state:?}");
        assert!(
            state.position.y <= lowest + tol(1e-9),
            "tick {tick}: {state:?}"
        );
        lowest = state.position.y;
    }
    assert!(
        (state.position.y - standing(0.0)).abs() < 0.03,
        "down on the floor: {state:?}"
    );
    assert!(state.position.z < -2.4, "{state:?}");
}

#[test]
fn controller_rides_a_moving_platform() {
    let mut world = world();
    ground(&mut world);
    let platform = world
        .add_body(&BodyDesc::new(
            BodyKind::Kinematic,
            Shape::Box {
                half_extents: Vec3::new(1.5, 0.1, 1.5),
            },
            Vec3::new(0.0, 0.5, 0.0),
        ))
        .unwrap();
    let c = controller();
    let mut state = CharacterState::new(Vec3::new(0.0, standing(0.6), 0.0));
    walk(&mut world, &c, &mut state, Vec3::ZERO, 10);
    assert_eq!(state.ground.map(|g| g.body), Some(platform), "{state:?}");
    for tick in 1..=60u8 {
        let x = Real::from(tick) / 60.0;
        world
            .set_kinematic_target(platform, Vec3::new(x, 0.5, 0.0), Quat::IDENTITY)
            .unwrap();
        walk(&mut world, &c, &mut state, Vec3::ZERO, 1);
        assert!(
            (state.position.x - x).abs() < tol(1e-6),
            "tick {tick}: carried with the platform: {state:?}"
        );
        assert!((state.position.y - standing(0.6)).abs() < 0.01, "{state:?}");
    }
    assert!(state.grounded());
}

#[test]
fn controller_jumps_and_lands() {
    let mut world = world();
    ground(&mut world);
    let c = controller();
    let mut state = CharacterState::new(Vec3::new(0.0, standing(0.0), 0.0));
    walk(&mut world, &c, &mut state, Vec3::ZERO, 5);
    assert!(state.grounded());
    let jump = CharacterMove {
        velocity: Vec3::ZERO,
        jump_speed: 5.0,
        ..CharacterMove::default()
    };
    world.step().unwrap();
    c.step(&world, &mut state, jump, DT, QueryFilter::default())
        .unwrap();
    assert!(!state.grounded(), "in the air: {state:?}");
    let mut apex = state.position.y;
    let mut landed_at = None;
    for tick in 0..120u32 {
        walk(&mut world, &c, &mut state, Vec3::ZERO, 1);
        apex = apex.max(state.position.y);
        if state.grounded() && landed_at.is_none() {
            landed_at = Some(tick);
        }
    }
    let height = apex - standing(0.0);
    let ideal = 5.0 * 5.0 / (2.0 * 9.81);
    assert!(
        (height - ideal).abs() < 0.08,
        "apex {height} against {ideal}"
    );
    let landed = landed_at.unwrap();
    assert!((55..=65).contains(&landed), "landed at tick {landed}");
    assert!((state.position.y - standing(0.0)).abs() < 0.01, "{state:?}");
    assert!(state.vertical_speed.abs() < tol(1e-12), "{state:?}");
}

#[test]
fn the_fall_multiplier_pulls_only_on_the_way_down() {
    let mut world = world();
    ground(&mut world);
    let c = CharacterController::new(CharacterSettings {
        gravity: 15.0,
        fall_multiplier: 1.5,
        ..CharacterSettings::default()
    })
    .unwrap();
    let mut state = CharacterState::new(Vec3::new(0.0, standing(0.0), 0.0));
    walk(&mut world, &c, &mut state, Vec3::ZERO, 5);
    let jump = CharacterMove {
        velocity: Vec3::ZERO,
        jump_speed: 6.0,
        ..CharacterMove::default()
    };
    world.step().unwrap();
    c.step(&world, &mut state, jump, DT, QueryFilter::default())
        .unwrap();
    assert!((state.vertical_speed - 6.0).abs() < tol(1e-12), "{state:?}");
    // Rising: 15 m/s2; the first step that ends going down: 1.5 times that.
    let mut last = state.vertical_speed;
    for _ in 0..60u32 {
        walk(&mut world, &c, &mut state, Vec3::ZERO, 1);
        if state.grounded() {
            break;
        }
        let change = (last - state.vertical_speed) / DT;
        let pull = if last > 0.0 { 15.0 } else { 22.5 };
        assert!((change - pull).abs() < tol(1e-9), "{last} to {state:?}");
        last = state.vertical_speed;
    }
    assert!(state.grounded(), "{state:?}");
}

#[test]
fn bad_controller_settings_are_coded_errors() {
    let bad = [
        CharacterSettings {
            radius: 0.0,
            ..CharacterSettings::default()
        },
        CharacterSettings {
            skin: -0.1,
            ..CharacterSettings::default()
        },
        CharacterSettings {
            max_slope: 2.0,
            ..CharacterSettings::default()
        },
        CharacterSettings {
            up: Vec3::ZERO,
            ..CharacterSettings::default()
        },
        CharacterSettings {
            gravity: Real::NAN,
            ..CharacterSettings::default()
        },
        CharacterSettings {
            mass: 0.0,
            ..CharacterSettings::default()
        },
        CharacterSettings {
            fall_multiplier: 0.0,
            ..CharacterSettings::default()
        },
        CharacterSettings {
            fall_multiplier: Real::NAN,
            ..CharacterSettings::default()
        },
        CharacterSettings {
            push_strength: -1.0,
            ..CharacterSettings::default()
        },
        CharacterSettings {
            push_strength: Real::INFINITY,
            ..CharacterSettings::default()
        },
    ];
    for settings in bad {
        let error = CharacterController::new(settings).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-PHYS-0002", "{settings:?}");
    }
}

#[test]
fn controller_follows_a_local_up() {
    // A floor whose top face is the plane x = 0 and gravity along -x: the character stands on
    // it with its capsule along x.
    let mut world = RapierBackend::new(PhysicsSettings {
        gravity: Vec3::ZERO,
        ..PhysicsSettings::default()
    })
    .unwrap();
    fixed_box(
        &mut world,
        Vec3::new(-0.5, 0.0, 0.0),
        Vec3::new(0.5, 50.0, 50.0),
        Quat::IDENTITY,
    );
    let c = CharacterController::new(CharacterSettings {
        up: Vec3::X,
        ..CharacterSettings::default()
    })
    .unwrap();
    let mut state = CharacterState::new(Vec3::new(2.0, 0.0, 0.0));
    walk(&mut world, &c, &mut state, Vec3::new(0.0, 0.0, -2.0), 90);
    assert!(state.grounded(), "{state:?}");
    assert!((state.position.x - standing(0.0)).abs() < 0.01, "{state:?}");
    assert!(state.position.z < -2.0, "walks along the floor: {state:?}");
}

/// A backend that counts the queries it answers and delegates everything to Rapier.
struct Counting {
    inner: RapierBackend,
    shape_casts: AtomicU32,
    rays: AtomicU32,
}

impl PhysicsBackend for Counting {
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
        self.inner.body(body)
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
        velocity: atlas_physics::TeleportVelocity,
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
        self.inner.step()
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
        self.rays.fetch_add(1, Ordering::Relaxed);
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
        self.shape_casts.fetch_add(1, Ordering::Relaxed);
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

#[test]
fn controller_uses_trait_casts_not_rapier_controller() {
    let mut counting = Counting {
        inner: world(),
        shape_casts: AtomicU32::new(0),
        rays: AtomicU32::new(0),
    };
    ground(&mut counting);
    let c = controller();
    let mut state = CharacterState::new(Vec3::new(0.0, standing(0.0), 0.0));
    walk(&mut counting, &c, &mut state, Vec3::new(1.0, 0.0, 0.0), 30);
    assert!(state.position.x > 0.4, "it moved: {state:?}");
    assert!(
        counting.shape_casts.load(Ordering::Relaxed) >= 30,
        "every tick sweeps the capsule through the trait"
    );
    // The controller's source names no backend: it cannot reach Rapier's own controller.
    let source = include_str!("../../src/controller.rs").to_lowercase();
    for word in ["rapier", "kinematiccharactercontroller", "parry"] {
        assert!(!source.contains(word), "the controller names {word}");
    }
    let capsule = c.shape();
    assert!(matches!(capsule, Shape::Capsule { .. }), "{capsule:?}");
}

/// The character of the third-person sample (TP-1): the default capsule, a 0.35 m step and a
/// 35 degree slope limit.
fn sample_controller() -> CharacterController {
    CharacterController::new(CharacterSettings {
        max_slope: (35.0 as Real).to_radians(),
        ..CharacterSettings::default()
    })
    .unwrap()
}

#[test]
fn a_slope_steeper_than_max_slope_stops_the_character_at_its_foot() {
    let mut world = world();
    ground(&mut world);
    // A 40 degree ramp (steeper than the 35 degree limit) whose foot is at z = -3.
    ramp(&mut world, 0.0, -3.0, (40.0 as Real).to_radians(), true);
    let c = sample_controller();
    let mut state = CharacterState::new(Vec3::new(0.0, standing(0.0), 0.0));
    walk(&mut world, &c, &mut state, Vec3::new(0.0, 0.0, -4.0), 120);
    let radius = CharacterSettings::default().radius;
    assert!(state.grounded(), "{state:?}");
    assert!(
        (state.position.y - standing(0.0)).abs() < 0.03,
        "still on the floor, not up the ramp: {state:?}"
    );
    assert!(
        state.position.z > -3.0 && state.position.z < -3.0 + radius,
        "at the ramp's foot: {state:?}"
    );
}

#[test]
fn a_steep_slope_never_holds_the_character_above_the_floor() {
    let mut world = world();
    let floor = ground(&mut world);
    ramp(&mut world, 0.0, -3.0, (40.0 as Real).to_radians(), true);
    let c = sample_controller();
    // 5 cm above the floor, its lower sphere 1 cm from the ramp's face (the face's normal is
    // (0, cos 40, sin 40) through the foot at z = -3), its centre still over the floor:
    // touching the ramp only. It stood on the floor last step, so the probe looks `snap` down,
    // past the 5 cm.
    let s = CharacterSettings::default();
    let angle = (40.0 as Real).to_radians();
    let sphere = s.radius + s.skin + 0.05;
    let z = -3.0 + (s.radius + 0.01 - sphere * angle.cos()) / angle.sin();
    assert!(z > -3.0, "{z}");
    let mut state = CharacterState::new(Vec3::new(0.0, standing(0.0) + 0.05, z));
    let pose = world.body(floor).unwrap();
    state.ground = Some(Ground {
        body: floor,
        normal: Vec3::Y,
        position: pose.position,
        rotation: pose.rotation,
    });
    walk(&mut world, &c, &mut state, Vec3::ZERO, 1);
    assert!(!state.grounded(), "held up by the slope: {state:?}");
    walk(&mut world, &c, &mut state, Vec3::ZERO, 60);
    assert!(state.grounded(), "{state:?}");
    assert!(
        (state.position.y - standing(0.0)).abs() < 0.03,
        "slid down to the floor: {state:?}"
    );
}

#[test]
fn a_jump_into_a_slope_steeper_than_max_slope_does_not_climb_it() {
    let mut world = world();
    ground(&mut world);
    ramp(&mut world, 0.0, -3.0, (40.0 as Real).to_radians(), true);
    let c = sample_controller();
    // The same jump, walking the same way, into the ramp and in open air beside it (x = 5): the
    // ramp may stop the walk but never turn it into a climb.
    let mut state = CharacterState::new(Vec3::new(0.0, standing(0.0), -2.8));
    let mut open = CharacterState::new(Vec3::new(5.0, standing(0.0), -2.8));
    walk(&mut world, &c, &mut state, Vec3::ZERO, 10);
    walk(&mut world, &c, &mut open, Vec3::ZERO, 10);
    assert!(state.grounded() && open.grounded(), "{state:?} {open:?}");
    let (mut top, mut open_top) = (state.position.y, open.position.y);
    for tick in 0..120 {
        let wanted = CharacterMove {
            velocity: Vec3::new(0.0, 0.0, -4.0),
            jump_speed: if tick == 0 { 5.0 } else { 0.0 },
            ..CharacterMove::default()
        };
        for character in [&mut state, &mut open] {
            c.step(&world, character, wanted, DT, QueryFilter::default())
                .unwrap();
        }
        world.step().unwrap();
        top = top.max(state.position.y);
        open_top = open_top.max(open.position.y);
    }
    assert!(
        top <= open_top + tol(1e-6),
        "rose {} m, {} m in open air: {state:?}",
        top - standing(0.0),
        open_top - standing(0.0)
    );
    assert!(state.grounded(), "{state:?}");
    assert!(
        (state.position.y - standing(0.0)).abs() < 0.03,
        "back on the floor at the foot: {state:?}"
    );
}

#[test]
fn stairs_with_treads_narrower_than_the_capsule_are_climbed() {
    let mut world = world();
    ground(&mut world);
    // Five steps of 0.2 m (below the 0.35 m step height) with 0.4 m treads (narrower than the
    // 0.6 m capsule), the first at z = -2, all running back to z = -7: the last is a landing.
    let (tread, back) = (0.4, -7.0);
    for i in 1..=5u8 {
        let top = 0.2 * Real::from(i);
        let front = -2.0 - tread * Real::from(i - 1);
        let half_depth = (front - back) / 2.0;
        fixed_box(
            &mut world,
            Vec3::new(0.0, top / 2.0, front - half_depth),
            Vec3::new(1.0, top / 2.0, half_depth),
            Quat::IDENTITY,
        );
    }
    let c = sample_controller();
    // Where a riser is met within one tick's walk (4 m/s at 60 Hz is 6.7 cm) changes how the
    // capsule lands on each edge: start at 16 places across one tick's walk.
    let mut stuck = Vec::new();
    for phase in 0..16u8 {
        let z = -0.067 * Real::from(phase) / 16.0;
        let mut state = CharacterState::new(Vec3::new(0.0, standing(0.0), z));
        walk(&mut world, &c, &mut state, Vec3::new(0.0, 0.0, -4.0), 90);
        let climbed = state.grounded()
            && (state.position.y - standing(1.0)).abs() < 0.03
            && state.position.z < -4.0;
        if !climbed {
            stuck.push((phase, state.position));
        }
    }
    assert!(stuck.is_empty(), "stopped on the stairs: {stuck:?}");
}

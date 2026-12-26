//! The Rapier backend (ADR 0043): `rapier3d-f64` (or `rapier3d` with `rapier-f32`), pure Rust,
//! with `enhanced-determinism`, and with `parallel` under the opt-in `rapier-parallel` feature (PH-9):
//! a step gives the serial build's state hash at any thread count. Each world steps in a pool
//! of its own ([`RapierBackend::with_threads`], PH-9b), never in the caller's pool or rayon's
//! global one, so several worlds stepped at once in one engine pool do not hang (L-physics-33:
//! Rapier waits for a task it spawned with a blocking `recv`, and broadcasts to every worker).
//! Hooks and event handlers may run on its workers, so they read only what they are given and
//! the events are sorted after the step. No Rapier type leaves this module.
//!
//! While this backend runs, its queries are the one source of truth for rigid-body entities.

mod bytes;
mod convert;
mod events;
mod hooks;
mod joints;
mod knocks;
mod layers;
mod loads;
mod moved;
mod queries;
mod report;
mod state;
mod surfaces;

#[cfg(test)]
mod events_tests;

#[cfg(all(feature = "precision-f32", not(feature = "rapier-f32")))]
compile_error!("with `precision-f32` the Rapier backend needs the `rapier-f32` feature");

#[cfg(feature = "rapier-f32")]
use rapier3d as rp;
#[cfg(not(feature = "rapier-f32"))]
use rapier3d_f64 as rp;

use atlas_collision::Response;
use atlas_core::{err, Result};
use atlas_math::{Quat, Real, Vec3};

use crate::errors::{BAD_STATE, FOREIGN_STATE, INVALID_VALUE, UNKNOWN_BODY, UNSUPPORTED};
use crate::{
    Axes, BodyDesc, BodyId, BodyKind, BodyLoad, BodyState, Capabilities, ContactEvent,
    ContactImpulse, ContactPhase, ContactSample, JointDesc, JointId, JointImpulse, Mass, Motor,
    PhysicsBackend, PhysicsSettings, PhysicsState, QueryFilter, RayHit, Shape, ShapeHit,
    StepReport, TeleportVelocity,
};
use convert::{body_handle, body_id, pose, quat, rotation, vec3, vector};
use events::{CollisionEvents, ForceEvents, Samples, StepEvents};
use hooks::StepHooks;
use layers::{LayerHooks, Tag};
use rp::dynamics::{LockedAxes, MassProperties, RigidBody, RigidBodyBuilder, RigidBodyHandle};
use rp::geometry::{Collider, ColliderHandle};
use rp::pipeline::{ActiveEvents, ActiveHooks, PhysicsWorld};
use surfaces::{Surface, Surfaces};

/// The backend's name in saved states and project settings.
const NAME: &str = "rapier"; // fixed: the name `physics.backend` selects

/// Whether this build runs Rapier's `parallel` (the `rapier-parallel` feature): a world's step
/// then runs on [`RapierBackend::step_threads`] threads, else on one.
pub const PARALLEL: bool = cfg!(feature = "rapier-parallel"); // fixed: what the build was made with

/// A physics world run by Rapier.
pub struct RapierBackend {
    world: PhysicsWorld,
    settings: PhysicsSettings,
    tick: u64,
    impulses: Vec<ContactImpulse>,
    contacts: Vec<ContactEvent>,
    /// What acts on the bodies in the next step.
    loads: loads::Loads,
    /// The colliders of the bodies removed since the last step: Rapier reports their stopped
    /// contacts during the next step, when the colliders are gone and name no body.
    removed: Vec<(ColliderHandle, BodyId, Tag)>,
    /// The collision events of a step by pair of bodies (kept to reuse its memory).
    changes: Vec<((BodyId, BodyId, bool), isize)>,
    /// For each layer, the layers it collides with (from the response matrix).
    collide_rows: [u32; 32],
    /// The response matrix ignores some pair of layers: every collider runs the pair filters.
    ignoring: bool,
    /// The response matrix senses some pair of layers: every collider reports collision events.
    sensing: bool,
    /// Rapier's contact force events of the step being run, drained into `impulses`.
    force_events: ForceEvents,
    /// Rapier's collision events of the step being run, drained into `contacts`.
    collision_events: CollisionEvents,
    /// The touching and overlapping pairs of the last step (GS-3a).
    samples: Samples,
    /// The blows the joints took up in the last step (PH-13).
    knocks: knocks::Knocks,
    /// The colliders whose surface is one-way or moves (PH-14).
    surfaces: Surfaces,
    /// The bodies to tell (MV-5).
    moved: moved::Moved,
    /// Whether the last step had nothing to move, and its pairs (MV-5).
    calm: report::Calm,
}

fn finite(what: &str, value: Vec3) -> Result<()> {
    if value.is_finite() {
        Ok(())
    } else {
        Err(err!(INVALID_VALUE, what = what))
    }
}

/// Rapier's locked axes for the body's `lock_position` and `lock_rotation`.
fn locked_axes(desc: &BodyDesc) -> LockedAxes {
    let (p, r) = (desc.lock_position, desc.lock_rotation);
    let mut axes = LockedAxes::empty();
    for (locked, axis) in [
        (p.x, LockedAxes::TRANSLATION_LOCKED_X),
        (p.y, LockedAxes::TRANSLATION_LOCKED_Y),
        (p.z, LockedAxes::TRANSLATION_LOCKED_Z),
        (r.x, LockedAxes::ROTATION_LOCKED_X),
        (r.y, LockedAxes::ROTATION_LOCKED_Y),
        (r.z, LockedAxes::ROTATION_LOCKED_Z),
    ] {
        axes.set(axis, locked);
    }
    axes
}

/// What the densities of the solid colliders are multiplied by: 1 for a mass from the shapes,
/// and for [`Mass::Total`] the total over the mass the shapes would have.
///
/// # Errors
/// `ATL-PHYS-0002` for a total mass over solid colliders of no mass (every density 0).
fn density_scale(desc: &BodyDesc) -> Result<Real> {
    let Mass::Total(total) = desc.mass else {
        return Ok(1.0);
    };
    let shaped: Real = desc
        .colliders
        .iter()
        .filter(|c| !c.sensor)
        .map(|c| {
            convert::shape(&c.shape)
                .mass_properties(c.material.density)
                .mass()
        })
        .sum();
    if shaped > 0.0 {
        Ok(total / shaped)
    } else {
        Err(err!(
            INVALID_VALUE,
            what = "a total mass over colliders of density 0"
        ))
    }
}

impl RapierBackend {
    /// A new, empty world that steps on one thread ([`Self::with_threads`] with 1).
    ///
    /// # Errors
    /// As [`Self::with_threads`].
    pub fn new(settings: PhysicsSettings) -> Result<Self> {
        Self::with_threads(settings, 1)
    }

    /// A new, empty world whose step runs in a pool of its own of `threads` workers with
    /// `rapier-parallel` ([`PARALLEL`]), and on the calling thread without it. The pool is the
    /// world's alone: a step never uses the caller's pool or rayon's global one, so worlds
    /// stepped at once from one pool do not wait for each other's workers (L-physics-33). The
    /// state hash is the same at any count.
    ///
    /// # Errors
    /// `ATL-PHYS-0002` for bad settings or no thread; `Internal` when the system cannot start
    /// the threads.
    pub fn with_threads(settings: PhysicsSettings, threads: usize) -> Result<Self> {
        settings.validate()?;
        if threads == 0 {
            return Err(err!(INVALID_VALUE, what = "step threads"));
        }
        let mut world = PhysicsWorld::new();
        #[cfg(feature = "rapier-parallel")]
        world.configure_thread_pool(threads).map_err(|e| {
            atlas_core::AtlasError::Internal(format!("the physics step threads: {e}"))
        })?;
        world.gravity = vector(settings.gravity);
        let params = &mut world.integration_parameters;
        params.dt = settings.dt;
        // Rapier's iterations are substeps (TGS soft); its contacts default to 30 Hz between
        // moving bodies and 60 Hz against fixed ones, which let a stack of 20 boxes sink 10 cm.
        params.num_solver_iterations = usize::try_from(settings.solver.substeps)
            .map_err(|_| err!(INVALID_VALUE, what = "solver substeps"))?;
        let hertz = settings.contact_hertz();
        params.contact_softness.natural_frequency = hertz;
        params.static_contact_softness.natural_frequency = 2.0 * hertz;
        // Rapier's `length_unit` stays 1 (metres), so the normalized speed is in m/s.
        params.normalized_max_corrective_velocity = settings.solver.depenetration_speed;
        Ok(Self {
            world,
            settings,
            tick: 0,
            impulses: Vec::new(),
            contacts: Vec::new(),
            loads: loads::Loads::default(),
            removed: Vec::new(),
            changes: Vec::new(),
            collide_rows: layers::collide_rows(&settings.response),
            ignoring: layers::any(&settings.response, Response::Ignore),
            sensing: layers::any(&settings.response, Response::Sense),
            force_events: ForceEvents::default(),
            collision_events: CollisionEvents::default(),
            samples: Samples::default(),
            knocks: knocks::Knocks::default(),
            surfaces: Surfaces::default(),
            moved: moved::Moved::default(),
            calm: report::Calm::default(),
        })
    }

    /// The workers of the world's own pool a step runs on: the count it was made with under
    /// `rapier-parallel`, 1 without it, and 0 if the world had lost its pool (it would then step
    /// in the caller's pool).
    #[must_use]
    pub fn step_threads(&self) -> usize {
        #[cfg(feature = "rapier-parallel")]
        let threads = self
            .world
            .thread_pool()
            .map_or(0, |pool| pool.current_num_threads());
        #[cfg(not(feature = "rapier-parallel"))]
        let threads = 1;
        threads
    }

    fn rigid(&self, body: BodyId) -> Result<&RigidBody> {
        self.world
            .bodies
            .get(body_handle(body))
            .ok_or_else(|| err!(UNKNOWN_BODY, id = body.raw()))
    }

    /// A body to change, which is told from then on ([`PhysicsBackend::take_moved`]).
    fn rigid_mut(&mut self, body: BodyId) -> Result<&mut RigidBody> {
        let handle = body_handle(body);
        let rigid = self.world.bodies.get_mut(handle);
        let rigid = rigid.ok_or_else(|| err!(UNKNOWN_BODY, id = body.raw()))?;
        self.moved.mark(handle);
        Ok(rigid)
    }

    /// The other bodies `body` touches (an active contact of the last step), in handle order.
    fn touching(&self, body: BodyId) -> Result<Vec<RigidBodyHandle>> {
        let colliders = self.rigid(body)?.colliders();
        let mut out: Vec<RigidBodyHandle> = Vec::new();
        for own in colliders {
            for pair in self.world.narrow_phase.contact_pairs_with(*own) {
                if !pair.has_any_active_contact() {
                    continue;
                }
                let other = if pair.collider1 == *own {
                    pair.collider2
                } else {
                    pair.collider1
                };
                if let Some(parent) = self.world.colliders.get(other).and_then(Collider::parent) {
                    out.push(parent);
                }
            }
        }
        out.sort_by_key(|h| h.into_raw_parts());
        out.dedup();
        out.retain(|h| *h != body_handle(body));
        Ok(out)
    }

    /// Rapier's contact force events of the last step as Atlas impulse events, in body order.
    fn collect_impulses(&mut self) {
        self.impulses.clear();
        let dt = self.settings.dt;
        let mut events = self.force_events.buffer();
        for event in events.drain(..) {
            let parent = |c| self.world.colliders.get(c).and_then(Collider::parent);
            let (Some(a), Some(b)) = (parent(event.collider1), parent(event.collider2)) else {
                continue;
            };
            let (a, b) = (body_id(a), body_id(b));
            let direction = vec3(event.max_force_direction);
            let (body_a, body_b, direction) = if a <= b {
                (a, b, direction)
            } else {
                (b, a, -direction)
            };
            self.impulses.push(ContactImpulse {
                body_a,
                body_b,
                impulse: event.total_force_magnitude * dt,
                direction,
            });
        }
        self.impulses.sort_by_key(|x| (x.body_a, x.body_b));
    }

    /// The body and tag of a collider, or of one removed since the last step.
    fn owner(&self, collider: ColliderHandle) -> Option<(BodyId, Tag)> {
        match self.world.colliders.get(collider) {
            Some(own) => own.parent().map(|body| (body_id(body), Tag::of(own))),
            None => self
                .removed
                .iter()
                .find(|(gone, _, _)| *gone == collider)
                .map(|(_, body, tag)| (*body, *tag)),
        }
    }

    /// How many pairs of colliders of `a` and `b` touch (or, with `sensed`, overlap) now.
    fn touching_pairs(&self, a: BodyId, b: BodyId, sensed: bool) -> isize {
        let Ok(rigid) = self.rigid(a) else {
            return 0;
        };
        let matrix = &self.settings.response;
        let narrow = &self.world.narrow_phase;
        let other_of = |own: ColliderHandle, c1: ColliderHandle, c2: ColliderHandle| {
            let other = if c1 == own { c2 } else { c1 };
            let collider = self.world.colliders.get(other)?;
            (collider.parent() == Some(body_handle(b))).then(|| Tag::of(collider))
        };
        let mut count = 0;
        for own in rigid.colliders() {
            let Some(tag) = self.world.colliders.get(*own).map(Tag::of) else {
                continue;
            };
            for pair in narrow.contact_pairs_with(*own) {
                let other = other_of(*own, pair.collider1, pair.collider2);
                if other.is_some_and(|other| {
                    pair.has_any_active_contact() && layers::sensed(matrix, tag, other) == sensed
                }) {
                    count += 1;
                }
            }
            if sensed {
                for (c1, c2, intersecting) in narrow.intersection_pairs_with(*own) {
                    if intersecting && other_of(*own, c1, c2).is_some() {
                        count += 1;
                    }
                }
            }
        }
        count
    }

    /// Rapier's collision events of the last step as Atlas contact events, sorted by pair and
    /// phase. Rapier reports pairs of colliders; a pair of bodies starts when its first pair of
    /// colliders touches and stops when its last lets go, so the events of a step are summed
    /// per pair of bodies and compared with what touches after it.
    fn collect_contacts(&mut self) {
        self.contacts.clear();
        // Both buffers are taken and given back, so they keep what they have grown to.
        let mut events = std::mem::take(&mut *self.collision_events.buffer());
        let mut changes = std::mem::take(&mut self.changes);
        for event in events.drain(..) {
            let (Some((a, ta)), Some((b, tb))) =
                (self.owner(event.collider1()), self.owner(event.collider2()))
            else {
                continue;
            };
            let sensed = layers::sensed(&self.settings.response, ta, tb);
            if !sensed && !ta.asks && !tb.asks {
                continue;
            }
            let step = if event.started() { 1 } else { -1 };
            changes.push(((a.min(b), a.max(b), sensed), step));
        }
        *self.collision_events.buffer() = events;
        changes.sort_unstable_by_key(|(pair, _)| *pair);
        for group in changes.chunk_by(|x, y| x.0 == y.0) {
            let Some(&((a, b, sensed), _)) = group.first() else {
                continue;
            };
            let step: isize = group.iter().map(|(_, step)| step).sum();
            let now = self.touching_pairs(a, b, sensed);
            let phase = match (now - step > 0, now > 0, sensed) {
                (false, true, false) => ContactPhase::Started,
                (true, false, false) => ContactPhase::Stopped,
                (false, true, true) => ContactPhase::Entered,
                (true, false, true) => ContactPhase::Left,
                _ => continue,
            };
            self.contacts.push(ContactEvent {
                body_a: a,
                body_b: b,
                phase,
            });
        }
        changes.clear();
        self.changes = changes;
        self.removed.clear();
        self.contacts.sort();
    }
}

impl PhysicsBackend for RapierBackend {
    fn name(&self) -> &'static str {
        NAME
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            multibody: true,
            ccd: true,
            snapshot: true,
        }
    }

    fn settings(&self) -> PhysicsSettings {
        self.settings
    }

    fn tick(&self) -> u64 {
        self.tick
    }

    fn add_body(&mut self, desc: &BodyDesc) -> Result<BodyId> {
        desc.validate()?;
        let builder = match desc.kind {
            BodyKind::Static => RigidBodyBuilder::fixed(),
            BodyKind::Dynamic => RigidBodyBuilder::dynamic(),
            BodyKind::Kinematic => RigidBodyBuilder::kinematic_position_based(),
        }
        .pose(pose(desc.position, desc.rotation))
        .linvel(vector(desc.linear_velocity))
        .angvel(vector(desc.angular_velocity))
        .ccd_enabled(desc.ccd)
        .gravity_scale(desc.gravity_scale)
        .linear_damping(desc.linear_damping)
        .angular_damping(desc.angular_damping)
        .can_sleep(desc.can_sleep)
        .sleeping(desc.sleeping)
        .locked_axes(locked_axes(desc))
        // Rapier's gyroscopic turn knows no locks: it would turn the locked axes of a body that spins.
        .gyroscopic_forces_enabled(desc.lock_rotation == Axes::default());
        let scale = density_scale(desc)?;
        let mut events = ActiveEvents::empty();
        if desc.impulse_events.is_some() {
            events |= ActiveEvents::CONTACT_FORCE_EVENTS;
        }
        if desc.contact_events {
            events |= ActiveEvents::COLLISION_EVENTS;
        }
        let handle = self.world.insert_body(builder);
        self.moved.mark(handle);
        for (index, own) in desc.colliders.iter().enumerate() {
            let mut collider = convert::collider(own, &self.collide_rows, desc.contact_events);
            collider = match desc.mass {
                Mass::Explicit(props) if index == 0 => {
                    collider.mass_properties(MassProperties::with_principal_inertia_frame(
                        vector(props.center_of_mass),
                        props.mass,
                        vector(props.principal_inertia),
                        rotation(props.inertia_frame),
                    ))
                }
                Mass::FromShape | Mass::Total(_) if !own.sensor => {
                    collider.density(own.material.density * scale)
                }
                _ => collider.density(0.0),
            };
            if let Some(threshold) = desc.impulse_events {
                collider = collider.contact_force_event_threshold(threshold / self.settings.dt);
            }
            let mut own_events = events;
            if own.sensor || self.sensing {
                own_events |= ActiveEvents::COLLISION_EVENTS;
            }
            let mut hooks = ActiveHooks::empty();
            if self.ignoring {
                hooks |= ActiveHooks::FILTER_CONTACT_PAIRS | ActiveHooks::FILTER_INTERSECTION_PAIR;
            }
            // Only a moving body is pushed out; Rapier never recycles the contacts of a
            // collider with hooks, so the others keep that saving.
            let pushed = desc.kind == BodyKind::Dynamic && !own.sensor;
            let surface = Surface::of(own);
            if surface.is_some() || (pushed && self.settings.solver.deep_contact.is_some()) {
                hooks |= ActiveHooks::MODIFY_SOLVER_CONTACTS;
            }
            collider = collider.active_hooks(hooks);
            let inserted = self
                .world
                .insert_collider(collider.active_events(own_events), Some(handle));
            if let Some(surface) = surface {
                self.surfaces.insert(inserted.into_raw_parts(), surface);
            }
        }
        Ok(body_id(handle))
    }

    fn remove_body(&mut self, body: BodyId) -> Result<()> {
        let rigid = self
            .world
            .bodies
            .get(body_handle(body))
            .ok_or_else(|| err!(UNKNOWN_BODY, id = body.raw()))?;
        let colliders = rigid.colliders().iter().filter_map(|c| {
            let tag = self.world.colliders.get(*c).map(Tag::of)?;
            Some((*c, body, tag))
        });
        self.removed.extend(colliders);
        for collider in rigid.colliders() {
            self.surfaces.remove(&collider.into_raw_parts());
        }
        self.world
            .remove_body(body_handle(body))
            .map(|_| ())
            .ok_or_else(|| err!(UNKNOWN_BODY, id = body.raw()))
    }

    fn body(&self, body: BodyId) -> Result<BodyState> {
        let rigid = self.rigid(body)?;
        Ok(BodyState {
            position: vec3(rigid.translation()),
            rotation: quat(*rigid.rotation()),
            linear_velocity: vec3(rigid.linvel()),
            angular_velocity: vec3(rigid.angvel()),
            sleeping: rigid.is_sleeping(),
            kind: if rigid.is_dynamic() {
                BodyKind::Dynamic
            } else if rigid.is_kinematic() {
                BodyKind::Kinematic
            } else {
                BodyKind::Static
            },
            mass: rigid.mass(),
        })
    }

    fn set_velocity(&mut self, body: BodyId, linear: Vec3, angular: Vec3) -> Result<()> {
        finite("linear velocity", linear)?;
        finite("angular velocity", angular)?;
        let rigid = self.rigid_mut(body)?;
        rigid.set_linvel(vector(linear), true);
        rigid.set_angvel(vector(angular), true);
        Ok(())
    }

    fn set_kinematic_target(
        &mut self,
        body: BodyId,
        position: Vec3,
        orientation: Quat,
    ) -> Result<()> {
        finite("kinematic target", position)?;
        if !orientation.is_finite() || !orientation.is_normalized() {
            return Err(err!(INVALID_VALUE, what = "kinematic target rotation"));
        }
        let rigid = self.rigid(body)?;
        if !rigid.is_kinematic() {
            return Err(err!(
                INVALID_VALUE,
                what = "a kinematic target for a body that is not kinematic"
            ));
        }
        let target = pose(position, orientation);
        // The target it is at already changes nothing: the body may stay asleep, and untold.
        if (*rigid.position(), *rigid.next_position()) != (target, target) {
            self.rigid_mut(body)?.set_next_kinematic_position(target);
        }
        Ok(())
    }

    fn set_pose(
        &mut self,
        body: BodyId,
        position: Vec3,
        orientation: Quat,
        velocity: TeleportVelocity,
    ) -> Result<()> {
        finite("teleport position", position)?;
        if !orientation.is_finite() || !orientation.is_normalized() {
            return Err(err!(INVALID_VALUE, what = "teleport rotation"));
        }
        for handle in self.touching(body)? {
            if let Some(rigid) = self.world.bodies.get_mut(handle) {
                if !rigid.is_fixed() {
                    rigid.wake_up(true);
                }
            }
        }
        let rigid = self.rigid_mut(body)?;
        rigid.set_position(pose(position, orientation), true);
        if velocity == TeleportVelocity::Clear {
            rigid.set_linvel(vector(Vec3::ZERO), true);
            rigid.set_angvel(vector(Vec3::ZERO), true);
        }
        if !rigid.is_fixed() {
            rigid.wake_up(true);
        }
        Ok(())
    }

    fn apply_force(&mut self, body: BodyId, force: Vec3) -> Result<()> {
        finite("force", force)?;
        let rigid = self.rigid_mut(body)?;
        if rigid.is_dynamic() && force != Vec3::ZERO {
            rigid.wake_up(true);
            let load = BodyLoad::default().with_force(force);
            self.loads.add(body_handle(body), &load);
        }
        Ok(())
    }

    fn add_loads(&mut self, loads: &[(BodyId, BodyLoad)]) -> Result<()> {
        for (body, load) in loads {
            load.validate()?;
            self.rigid(*body)?;
        }
        for (body, load) in loads {
            if self.rigid(*body)?.is_dynamic() {
                self.loads.add(body_handle(*body), load);
            }
        }
        Ok(())
    }

    fn apply_impulse(&mut self, body: BodyId, impulse: Vec3) -> Result<()> {
        finite("impulse", impulse)?;
        self.rigid_mut(body)?.apply_impulse(vector(impulse), true);
        Ok(())
    }

    fn apply_impulse_at_point(&mut self, body: BodyId, impulse: Vec3, point: Vec3) -> Result<()> {
        finite("impulse", impulse)?;
        finite("impulse point", point)?;
        self.rigid_mut(body)?
            .apply_impulse_at_point(vector(impulse), vector(point), true);
        Ok(())
    }

    fn add_joint(&mut self, desc: &JointDesc) -> Result<JointId> {
        self.rigid(desc.body_a)?;
        self.rigid(desc.body_b)?;
        joints::add(&mut self.world, desc)
    }

    fn remove_joint(&mut self, joint: JointId) -> Result<()> {
        joints::remove(&mut self.world, joint)
    }

    fn joint_bodies(&self, joint: JointId) -> Result<(BodyId, BodyId)> {
        joints::bodies(&self.world, joint)
    }

    fn set_joint_motor(&mut self, joint: JointId, motor: Motor) -> Result<()> {
        joints::set_motor(&mut self.world, joint, &motor)
    }

    fn joint_impulses(&self) -> Vec<JointImpulse> {
        joints::impulses(&self.world, &self.knocks)
    }

    fn step(&mut self) -> Result<StepReport> {
        let events = StepEvents {
            forces: &self.force_events,
            collisions: &self.collision_events,
        };
        let hooks = StepHooks {
            layers: LayerHooks(&self.settings.response),
            deep: self.settings.solver.deep_contact,
            surfaces: &self.surfaces,
            dt: self.settings.dt,
        };
        let (gravity, dt) = (self.settings.gravity, self.settings.dt);
        self.loads
            .begin(&mut self.world.bodies, &mut self.moved, gravity, dt);
        self.knocks.collect(&self.world);
        self.moved.mark_awake(&self.world);
        self.world.step_with_events(&hooks, &events);
        self.moved.mark_awake(&self.world);
        let stirred = self.moved.stirred() || !self.removed.is_empty();
        surfaces::keep_awake(&mut self.world, &self.surfaces);
        self.tick += 1;
        self.loads.end(&mut self.world.bodies, gravity, dt);
        self.collect_impulses();
        self.collect_contacts();
        Ok(self.report(stirred))
    }

    fn take_moved(&mut self, out: &mut Vec<BodyId>) {
        self.moved.take(&self.world.bodies, out);
    }

    fn contact_impulses(&self) -> &[ContactImpulse] {
        &self.impulses
    }

    fn contact_events(&self) -> &[ContactEvent] {
        &self.contacts
    }

    fn contact_samples(&self) -> &[ContactSample] {
        self.samples.samples()
    }

    fn cast_ray(
        &self,
        origin: Vec3,
        direction: Vec3,
        max_distance: Real,
        filter: QueryFilter,
    ) -> Result<Option<RayHit>> {
        queries::cast_ray(
            &self.world,
            &self.surfaces,
            origin,
            direction,
            max_distance,
            filter,
        )
    }

    fn cast_shape(
        &self,
        probe: &Shape,
        position: Vec3,
        orientation: Quat,
        direction: Vec3,
        max_distance: Real,
        filter: QueryFilter,
    ) -> Result<Option<ShapeHit>> {
        queries::cast_shape(
            &self.world,
            &self.surfaces,
            probe,
            position,
            orientation,
            direction,
            max_distance,
            filter,
        )
    }

    fn overlap(
        &self,
        probe: &Shape,
        position: Vec3,
        orientation: Quat,
        filter: QueryFilter,
    ) -> Result<Vec<BodyId>> {
        queries::overlap(
            &self.world,
            &self.surfaces,
            probe,
            position,
            orientation,
            filter,
        )
    }

    fn refresh_queries(&mut self) {
        let world = &mut self.world;
        for (handle, collider) in world.colliders.iter() {
            let params = &world.integration_parameters;
            let bounds = collider.compute_broad_phase_aabb(params, &world.bodies);
            // The broad phase leaves these out too: the step names the body.
            if bounds.mins.is_finite() && bounds.maxs.is_finite() {
                world.broad_phase.set_aabb(params, handle, bounds);
            }
        }
    }

    fn save_state(&self) -> Result<PhysicsState> {
        Ok(PhysicsState::new(
            NAME,
            self.tick,
            Box::new(state::save(&self.world, &self.surfaces)),
        ))
    }

    fn restore_state(&mut self, saved: &PhysicsState) -> Result<()> {
        let data: &state::Saved = saved.data(NAME)?;
        state::restore(&mut self.world, data);
        self.surfaces.clone_from(data.surfaces());
        self.moved.mark_all(&self.world.bodies);
        self.tick = saved.tick();
        self.impulses.clear();
        self.contacts.clear();
        self.samples.clear();
        self.knocks.clear();
        self.loads.restore(&self.world.bodies);
        self.removed.clear();
        Ok(())
    }

    fn encode_state(&self, saved: &PhysicsState) -> Result<Vec<u8>> {
        let data: &state::Saved = saved.data(NAME)?;
        state::to_bytes(data, saved.tick())
            .map_err(|reason| err!(UNSUPPORTED, backend = NAME, feature = reason))
    }

    fn decode_state(&self, bytes: &[u8]) -> Result<PhysicsState> {
        match state::from_bytes(bytes) {
            Ok((data, tick)) => Ok(PhysicsState::new(NAME, tick, Box::new(data))),
            Err(state::Unread::Foreign(from)) => {
                Err(err!(FOREIGN_STATE, from = from, to = state::this_writer()))
            }
            Err(state::Unread::Damaged(reason)) => Err(err!(BAD_STATE, reason = reason)),
        }
    }

    fn state_hash(&self) -> u64 {
        state::hash(&self.world, self.tick)
    }
}

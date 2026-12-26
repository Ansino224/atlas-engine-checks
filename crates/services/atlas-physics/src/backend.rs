//! The interface every physics backend implements (trait v0).

use atlas_core::Result;
use atlas_jobs::JobSystem;
use atlas_math::{Quat, Real, Vec3};

use crate::types::{
    BodyDesc, BodyId, BodyLoad, BodyState, Capabilities, ContactEvent, ContactImpulse,
    ContactSample, JointDesc, JointId, JointImpulse, Motor, PhysicsSettings, PhysicsState,
    QueryFilter, RayHit, Shape, ShapeHit, StepReport, TeleportVelocity,
};

/// A rigid-body physics world. The caller never sees which backend runs it.
///
/// Contract: one fixed step per [`PhysicsBackend::step`] ([`PhysicsSettings::dt`]); queries read
/// the world as the last step left it (bodies added since are found after the next step); the
/// same calls in the same order give the same [`PhysicsBackend::state_hash`] on every run and
/// thread count. A world is `Sync` so the systems of a simulation can query it through a shared
/// reference.
pub trait PhysicsBackend: Send + Sync {
    /// The backend's name (`rapier`).
    fn name(&self) -> &'static str;

    /// What the backend supports beyond the common part.
    fn capabilities(&self) -> Capabilities;

    /// The world's settings.
    fn settings(&self) -> PhysicsSettings;

    /// Steps taken since the world was made (restoring a state restores it).
    fn tick(&self) -> u64;

    /// Adds a body.
    ///
    /// # Errors
    /// `ATL-PHYS-0002` for a bad description.
    fn add_body(&mut self, desc: &BodyDesc) -> Result<BodyId>;

    /// Removes a body and its joints.
    ///
    /// # Errors
    /// `ATL-PHYS-0001` for an unknown body.
    fn remove_body(&mut self, body: BodyId) -> Result<()>;

    /// The state of a body after the last step.
    ///
    /// # Errors
    /// `ATL-PHYS-0001` for an unknown body.
    fn body(&self, body: BodyId) -> Result<BodyState>;

    /// Sets the velocities of a body.
    ///
    /// # Errors
    /// `ATL-PHYS-0001`, or `ATL-PHYS-0002` for a non-finite value.
    fn set_velocity(&mut self, body: BodyId, linear: Vec3, angular: Vec3) -> Result<()>;

    /// Moves a kinematic body to this pose during the next step.
    ///
    /// # Errors
    /// `ATL-PHYS-0001`, or `ATL-PHYS-0002` for a bad pose.
    fn set_kinematic_target(&mut self, body: BodyId, position: Vec3, rotation: Quat) -> Result<()>;

    /// Moves a body to this pose at once, between steps (a teleport: a respawn, a portal, a
    /// level change). The body does not sweep there: the next step finds its contacts at the
    /// new place only, the bodies touching it at the old place wake (so a box resting on it
    /// falls), it wakes itself (a dynamic or kinematic body), a kinematic body's target becomes
    /// the new pose (it does not slide back), and its velocities are cleared unless `velocity`
    /// is [`TeleportVelocity::Keep`]. Any kind of body may be moved.
    ///
    /// # Errors
    /// `ATL-PHYS-0001`, or `ATL-PHYS-0002` for a non-finite position or a rotation that is not
    /// a unit quaternion (nothing moves).
    fn set_pose(
        &mut self,
        body: BodyId,
        position: Vec3,
        rotation: Quat,
        velocity: TeleportVelocity,
    ) -> Result<()>;

    /// Applies a force at the centre of mass during the next step only.
    ///
    /// # Errors
    /// `ATL-PHYS-0001`, or `ATL-PHYS-0002` for a non-finite value.
    fn apply_force(&mut self, body: BodyId, force: Vec3) -> Result<()>;

    /// Adds what acts on bodies during the next step, and only then: it is held over the substeps
    /// of that step. A body may be here any number of times and in any number of calls; its loads,
    /// and the forces of [`PhysicsBackend::apply_force`], add up in the order they come. A body
    /// that is not dynamic takes nothing.
    ///
    /// A load that is the same in every step lets the body sleep. A body asleep wakes in the step
    /// whose load is another, or none. A load given and not yet stepped is not part of a saved
    /// state.
    ///
    /// # Errors
    /// `ATL-PHYS-0001`, or `ATL-PHYS-0002` for a value that is not finite or a negative drag; then
    /// no load of the call is added.
    fn add_loads(&mut self, loads: &[(BodyId, BodyLoad)]) -> Result<()>;

    /// Changes the momentum of a body at once, at its centre of mass.
    ///
    /// # Errors
    /// `ATL-PHYS-0001`, or `ATL-PHYS-0002` for a non-finite value.
    fn apply_impulse(&mut self, body: BodyId, impulse: Vec3) -> Result<()>;

    /// Changes the momentum of a body at once, at a world point (adds spin about the centre of
    /// mass).
    ///
    /// # Errors
    /// `ATL-PHYS-0001`, or `ATL-PHYS-0002` for a non-finite value.
    fn apply_impulse_at_point(&mut self, body: BodyId, impulse: Vec3, point: Vec3) -> Result<()>;

    /// Adds a joint between two bodies and wakes them.
    ///
    /// # Errors
    /// `ATL-PHYS-0001` for an unknown body, `ATL-PHYS-0002` for a bad anchor, rotation, axis,
    /// length or motor, `ATL-PHYS-0003` for a multibody joint the backend cannot make.
    fn add_joint(&mut self, desc: &JointDesc) -> Result<JointId>;

    /// Removes a joint and wakes its bodies. (Removing a body removes its joints too.)
    ///
    /// # Errors
    /// `ATL-PHYS-0005` for an unknown joint.
    fn remove_joint(&mut self, joint: JointId) -> Result<()>;

    /// The bodies a joint holds: [`JointDesc::body_a`], then [`JointDesc::body_b`].
    ///
    /// # Errors
    /// `ATL-PHYS-0005` for an unknown joint.
    fn joint_bodies(&self, joint: JointId) -> Result<(BodyId, BodyId)>;

    /// Sets (or replaces) the motor of a revolute or prismatic joint.
    ///
    /// # Errors
    /// `ATL-PHYS-0005` for an unknown joint, `ATL-PHYS-0002` for a bad motor or a joint kind
    /// without a free axis.
    fn set_joint_motor(&mut self, joint: JointId, motor: Motor) -> Result<()>;

    /// What each joint carried during the last step, in no given order; empty for a backend that
    /// does not know it, whose joints never break. The multibody joints of a backend may be
    /// left out.
    fn joint_impulses(&self) -> Vec<JointImpulse> {
        Vec::new()
    }

    /// Advances the world by one fixed step.
    ///
    /// # Errors
    /// A backend failure; Rapier has none.
    fn step(&mut self) -> Result<StepReport>;

    /// [`PhysicsBackend::step`] with the pool of the run, lent for this step, so any number of
    /// worlds share its threads. The result is the same. The default steps without the pool:
    /// Rapier must not wait for the threads its caller runs on (L-physics-33).
    ///
    /// # Errors
    /// As [`PhysicsBackend::step`].
    fn step_on(&mut self, jobs: &JobSystem) -> Result<StepReport> {
        let _ = jobs;
        self.step()
    }

    /// Adds to `out` the bodies that may not be where they were at the last call of this
    /// method, each once: those a step since then found awake (so also in the step in which one
    /// falls asleep), those added, those a call here touched, and every body after a restore. A
    /// body that is not told rests where it was; one that was removed is not told. The order
    /// depends only on the calls made, not on threads or on which bodies touch. Whoever writes
    /// the poses of the bodies somewhere walks this list, not every body (MV-5); a second caller
    /// would take from the first.
    fn take_moved(&mut self, out: &mut Vec<BodyId>);

    /// The contacts of the last step whose impulse reached a body's threshold, in body order.
    fn contact_impulses(&self) -> &[ContactImpulse];

    /// The pairs of bodies that started or stopped touching during the last step, for the
    /// bodies that asked ([`BodyDesc::contact_events`]), and those a sensor (or a layer pair
    /// that only senses) began or stopped overlapping, always; sorted by pair and phase (each
    /// once), replaced by every step and emptied by a restore.
    fn contact_events(&self) -> &[ContactEvent];

    /// Every pair that touches or overlaps after the last step, for the same bodies as
    /// [`PhysicsBackend::contact_events`], with its point, normal and impulse; sorted by pair
    /// (a solid pair before a sensed one), replaced by every step and emptied by a restore.
    /// The default gives none, so a test fake keeps building.
    fn contact_samples(&self) -> &[ContactSample] {
        &[]
    }

    /// Lets the queries see the bodies added since the last step, where they are now. Without it
    /// a backend may find a new body only after the step that follows it. A world built again
    /// from a save calls it, so its first tick answers as the run that saved it. It changes
    /// nothing a step computes. The default does nothing, so a test fake keeps building.
    fn refresh_queries(&mut self) {}

    /// The nearest body a ray hits within `max_distance`. Every query sees the colliders on
    /// the layers of [`QueryFilter::mask`], and sensors only with [`QueryFilter::sensors`].
    ///
    /// # Errors
    /// `ATL-PHYS-0002` for a non-finite origin, a zero direction or a negative distance.
    fn cast_ray(
        &self,
        origin: Vec3,
        direction: Vec3,
        max_distance: Real,
        filter: QueryFilter,
    ) -> Result<Option<RayHit>>;

    /// The first body a shape meets when swept along `direction` up to `max_distance`.
    ///
    /// A sweep that starts inside a body (overlapping it) and does not move out of it at once
    /// hits that body at distance 0, with [`ShapeHit::normal`] along the shortest way out of it
    /// (the direction of least penetration); a sweep that starts inside but moves away from it
    /// may pass it. The character controller's depenetration (EP-4) relies on this rule, so
    /// every backend keeps it.
    ///
    /// # Errors
    /// `ATL-PHYS-0002` for a bad shape, pose, direction or distance.
    fn cast_shape(
        &self,
        shape: &Shape,
        position: Vec3,
        rotation: Quat,
        direction: Vec3,
        max_distance: Real,
        filter: QueryFilter,
    ) -> Result<Option<ShapeHit>>;

    /// The bodies a shape at this pose overlaps, in body order.
    ///
    /// # Errors
    /// `ATL-PHYS-0002` for a bad shape or pose.
    fn overlap(
        &self,
        shape: &Shape,
        position: Vec3,
        rotation: Quat,
        filter: QueryFilter,
    ) -> Result<Vec<BodyId>>;

    /// Saves the whole world (bodies, contacts, joints, sleep state, tick).
    ///
    /// # Errors
    /// `ATL-PHYS-0003` when the backend has no snapshot capability.
    fn save_state(&self) -> Result<PhysicsState>;

    /// Puts the world back as `state` saved it; stepping again replays the same ticks.
    ///
    /// # Errors
    /// `ATL-PHYS-0004` for a state another backend saved.
    fn restore_state(&mut self, state: &PhysicsState) -> Result<()>;

    /// The bytes of `state`, for a file or the network (SV-4): the whole world as
    /// [`save_state`](Self::save_state) holds it, in a layout of the backend's own. A world
    /// restored from them steps on bit for bit as the world that saved.
    ///
    /// # Errors
    /// `ATL-PHYS-0003` when the backend cannot write its state; `ATL-PHYS-0004` for a state
    /// another backend saved.
    fn encode_state(&self, state: &PhysicsState) -> Result<Vec<u8>>;

    /// The state that [`encode_state`](Self::encode_state) wrote in `bytes`. Bytes are
    /// untrusted: everything is read and checked before a state is made, and the world does not
    /// change.
    ///
    /// # Errors
    /// `ATL-PHYS-0004` for bytes of another backend, or of a release or precision of this one
    /// that this build cannot read; `ATL-PHYS-0019` for bytes that are cut, changed or do not
    /// decode.
    fn decode_state(&self, bytes: &[u8]) -> Result<PhysicsState>;

    /// A hash of the simulated state (every body's pose and velocities and the tick): equal
    /// hashes mean the same simulation.
    fn state_hash(&self) -> u64;
}

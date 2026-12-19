//! The data the physics interface takes and returns. Units: metres, seconds, kilograms, newtons.
//! Nothing here names a backend type.

use std::any::Any;

use atlas_collision::ResponseMatrix;
use atlas_core::{err, Result};
use atlas_math::{Quat, Real, Vec3};

use crate::errors::{FOREIGN_STATE, INVALID_VALUE};

mod contacts;
pub use contacts::{ContactEvent, ContactImpulse, ContactPhase, ContactSample};

/// A rigid body of one physics world. The raw value belongs to the backend that made it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BodyId(u64);

impl BodyId {
    /// Wraps a backend's raw body value.
    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }

    /// The backend's raw value.
    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// A joint of one physics world. The raw value belongs to the backend that made it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct JointId(u64);

impl JointId {
    /// Wraps a backend's raw joint value.
    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }

    /// The backend's raw value.
    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// How a body moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyKind {
    /// Never moves (ground, walls).
    Static,
    /// Moved by forces, contacts and joints.
    Dynamic,
    /// Moved by the caller towards a target pose; pushes dynamic bodies, is not pushed.
    Kinematic,
}

/// One box of a [`Shape::Boxes`] compound, axis-aligned in the body frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoxPart {
    /// Centre of the box in the body frame.
    pub center: Vec3,
    /// Half the size along each body axis.
    pub half_extents: Vec3,
}

/// The collision shape of a body, in the body frame.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// A box centred on the body origin.
    Box {
        /// Half the size along each body axis.
        half_extents: Vec3,
    },
    /// A sphere centred on the body origin.
    Sphere {
        /// Radius.
        radius: Real,
    },
    /// A capsule along the body Y axis.
    Capsule {
        /// Half the length of the straight segment.
        half_height: Real,
        /// Radius of the round ends and the segment.
        radius: Real,
    },
    /// A compound of boxes (merged voxel boxes, for example).
    Boxes(Vec<BoxPart>),
}

fn positive(what: &str, value: Real) -> Result<()> {
    if value.is_finite() && value > 0.0 {
        Ok(())
    } else {
        Err(err!(INVALID_VALUE, what = what))
    }
}

fn finite(what: &str, value: Vec3) -> Result<()> {
    if value.is_finite() {
        Ok(())
    } else {
        Err(err!(INVALID_VALUE, what = what))
    }
}

fn positive_vec(what: &str, value: Vec3) -> Result<()> {
    positive(what, value.x)?;
    positive(what, value.y)?;
    positive(what, value.z)
}

impl Shape {
    /// Checks every size is finite and positive and a compound is not empty.
    ///
    /// # Errors
    /// `ATL-PHYS-0002` naming the bad value.
    pub fn validate(&self) -> Result<()> {
        match self {
            Self::Box { half_extents } => positive_vec("box half extents", *half_extents),
            Self::Sphere { radius } => positive("sphere radius", *radius),
            Self::Capsule {
                half_height,
                radius,
            } => {
                positive("capsule half height", *half_height)?;
                positive("capsule radius", *radius)
            }
            Self::Boxes(parts) => {
                if parts.is_empty() {
                    return Err(err!(INVALID_VALUE, what = "an empty box compound"));
                }
                for part in parts {
                    finite("compound box centre", part.center)?;
                    positive_vec("compound box half extents", part.half_extents)?;
                }
                Ok(())
            }
        }
    }
}

/// How the coefficients of two colliders combine at their contact.
///
/// Each collider names a rule for its friction and one for its restitution; of the two
/// colliders' rules the one later in this list wins (`Average` < `Min` < `Multiply` < `Max`),
/// so an ice surface (`Min`) or a rubber one (`Max`) imposes itself on a default one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CombineRule {
    /// The mean of the two values (the default).
    #[default]
    Average,
    /// The smaller value: the slippery or dead surface wins.
    Min,
    /// The product: both must be high for a high value.
    Multiply,
    /// The larger value: the sticky or bouncy surface wins.
    Max,
}

impl CombineRule {
    /// The rule a contact between colliders with rules `a` and `b` uses: the later one.
    #[must_use]
    pub fn of(a: Self, b: Self) -> Self {
        a.max(b)
    }

    /// The coefficient of a contact between a collider with `value_a` and rule `rule_a` and one
    /// with `value_b` and rule `rule_b`.
    #[must_use]
    pub fn combine(value_a: Real, rule_a: Self, value_b: Real, rule_b: Self) -> Real {
        match Self::of(rule_a, rule_b) {
            Self::Average => (value_a + value_b) * 0.5,
            Self::Min => value_a.min(value_b),
            Self::Multiply => value_a * value_b,
            Self::Max => value_a.max(value_b),
        }
    }
}

/// Surface and bulk properties of a body.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    /// Coulomb friction coefficient (0 = ice).
    pub friction: Real,
    /// Bounciness, 0 (no bounce) to 1 (elastic).
    pub restitution: Real,
    /// Density in kg/m3, used when the mass comes from the shape.
    pub density: Real,
    /// How `friction` combines with the other collider's at a contact.
    pub friction_combine: CombineRule,
    /// How `restitution` combines with the other collider's at a contact.
    pub restitution_combine: CombineRule,
}

impl Default for Material {
    fn default() -> Self {
        Self {
            friction: 0.5,
            restitution: 0.0,
            density: 1000.0,
            friction_combine: CombineRule::Average,
            restitution_combine: CombineRule::Average,
        }
    }
}

impl Material {
    fn validate(&self) -> Result<()> {
        let ok = |v: Real| v.is_finite() && v >= 0.0;
        if ok(self.friction) && ok(self.restitution) && ok(self.density) {
            Ok(())
        } else {
            Err(err!(INVALID_VALUE, what = "a material value"))
        }
    }
}

/// Mass, centre of mass and inertia set by the caller (for voxel bodies: occupancy times
/// density).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MassProperties {
    /// Mass in kilograms.
    pub mass: Real,
    /// Centre of mass in the body frame.
    pub center_of_mass: Vec3,
    /// Principal moments of inertia (kg m2).
    pub principal_inertia: Vec3,
    /// Rotation of the principal axes in the body frame.
    pub inertia_frame: Quat,
}

/// Where the mass of a body comes from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mass {
    /// Each solid collider's volume times its material density, placed where the collider is
    /// (an offset collider moves the centre of mass); sensors add nothing.
    FromShape,
    /// Exactly these properties; the colliders add nothing.
    Explicit(MassProperties),
    /// This many kilograms, spread over the solid colliders as `FromShape` would spread their
    /// own mass (the centre of mass stays, the inertia scales with the mass).
    Total(Real),
}

/// World axes a body does not move along ([`BodyDesc::lock_position`]) or turn about
/// ([`BodyDesc::lock_rotation`]); none by default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Axes {
    /// The x axis.
    pub x: bool,
    /// The y axis.
    pub y: bool,
    /// The z axis.
    pub z: bool,
}

/// One collider of a body: a shape placed in the body frame, with its surface, its layers and
/// whether it is a sensor.
///
/// Layers follow `atlas-collision` (one layer model): `layers` are the 32 layers the collider
/// belongs to and `mask` the layers it interacts with; two colliders interact when each belongs
/// to a layer of the other's mask, and then the world's [`PhysicsSettings::response`] matrix
/// decides whether they collide, only sense each other, or ignore each other.
#[derive(Clone, Debug, PartialEq)]
pub struct ColliderDesc {
    /// The shape, in the collider frame.
    pub shape: Shape,
    /// Where the collider frame sits in the body frame.
    pub position: Vec3,
    /// How the collider frame is turned in the body frame.
    pub rotation: Quat,
    /// Its surface and density.
    pub material: Material,
    /// A sensor never pushes: it reports [`ContactPhase::Entered`] and [`ContactPhase::Left`]
    /// for the bodies it overlaps, and queries skip it unless [`QueryFilter::sensors`] is set.
    pub sensor: bool,
    /// The layers it belongs to (a bit mask; layer 0 by default).
    pub layers: u32,
    /// The layers it interacts with (all by default).
    pub mask: u32,
}

impl ColliderDesc {
    /// A solid collider of `shape` at the body origin, on layer 0, interacting with every layer.
    pub fn new(shape: Shape) -> Self {
        Self {
            shape,
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            material: Material::default(),
            sensor: false,
            layers: 1,
            mask: u32::MAX,
        }
    }

    fn validate(&self) -> Result<()> {
        self.shape.validate()?;
        self.material.validate()?;
        finite("collider position", self.position)?;
        if !self.rotation.is_finite() || !self.rotation.is_normalized() {
            return Err(err!(INVALID_VALUE, what = "collider rotation"));
        }
        Ok(())
    }
}

/// Everything needed to add a body.
#[derive(Clone, Debug, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent switches of a description, each named; no state machine"
)]
pub struct BodyDesc {
    /// How it moves.
    pub kind: BodyKind,
    /// Its colliders (at least one), in the body frame.
    pub colliders: Vec<ColliderDesc>,
    /// Where its mass comes from.
    pub mass: Mass,
    /// Position of the body origin.
    pub position: Vec3,
    /// Orientation.
    pub rotation: Quat,
    /// Initial linear velocity (m/s).
    pub linear_velocity: Vec3,
    /// Initial angular velocity (rad/s).
    pub angular_velocity: Vec3,
    /// Continuous collision detection for fast bodies.
    pub ccd: bool,
    /// Gravity times this (1; 0 floats, a negative value rises).
    pub gravity_scale: Real,
    /// How fast the linear velocity decays without contacts (per second; 0 never).
    pub linear_damping: Real,
    /// How fast the angular velocity decays without contacts (per second; 0 never).
    pub angular_damping: Real,
    /// Whether it may fall asleep at rest (yes).
    pub can_sleep: bool,
    /// Whether it starts asleep (no): a body put back as a save found it. Ignored when it
    /// cannot sleep.
    pub sleeping: bool,
    /// The world axes it never moves along.
    pub lock_position: Axes,
    /// The world axes it never turns about.
    pub lock_rotation: Axes,
    /// Report contacts whose impulse in one step reaches this many newton-seconds.
    pub impulse_events: Option<Real>,
    /// Report when this body starts and stops touching another body
    /// ([`ContactEvent`]); a pair reports when either of its bodies asks. Sensors report
    /// whether or not their body asks.
    pub contact_events: bool,
}

impl BodyDesc {
    /// A body of `kind` with one solid collider of `shape` at its origin, at `position`, with
    /// the defaults for everything else.
    pub fn new(kind: BodyKind, shape: Shape, position: Vec3) -> Self {
        Self::with_colliders(kind, vec![ColliderDesc::new(shape)], position)
    }

    /// A body of `kind` with these colliders at `position`, with the defaults for everything
    /// else.
    pub fn with_colliders(kind: BodyKind, colliders: Vec<ColliderDesc>, position: Vec3) -> Self {
        Self {
            kind,
            colliders,
            mass: Mass::FromShape,
            position,
            rotation: Quat::IDENTITY,
            linear_velocity: Vec3::ZERO,
            angular_velocity: Vec3::ZERO,
            ccd: false,
            gravity_scale: 1.0,
            linear_damping: 0.0,
            angular_damping: 0.0,
            can_sleep: true,
            sleeping: false,
            lock_position: Axes::default(),
            lock_rotation: Axes::default(),
            impulse_events: None,
            contact_events: false,
        }
    }

    /// Checks every number of the description, that the body has a collider, and that a
    /// dynamic body whose mass comes from its shapes has a solid one.
    ///
    /// # Errors
    /// `ATL-PHYS-0002` naming the bad value.
    pub fn validate(&self) -> Result<()> {
        if self.colliders.is_empty() {
            return Err(err!(INVALID_VALUE, what = "a body without colliders"));
        }
        for collider in &self.colliders {
            collider.validate()?;
        }
        let solid = self.colliders.iter().any(|c| !c.sensor);
        let spread = matches!(self.mass, Mass::FromShape | Mass::Total(_));
        if self.kind == BodyKind::Dynamic && spread && !solid {
            return Err(err!(
                INVALID_VALUE,
                what = "the mass of a dynamic body made only of sensors"
            ));
        }
        finite("body position", self.position)?;
        finite("linear velocity", self.linear_velocity)?;
        finite("angular velocity", self.angular_velocity)?;
        if !self.rotation.is_finite() || !self.rotation.is_normalized() {
            return Err(err!(INVALID_VALUE, what = "body rotation"));
        }
        match self.mass {
            Mass::Explicit(props) => {
                positive("mass", props.mass)?;
                finite("centre of mass", props.center_of_mass)?;
                positive_vec("principal inertia", props.principal_inertia)?;
                if !props.inertia_frame.is_finite() || !props.inertia_frame.is_normalized() {
                    return Err(err!(INVALID_VALUE, what = "inertia frame"));
                }
            }
            Mass::Total(mass) => positive("mass", mass)?,
            Mass::FromShape => {}
        }
        if !self.gravity_scale.is_finite() {
            return Err(err!(INVALID_VALUE, what = "gravity scale"));
        }
        for (what, damping) in [
            ("linear damping", self.linear_damping),
            ("angular damping", self.angular_damping),
        ] {
            if !damping.is_finite() || damping < 0.0 {
                return Err(err!(INVALID_VALUE, what = what));
            }
        }
        if let Some(threshold) = self.impulse_events {
            if !threshold.is_finite() || threshold < 0.0 {
                return Err(err!(INVALID_VALUE, what = "impulse event threshold"));
            }
        }
        Ok(())
    }
}

/// The state of a body after the last step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BodyState {
    /// Position of the body origin.
    pub position: Vec3,
    /// Orientation.
    pub rotation: Quat,
    /// Linear velocity (m/s).
    pub linear_velocity: Vec3,
    /// Angular velocity (rad/s).
    pub angular_velocity: Vec3,
    /// Asleep: not simulated until something wakes it.
    pub sleeping: bool,
    /// How it moves.
    pub kind: BodyKind,
    /// Its mass in kilograms (from its colliders or set explicitly); only a dynamic body's
    /// mass takes part in the simulation.
    pub mass: Real,
}

/// What a teleport ([`PhysicsBackend::set_pose`](crate::PhysicsBackend::set_pose)) does with
/// the body's velocities.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TeleportVelocity {
    /// The body arrives at rest (a respawn).
    #[default]
    Clear,
    /// The body keeps its linear and angular velocity (a portal).
    Keep,
}

/// A joint motor: drives the joint coordinate towards a target position and velocity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motor {
    /// Target angle (rad) or distance (m).
    pub target_position: Real,
    /// Target angular (rad/s) or linear (m/s) velocity.
    pub target_velocity: Real,
    /// Spring towards the target position.
    pub stiffness: Real,
    /// Damping towards the target velocity.
    pub damping: Real,
    /// Largest force or torque the motor applies.
    pub max_force: Real,
}

/// The degrees of freedom a joint leaves free.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum JointKind {
    /// None: the two bodies move as one.
    Fixed,
    /// Rotation about the anchor.
    Spherical,
    /// Rotation about `axis` (in the frame of body A).
    Revolute {
        /// Hinge axis.
        axis: Vec3,
        /// Smallest and largest angle, if limited.
        limits: Option<[Real; 2]>,
        /// The motor, if driven.
        motor: Option<Motor>,
    },
    /// Translation along `axis` (in the frame of body A).
    Prismatic {
        /// Slide axis.
        axis: Vec3,
        /// Smallest and largest distance, if limited.
        limits: Option<[Real; 2]>,
        /// The motor, if driven.
        motor: Option<Motor>,
    },
}

/// Everything needed to add a joint.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JointDesc {
    /// First body.
    pub body_a: BodyId,
    /// Second body.
    pub body_b: BodyId,
    /// Anchor in the frame of body A.
    pub anchor_a: Vec3,
    /// Anchor in the frame of body B.
    pub anchor_b: Vec3,
    /// Degrees of freedom.
    pub kind: JointKind,
    /// Solve as a reduced-coordinate (multibody) joint; needs [`Capabilities::multibody`].
    pub multibody: bool,
}

/// What a backend can do beyond the trait's common part.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Capabilities {
    /// Reduced-coordinate (multibody) joints.
    pub multibody: bool,
    /// Continuous collision detection.
    pub ccd: bool,
    /// [`crate::PhysicsBackend::save_state`] and `restore_state`.
    pub snapshot: bool,
}

/// Which colliders a query sees (the names of `atlas-collision`'s filter).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueryFilter {
    /// A body the query never reports (usually the one asking).
    pub exclude: Option<BodyId>,
    /// Only colliders on at least one of these layers count (all by default).
    pub mask: u32,
    /// If `false` (the default), sensors do not count.
    pub sensors: bool,
}

impl Default for QueryFilter {
    fn default() -> Self {
        Self {
            exclude: None,
            mask: u32::MAX,
            sensors: false,
        }
    }
}

/// The nearest hit of a ray.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayHit {
    /// The body hit.
    pub body: BodyId,
    /// Distance from the origin along the unit direction.
    pub distance: Real,
    /// Hit point.
    pub point: Vec3,
    /// Surface normal at the hit point.
    pub normal: Vec3,
}

/// The first hit of a swept shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShapeHit {
    /// The body hit.
    pub body: BodyId,
    /// Distance travelled along the unit direction before the contact.
    pub distance: Real,
    /// Contact point on the body hit.
    pub point: Vec3,
    /// Normal on the body hit, pointing out of it.
    pub normal: Vec3,
}

/// Capacity a world is sized for; going past it is reported, never silently dropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Bodies.
    pub max_bodies: usize,
    /// Touching pairs of colliders.
    pub max_contact_pairs: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_bodies: 65_536,
            max_contact_pairs: 262_144,
        }
    }
}

/// How firmly the solver holds contacts and how it pushes overlapping bodies apart. The
/// defaults keep a stack of 20 unit boxes within 1 cm of where it was built (PF-1 of
/// `engine-pitfalls.md`) and a body spawned inside the floor within 2 cm of where it was put
/// (PH-1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SolverSettings {
    /// Solver substeps per step: more allow stiffer contacts and cost more. Default 10.
    pub substeps: u32,
    /// Stiffness of a contact between two moving bodies, as a spring frequency (Hz); a contact
    /// with a fixed body is twice as stiff. A soft contact gives under load: a stack sinks
    /// about as `1 / hertz^2`. Used up to a quarter of the substep rate, above which the
    /// contacts oscillate (measured; `Box2D` v3 clamps the same way). Default 150.
    pub contact_hertz: Real,
    /// The fastest a contact pushes two overlapping bodies apart (m/s). Default 0.5: a cube
    /// spawned half inside the floor rises in about a second and does not throw what stands
    /// on it (at 3 m/s, Rapier's own, the two cubes on it flew 37 cm up and slid on landing).
    pub depenetration_speed: Real,
    /// A contact deeper than this (m) pushes at one point, the middle of its contact points,
    /// so a body spawned inside another rises straight instead of tipping and sliding away;
    /// a shallower contact pushes at every point. `None` always pushes at every point
    /// (Rapier's own). Default 2 cm.
    pub deep_contact: Option<Real>,
}

impl Default for SolverSettings {
    fn default() -> Self {
        Self {
            substeps: 10,
            contact_hertz: 150.0,
            depenetration_speed: 0.5,
            deep_contact: Some(0.02),
        }
    }
}

/// The settings of one world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PhysicsSettings {
    /// Gravity (m/s2).
    pub gravity: Vec3,
    /// The fixed step (s).
    pub dt: Real,
    /// Capacity.
    pub limits: Limits,
    /// Contact solving.
    pub solver: SolverSettings,
    /// What each pair of collision layers does when their colliders meet: collide, only sense
    /// each other (events, no push) or ignore each other. Every pair collides by default.
    pub response: ResponseMatrix,
}

impl Default for PhysicsSettings {
    fn default() -> Self {
        Self {
            gravity: Vec3::new(0.0, -9.81, 0.0),
            dt: 1.0 / 60.0,
            limits: Limits::default(),
            solver: SolverSettings::default(),
            response: ResponseMatrix::new(),
        }
    }
}

impl PhysicsSettings {
    /// Checks gravity is finite, the step, the contact stiffness, the depenetration speed and
    /// the deep contact depth positive, and that there is at least one substep.
    ///
    /// # Errors
    /// `ATL-PHYS-0002` naming the bad value.
    pub fn validate(&self) -> Result<()> {
        finite("gravity", self.gravity)?;
        positive("time step", self.dt)?;
        positive("contact stiffness", self.solver.contact_hertz)?;
        positive("depenetration speed", self.solver.depenetration_speed)?;
        if let Some(depth) = self.solver.deep_contact {
            positive("deep contact depth", depth)?;
        }
        if self.solver.substeps == 0 {
            return Err(err!(INVALID_VALUE, what = "solver substeps"));
        }
        Ok(())
    }

    /// The contact stiffness the solver uses (Hz): `solver.contact_hertz`, at most a quarter of
    /// the substep rate.
    pub fn contact_hertz(&self) -> Real {
        let quarter_rate = (f64::from(self.solver.substeps) as Real) / (4.0 * self.dt);
        self.solver.contact_hertz.min(quarter_rate)
    }
}

/// What one step did.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct StepReport {
    /// Tick reached by the step.
    pub tick: u64,
    /// Bodies in the world.
    pub bodies: usize,
    /// Touching pairs after the step.
    pub contact_pairs: usize,
    /// The world went past one of its [`Limits`].
    pub overflow: bool,
}

/// A saved world, opaque outside the backend that made it.
pub struct PhysicsState {
    backend: &'static str,
    tick: u64,
    data: Box<dyn Any + Send>,
}

impl std::fmt::Debug for PhysicsState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PhysicsState")
            .field("backend", &self.backend)
            .field("tick", &self.tick)
            .finish_non_exhaustive()
    }
}

impl PhysicsState {
    /// Wraps a backend's saved data.
    pub fn new(backend: &'static str, tick: u64, data: Box<dyn Any + Send>) -> Self {
        Self {
            backend,
            tick,
            data,
        }
    }

    /// The backend that saved it.
    pub fn backend(&self) -> &'static str {
        self.backend
    }

    /// The tick it was saved at.
    pub fn tick(&self) -> u64 {
        self.tick
    }

    /// The saved data, if `backend` saved it as a `T`.
    ///
    /// # Errors
    /// `ATL-PHYS-0004` when another backend (or another data type) saved it.
    pub fn data<T: 'static>(&self, backend: &'static str) -> Result<&T> {
        if self.backend != backend {
            return Err(err!(FOREIGN_STATE, from = self.backend, to = backend));
        }
        self.data
            .downcast_ref::<T>()
            .ok_or_else(|| err!(FOREIGN_STATE, from = self.backend, to = backend))
    }
}

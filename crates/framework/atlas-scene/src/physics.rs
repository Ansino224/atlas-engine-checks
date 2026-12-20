//! The physics components of a scene as data (quality plan P4): [`RigidBody`], [`Collider`],
//! [`Colliders`] (more colliders with offsets, sensors and layers; PH-4), [`CollisionLayers`],
//! [`Joint`] (PH-12) and [`CharacterController`]. A project run turns them into bodies of the physics backend
//! (`atlas-runtime`, feature `physics`); the Studio edits them. The defaults are the defaults of
//! `atlas-physics` (`Material` and `CharacterSettings`), checked by a test of the runtime. A
//! collider's `material` names a `physics_material` document (PX-2, `atlas-assets`) whose values
//! replace its own; empty (the default) keeps its own.
//!
//! ```text
//! { id: "ent_box1", transform: { position: [0.0, 2.0, 0.0] },
//!   RigidBody: { kind: "dynamic", ccd: false },
//!   Collider: { shape: "box", half_extents: { x: 0.5, y: 0.5, z: 0.5 }, radius: 0.0,
//!               half_height: 0.0, boxes: [], friction: 0.5, restitution: 0.0, density: 1000.0 } }
//! ```

use atlas_math::{Quat, Real, Vec3};

/// The kinds of a [`RigidBody`].
pub const BODY_KINDS: &[&str] = &["static", "dynamic", "kinematic"]; // fixed: the body kinds of atlas-physics
/// The shapes of a [`Collider`].
pub const COLLIDER_SHAPES: &[&str] = &["box", "sphere", "capsule", "boxes"]; // fixed: the shapes the runtime builds
/// The shapes of a [`ColliderPart`].
pub const PART_SHAPES: &[&str] = &["box", "sphere", "capsule"]; // fixed: the shapes the runtime builds for a part

/// The kinds of a [`Joint`].
pub const JOINT_KINDS: &[&str] = &["fixed", "hinge", "slider", "ball", "distance", "spring"]; // fixed: the kinds the runtime builds

/// What the motor of a [`Joint`] does.
pub const JOINT_MOTORS: &[&str] = &["off", "target", "speed"]; // fixed: the motors the runtime drives

/// How a body moves: `kind` is `static`, `dynamic` or `kinematic` (moved to its
/// `LocalTransform` every tick); `ccd` turns on continuous collision for fast bodies. A dynamic
/// body weighs `mass` (0: its colliders' volume times their density), feels gravity times
/// `gravity_scale`, loses speed and spin at `linear_damping` and `angular_damping` per second,
/// falls asleep at rest unless `can_sleep` is off, and never moves along the world axes of
/// `lock_position` nor turns about those of `lock_rotation` (`x`, `y`, `z` separated by commas;
/// empty: none). These seven were added on 2026-12-05 (PX-3): a scene that leaves them out loads
/// with their defaults, the backend's own.
#[derive(Clone, Debug, PartialEq)]
pub struct RigidBody {
    /// `static`, `dynamic` or `kinematic`.
    pub kind: String,
    /// Continuous collision detection.
    pub ccd: bool,
    /// Mass in kilograms; 0 takes it from the colliders.
    pub mass: Real,
    /// Gravity times this.
    pub gravity_scale: Real,
    /// How fast the speed decays (per second).
    pub linear_damping: Real,
    /// How fast the spin decays (per second).
    pub angular_damping: Real,
    /// It may fall asleep at rest.
    pub can_sleep: bool,
    /// The world axes it never moves along, separated by commas.
    pub lock_position: String,
    /// The world axes it never turns about, separated by commas.
    pub lock_rotation: String,
}

impl Default for RigidBody {
    fn default() -> Self {
        Self {
            kind: "dynamic".to_owned(),
            ccd: false,
            mass: 0.0,
            gravity_scale: 1.0,
            linear_damping: 0.0,
            angular_damping: 0.0,
            can_sleep: true,
            lock_position: String::new(),
            lock_rotation: String::new(),
        }
    }
}
atlas_reflect::reflect!(RigidBody: Persisted {
    kind: String [default("dynamic".to_owned())],
    ccd: bool,
    mass: Real [range(0.0, 1.0e9), unit("kg"), default(0.0)],
    gravity_scale: Real [range(-10.0, 10.0), step(0.1), default(1.0)],
    linear_damping: Real [range(0.0, 100.0), step(0.01), unit("1/s"), default(0.0)],
    angular_damping: Real [range(0.0, 100.0), step(0.01), unit("1/s"), default(0.0)],
    can_sleep: bool [default(true)],
    lock_position: String [default(String::new())],
    lock_rotation: String [default(String::new())]
});

/// One box of a compound collider, in the body frame.
#[derive(Clone, Debug, PartialEq)]
pub struct ColliderBox {
    /// Centre of the box.
    pub center: Vec3,
    /// Half its size along each body axis.
    pub half_extents: Vec3,
}

impl Default for ColliderBox {
    /// A half-metre box at the body origin, as `Collider` and `ColliderPart` start.
    fn default() -> Self {
        Self {
            center: Vec3::ZERO,
            half_extents: Vec3::splat(0.5),
        }
    }
}
atlas_reflect::reflect!(ColliderBox {
    center: Vec3 [unit("m"), default(Vec3::ZERO)],
    half_extents: Vec3 [unit("m"), default(Vec3::splat(0.5))]
});

/// The shape and surface of a body: `shape` is `box` (`half_extents`), `sphere` (`radius`),
/// `capsule` along the body Y axis (`half_height`, `radius`) or `boxes` (`boxes`); the fields
/// another shape uses are ignored. A `material` (a `physics_material` document, PX-2) gives the
/// surface and density, and the collider's own `friction`, `restitution` and `density` are then
/// ignored.
///
/// `one_way` makes it a platform that is passed from below (or from any side but the one
/// `one_way_direction` points to) and stood on; a character goes down through it with the action
/// `drop`. `surface_velocity` moves what rests on it like a conveyor, by friction, while the
/// body stays where it is; it turns with the body, and a scale changes its way but not its
/// speed. Both were added on 2026-12-19 (PH-14); their defaults are a plain collider.
#[derive(Clone, Debug, PartialEq)]
pub struct Collider {
    /// `box`, `sphere`, `capsule` or `boxes`.
    pub shape: String,
    /// Half the size of a box.
    pub half_extents: Vec3,
    /// Radius of a sphere or a capsule.
    pub radius: Real,
    /// Half the straight length of a capsule.
    pub half_height: Real,
    /// The boxes of a compound.
    pub boxes: Vec<ColliderBox>,
    /// The project path of the `physics_material` document whose values it uses instead of the
    /// three below; empty for its own.
    pub material: String,
    /// Coulomb friction (0 is ice).
    pub friction: Real,
    /// Bounciness, 0 to 1.
    pub restitution: Real,
    /// Density in kg/m3 (the mass is the shape's volume times it).
    pub density: Real,
    /// It holds from one side only: what comes another way goes through.
    pub one_way: bool,
    /// The way out of the side that holds, in the frame of the collider.
    pub one_way_direction: Vec3,
    /// How far what meets it may lean from that direction and still be held (degrees).
    pub one_way_angle: Real,
    /// How its surface moves under what touches it (m/s, in the frame of the collider).
    pub surface_velocity: Vec3,
}

impl Default for Collider {
    /// A half-metre box of the default material of `atlas-physics`.
    fn default() -> Self {
        Self {
            shape: "box".to_owned(),
            half_extents: Vec3::splat(0.5),
            radius: 0.5,
            half_height: 0.5,
            boxes: Vec::new(),
            material: String::new(),
            friction: 0.5,
            restitution: 0.0,
            density: 1000.0,
            one_way: false,
            one_way_direction: Vec3::Y,
            one_way_angle: 45.0,
            surface_velocity: Vec3::ZERO,
        }
    }
}
atlas_reflect::reflect!(Collider: Persisted {
    shape: String [default("box".to_owned())],
    half_extents: Vec3 [unit("m"), default(Vec3::splat(0.5))],
    radius: Real [range(0.0, 1.0e6), unit("m"), default(0.5)],
    half_height: Real [range(0.0, 1.0e6), unit("m"), default(0.5)],
    boxes: Vec<ColliderBox> [default(Vec::<ColliderBox>::new())],
    material: String [default(String::new())],
    friction: Real [range(0.0, 10.0), default(0.5)],
    restitution: Real [range(0.0, 1.0), default(0.0)],
    density: Real [range(0.0, 1.0e6), step(1.0), unit("kg/m3"), default(1000.0)],
    one_way: bool [default(false)],
    one_way_direction: Vec3 [default(Vec3::Y)],
    one_way_angle: Real [range(0.0, 89.0), step(1.0), unit("deg"), default(45.0)],
    surface_velocity: Vec3 [unit("m/s"), default(Vec3::ZERO)]
});

/// One collider of a [`Colliders`] list: a `box` (`half_extents`), `sphere` (`radius`) or
/// `capsule` (`half_height`, `radius`) at `position` and turned by `rotation` in the body
/// frame, with its surface (its own values, or those of the `physics_material` document its
/// `material` names), a `sensor` flag (it reports overlaps and never pushes) and its
/// collision layers by name, separated by commas (`layers` it is on, empty for layer 0; `mask`,
/// the layers it meets, empty for all), the names of the project's `collision.layer_names`.
#[derive(Clone, Debug, PartialEq)]
pub struct ColliderPart {
    /// `box`, `sphere` or `capsule`.
    pub shape: String,
    /// Half the size of a box.
    pub half_extents: Vec3,
    /// Radius of a sphere or a capsule.
    pub radius: Real,
    /// Half the straight length of a capsule.
    pub half_height: Real,
    /// Where it sits in the body frame.
    pub position: Vec3,
    /// How it is turned in the body frame.
    pub rotation: Quat,
    /// The project path of the `physics_material` document whose values it uses instead of the
    /// three below; empty for its own.
    pub material: String,
    /// Coulomb friction (0 is ice).
    pub friction: Real,
    /// Bounciness, 0 to 1.
    pub restitution: Real,
    /// Density in kg/m3.
    pub density: Real,
    /// It senses overlaps and never pushes.
    pub sensor: bool,
    /// The layers it is on, separated by commas (empty: layer 0).
    pub layers: String,
    /// The layers it meets, separated by commas (empty: every layer).
    pub mask: String,
    /// It holds from one side only: what comes another way goes through.
    pub one_way: bool,
    /// The way out of the side that holds, in the frame of the collider.
    pub one_way_direction: Vec3,
    /// How far what meets it may lean from that direction and still be held (degrees).
    pub one_way_angle: Real,
    /// How its surface moves under what touches it (m/s, in the frame of the collider).
    pub surface_velocity: Vec3,
}

impl Default for ColliderPart {
    /// A solid half-metre box at the body origin, of the default material, on layer 0.
    fn default() -> Self {
        Self {
            shape: "box".to_owned(),
            half_extents: Vec3::splat(0.5),
            radius: 0.5,
            half_height: 0.5,
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            material: String::new(),
            friction: 0.5,
            restitution: 0.0,
            density: 1000.0,
            sensor: false,
            layers: String::new(),
            mask: String::new(),
            one_way: false,
            one_way_direction: Vec3::Y,
            one_way_angle: 45.0,
            surface_velocity: Vec3::ZERO,
        }
    }
}
atlas_reflect::reflect!(ColliderPart {
    shape: String [default("box".to_owned())],
    half_extents: Vec3 [unit("m"), default(Vec3::splat(0.5))],
    radius: Real [range(0.0, 1.0e6), unit("m"), default(0.5)],
    half_height: Real [range(0.0, 1.0e6), unit("m"), default(0.5)],
    position: Vec3 [unit("m"), default(Vec3::ZERO)],
    rotation: Quat [default(Quat::IDENTITY)],
    material: String [default(String::new())],
    friction: Real [range(0.0, 10.0), default(0.5)],
    restitution: Real [range(0.0, 1.0), default(0.0)],
    density: Real [range(0.0, 1.0e6), step(1.0), unit("kg/m3"), default(1000.0)],
    sensor: bool,
    layers: String,
    mask: String,
    one_way: bool [default(false)],
    one_way_direction: Vec3 [default(Vec3::Y)],
    one_way_angle: Real [range(0.0, 89.0), step(1.0), unit("deg"), default(45.0)],
    surface_velocity: Vec3 [unit("m/s"), default(Vec3::ZERO)]
});

/// More colliders of a body (several shapes, offsets, sensors and layers): a body entity has a
/// `RigidBody` and a [`Collider`], these `parts`, or both (the `Collider` first).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Colliders {
    /// The colliders, in the body frame.
    pub parts: Vec<ColliderPart>,
}
atlas_reflect::reflect!(Colliders: Persisted {
    parts: Vec<ColliderPart> [default(Vec::<ColliderPart>::new())]
});

/// How the [`Collider`] of a body entity, or the capsule of a [`CharacterController`], meets
/// others: the `layers` it is on (empty: layer 0) and the `mask` of layers it meets (empty:
/// every layer), separated by commas, by the names of the project's `collision.layer_names` (or numbers 0 to 31);
/// `contact_events` makes the body report when it starts and stops touching another. A
/// character's queries see only the layers of its mask that its own layers collide with.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CollisionLayers {
    /// The layers it is on, separated by commas (empty: layer 0).
    pub layers: String,
    /// The layers it meets, separated by commas (empty: every layer).
    pub mask: String,
    /// Report contact start and stop events for the body.
    pub contact_events: bool,
}
atlas_reflect::reflect!(CollisionLayers: Persisted {
    layers: String,
    mask: String,
    contact_events: bool
});

/// Holds the body of its entity to the body of the entity `other` (its scene id) at a point of
/// each, `anchor` and `other_anchor`, given in the frames of the two entities (their scales
/// count). `kind` says what stays free:
///
/// - `fixed`: nothing. `hinge`: the turn about `axis`. `slider`: the way along `axis`.
/// - `ball`: every turn. `distance`: everything while the points are at most `length` apart.
/// - `spring`: everything, pulled towards `length` apart by `stiffness` and slowed by `damping`,
///   both per kilogram it moves, so it swings the same at any mass.
///
/// `rest_rotation` is how the entity is turned in the frame of `other` at rest: what `fixed` and
/// `slider` keep, and the angle 0 of a `hinge`. With `limited` a hinge turns from `min` to `max`
/// degrees (less than a full turn apart) and a slider goes from `min` to `max` metres. The two
/// bodies pass through each other unless `collide` is on. One entity has one joint; several may
/// name the same `other`.
///
/// `motor` drives a hinge or a slider (PH-13): `target` to `motor_target` (degrees or metres) as
/// a spring of `stiffness` and `damping`, `speed` at `motor_speed` (a second), reached as fast
/// as `damping` lets it, both for the turn of the body about its own middle (a hinge far from it
/// pulls less for its weight); never with more than `motor_force` (N, or N m for a hinge).
///
/// A joint that carries more than `break_force` newtons in a step breaks: it is gone and
/// `broken` is on, which a save keeps. Turn `broken` off and the joint is made again.
#[derive(Clone, Debug, PartialEq)]
pub struct Joint {
    /// `fixed`, `hinge`, `slider`, `ball`, `distance` or `spring`.
    pub kind: String,
    /// The scene id of the entity with the other body.
    pub other: String,
    /// The held point, in the frame of this entity.
    pub anchor: Vec3,
    /// The held point, in the frame of the other entity.
    pub other_anchor: Vec3,
    /// The axis of a hinge or a slider, in the frame of this entity.
    pub axis: Vec3,
    /// How this entity is turned in the frame of the other at rest.
    pub rest_rotation: Quat,
    /// A hinge or a slider stops at `min` and `max`.
    pub limited: bool,
    /// The smallest angle (degrees) or way (metres).
    pub min: Real,
    /// The largest angle (degrees) or way (metres).
    pub max: Real,
    /// The longest a `distance` gets, and the rest of a `spring`.
    pub length: Real,
    /// Pull of a spring or a motor per metre (or radian), per kilogram it moves.
    pub stiffness: Real,
    /// Pull of a spring or a motor per metre (or radian) a second, per kilogram it moves.
    pub damping: Real,
    /// The two bodies touch each other.
    pub collide: bool,
    /// `off`, `target` or `speed`.
    pub motor: String,
    /// Where a `target` motor drives to (degrees or metres).
    pub motor_target: Real,
    /// How fast a `speed` motor drives (degrees or metres a second).
    pub motor_speed: Real,
    /// The most a motor pulls with (N, or N m for a hinge).
    pub motor_force: Real,
    /// The most the joint carries before it breaks (N); 0: it never does.
    pub break_force: Real,
    /// It broke: there is no joint until this is off again.
    pub broken: bool,
}

impl Default for Joint {
    /// Two bodies held as one, once `other` names the second.
    fn default() -> Self {
        Self {
            kind: "fixed".to_owned(),
            other: String::new(),
            anchor: Vec3::ZERO,
            other_anchor: Vec3::ZERO,
            axis: Vec3::Y,
            rest_rotation: Quat::IDENTITY,
            limited: false,
            min: -45.0,
            max: 45.0,
            length: 1.0,
            stiffness: 100.0,
            damping: 20.0,
            collide: false,
            motor: "off".to_owned(),
            motor_target: 0.0,
            motor_speed: 0.0,
            motor_force: 1.0e6,
            break_force: 0.0,
            broken: false,
        }
    }
}
atlas_reflect::reflect!(Joint: Persisted {
    kind: String [default("fixed".to_owned())],
    other: String [default(String::new())],
    anchor: Vec3 [unit("m"), default(Vec3::ZERO)],
    other_anchor: Vec3 [unit("m"), default(Vec3::ZERO)],
    axis: Vec3 [default(Vec3::Y)],
    rest_rotation: Quat [default(Quat::IDENTITY)],
    limited: bool [default(false)],
    min: Real [range(-1.0e6, 1.0e6), step(0.1), default(-45.0)],
    max: Real [range(-1.0e6, 1.0e6), step(0.1), default(45.0)],
    length: Real [range(0.0, 1.0e6), step(0.01), unit("m"), default(1.0)],
    stiffness: Real [range(0.0, 1.0e9), step(1.0), unit("1/s2"), default(100.0)],
    damping: Real [range(0.0, 1.0e9), step(0.1), unit("1/s"), default(20.0)],
    collide: bool [default(false)],
    motor: String [default("off".to_owned())],
    motor_target: Real [range(-1.0e6, 1.0e6), step(0.1), default(0.0)],
    motor_speed: Real [range(-1.0e6, 1.0e6), step(0.1), default(0.0)],
    motor_force: Real [range(0.0, 1.0e12), step(1.0), default(1.0e6)],
    break_force: Real [range(0.0, 1.0e12), step(1.0), unit("N"), default(0.0)],
    broken: bool [default(false)]
});

/// A character moved by the controller: a capsule of `radius` and `half_height` (its centre is
/// the entity's position) that keeps `skin` from what it touches, walks up steps of `max_step`
/// and slopes up to `max_slope` degrees, sticks to the floor within `snap`, walks at `speed`,
/// jumps at `jump_speed`, falls with `gravity` along `-up` (`fall_multiplier` times harder once
/// it no longer rises), pushes dynamic bodies as a `mass` with at most `push_strength`, and is
/// moved out of geometry at up to `depenetration_speed`. The last three were added on
/// 2026-12-01 and `fall_multiplier` on 2026-12-11 (fix-gravity): a scene that leaves them out
/// loads with their defaults, the controller's own.
#[derive(Clone, Debug, PartialEq)]
pub struct CharacterController {
    /// Capsule radius (m).
    pub radius: Real,
    /// Half the straight length of the capsule (m).
    pub half_height: Real,
    /// Padding from geometry (m).
    pub skin: Real,
    /// Highest step walked up (m).
    pub max_step: Real,
    /// Steepest slope walked on (degrees).
    pub max_slope: Real,
    /// How far down it sticks to the floor while walking (m).
    pub snap: Real,
    /// Walking speed (m/s).
    pub speed: Real,
    /// Speed of a jump along `up` (m/s).
    pub jump_speed: Real,
    /// Gravity in the air (m/s2).
    pub gravity: Real,
    /// How many times `gravity` pulls once it no longer rises (1: the same up and down).
    pub fall_multiplier: Real,
    /// Its up.
    pub up: Vec3,
    /// Its mass (kg), which a push shares with the body pushed.
    pub mass: Real,
    /// The largest force a push gives a body (N; 0 never pushes).
    pub push_strength: Real,
    /// How fast it is moved out of geometry it starts a step inside (m/s; 0 never moves it).
    pub depenetration_speed: Real,
}

impl Default for CharacterController {
    /// The controller settings of `atlas-physics`, walking at 4 m/s and jumping at 5 m/s.
    fn default() -> Self {
        Self {
            radius: 0.3,
            half_height: 0.6,
            skin: 0.02,
            max_step: 0.35,
            max_slope: 45.0,
            snap: 0.3,
            speed: 4.0,
            jump_speed: 5.0,
            gravity: 9.81,
            fall_multiplier: 1.0,
            up: Vec3::Y,
            mass: 70.0,
            push_strength: 100.0,
            depenetration_speed: 5.0,
        }
    }
}
atlas_reflect::reflect!(CharacterController: Persisted {
    radius: Real [range(0.0, 1.0e3), unit("m"), default(0.3)],
    half_height: Real [range(0.0, 1.0e3), unit("m"), default(0.6)],
    skin: Real [range(0.0, 1.0), step(0.001), unit("m"), default(0.02)],
    max_step: Real [range(0.0, 1.0e3), unit("m"), default(0.35)],
    max_slope: Real [range(0.0, 90.0), step(0.5), unit("deg"), default(45.0)],
    snap: Real [range(0.0, 1.0e3), unit("m"), default(0.3)],
    speed: Real [range(0.0, 1.0e4), step(0.1), unit("m/s"), default(4.0)],
    jump_speed: Real [range(0.0, 1.0e4), step(0.1), unit("m/s"), default(5.0)],
    gravity: Real [range(0.0, 1.0e4), step(0.1), unit("m/s2"), default(9.81)],
    fall_multiplier: Real [range(0.01, 100.0), step(0.1), default(1.0)],
    up: Vec3 [default(Vec3::Y)],
    mass: Real [range(0.001, 1.0e6), unit("kg"), default(70.0)],
    push_strength: Real [range(0.0, 1.0e6), unit("N"), default(100.0)],
    depenetration_speed: Real [range(0.0, 1.0e3), step(0.1), unit("m/s"), default(5.0)]
});

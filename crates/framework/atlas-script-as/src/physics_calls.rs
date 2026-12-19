//! The physics calls of a script (PH-15, [game script calls](../../../docs/design/foundations/game-script-calls.md)
//! section 9), the same for the `.as` and Lua scripts. Units are metres, seconds, kilograms and
//! radians; every place, direction, velocity and push is along the world's axes.
//!
//! - Pushes of the body of the entity the call runs for: `set_velocity(x, y, z)` (m/s),
//!   `set_angular_velocity(x, y, z)` (rad/s), `add_impulse(x, y, z)` (N s, at the centre of
//!   mass) and `add_force(x, y, z)` (N, during the next step only). They wait until the call
//!   ends well and are applied, with the teleports, in call order before the next physics step;
//!   a push that changes something wakes a sleeping body.
//! - `body_velocity(axis)`, `body_angular_velocity(axis)`: what the newest step left.
//! - Casts through the world the newest step left: `ray_cast(x, y, z, dx, dy, dz, distance,
//!   "layers")`, and `sphere_cast(radius, ...)`, `box_cast(hx, hy, hz, ...)` and
//!   `capsule_cast(half_height, radius, ...)` with the same seven numbers and layers after the
//!   size. The direction needs no unit length. A cast answers whether it hit; it finds the
//!   nearest body on one of the layers (an empty text: every layer), never a sensor and never
//!   the entity's own body.
//! - `hit_entity()`, `hit_distance()`, `hit_point(axis)`, `hit_normal(axis)`: the hit of the
//!   call's last cast.
//!
//! A body that cannot be pushed fails the call with `ATL-SCR-0015`, a hit read without one with
//! `ATL-SCR-0016`, a number that is not finite, past [`MAX_PHYSICS_NUMBER`] or out of range
//! with `ATL-SCR-0014`.

use atlas_core::{AtlasError, Diagnostic, Result};
use atlas_ecs::Entity;
use atlas_lang::Value;
use atlas_math::Real;
use atlas_vm::errors::{ARGUMENT_RANGE, BODY_REFUSED, NO_HIT};

use crate::bodies::{Bodies, BodyCall, Teleport, MAX_PHYSICS_NUMBER};
use crate::contacts::{axis_of, entity_id};

/// The casts one call may make; a step of the script's budget does not weigh a cast.
pub const MAX_CASTS: u32 = 1024; // fixed: bounds the time of one call; far above what a script needs

/// What the body of an entity is to a push.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BodyIs {
    /// The entity has no body.
    #[default]
    None,
    /// A body that does not move.
    Static,
    /// A body that follows its entity's transform.
    Kinematic,
    /// The capsule of a character.
    Character,
    /// A body that pushes move.
    Dynamic,
}

/// The velocities of a body after the newest step.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BodyMotion {
    /// Metres per second.
    pub linear: [f64; 3],
    /// Radians per second.
    pub angular: [f64; 3],
}

/// What a cast sweeps (a box along the world's axes, a capsule upright along y).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CastShape {
    /// A point.
    Ray,
    /// A sphere of this radius.
    Sphere(f64),
    /// A box of these half sizes.
    Box([f64; 3]),
    /// A capsule: the half height of its middle part, and its radius.
    Capsule(f64, f64),
}

/// A cast, its numbers checked: finite, the sizes above zero, the distance not negative.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cast<'a> {
    /// What is swept.
    pub shape: CastShape,
    /// Where it starts (the centre of the shape).
    pub origin: [f64; 3],
    /// Where to: not zero, its largest part 1 or -1.
    pub direction: [f64; 3],
    /// How far, in metres.
    pub distance: f64,
    /// The layers it sees, separated by commas; empty for every layer.
    pub layers: &'a str,
}

/// What a cast hit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// The entity of the body.
    pub entity: Entity,
    /// How far the point or shape went, in metres.
    pub distance: f64,
    /// The world point of the hit.
    pub point: [f64; 3],
    /// The unit normal of the surface, out of the body.
    pub normal: [f64; 3],
}

/// One physics call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhysicsCall {
    /// `set_velocity`.
    SetVelocity,
    /// `set_angular_velocity`.
    SetAngularVelocity,
    /// `add_impulse`.
    AddImpulse,
    /// `add_force`.
    AddForce,
    /// `body_velocity`.
    Velocity,
    /// `body_angular_velocity`.
    AngularVelocity,
    /// `ray_cast`.
    RayCast,
    /// `sphere_cast`.
    SphereCast,
    /// `box_cast`.
    BoxCast,
    /// `capsule_cast`.
    CapsuleCast,
    /// `hit_entity`.
    HitEntity,
    /// `hit_distance`.
    HitDistance,
    /// `hit_point`.
    HitPoint,
    /// `hit_normal`.
    HitNormal,
}

/// The physics calls by name.
pub const PHYSICS_CALLS: [(&str, PhysicsCall); 14] = [
    ("set_velocity", PhysicsCall::SetVelocity),
    ("set_angular_velocity", PhysicsCall::SetAngularVelocity),
    ("add_impulse", PhysicsCall::AddImpulse),
    ("add_force", PhysicsCall::AddForce),
    ("body_velocity", PhysicsCall::Velocity),
    ("body_angular_velocity", PhysicsCall::AngularVelocity),
    ("ray_cast", PhysicsCall::RayCast),
    ("sphere_cast", PhysicsCall::SphereCast),
    ("box_cast", PhysicsCall::BoxCast),
    ("capsule_cast", PhysicsCall::CapsuleCast),
    ("hit_entity", PhysicsCall::HitEntity),
    ("hit_distance", PhysicsCall::HitDistance),
    ("hit_point", PhysicsCall::HitPoint),
    ("hit_normal", PhysicsCall::HitNormal),
]; // fixed: the physics calls of both script languages

impl PhysicsCall {
    /// The call named `name`.
    #[must_use]
    pub fn of(name: &str) -> Option<Self> {
        let found = PHYSICS_CALLS.iter().find(|(known, _)| *known == name);
        found.map(|(_, call)| *call)
    }

    /// Its name in a script.
    #[must_use]
    pub fn name(self) -> &'static str {
        let found = PHYSICS_CALLS.iter().find(|(_, call)| *call == self);
        found.map_or("", |(name, _)| name)
    }

    /// How many numbers it takes.
    #[must_use]
    pub const fn numbers(self) -> usize {
        match self {
            Self::SetVelocity | Self::SetAngularVelocity | Self::AddImpulse | Self::AddForce => 3,
            Self::RayCast => 7,
            Self::SphereCast => 8,
            Self::CapsuleCast => 9,
            Self::BoxCast => 10,
            Self::HitEntity | Self::HitDistance => 0,
            Self::Velocity | Self::AngularVelocity | Self::HitPoint | Self::HitNormal => 1,
        }
    }

    /// Whether its one number is an axis (an integer).
    #[must_use]
    pub const fn takes_axis(self) -> bool {
        self.numbers() == 1
    }

    /// Whether the names of layers follow its numbers.
    #[must_use]
    pub const fn takes_layers(self) -> bool {
        self.numbers() >= Self::RayCast.numbers()
    }
}

/// What a physics call answers, in the types both languages share.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PhysicsAnswer {
    /// A push.
    Nothing,
    /// A cast: whether it hit.
    Hit(bool),
    /// `hit_entity` ([`entity_id`]).
    Id(i64),
    /// A part of a velocity, a point or a normal, or a distance.
    Number(f64),
}

/// The arguments of a physics call.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PhysicsArgs<'a> {
    /// The numbers of a push or of a cast, with the layers of a cast.
    Numbers(&'a [f64], &'a str),
    /// The axis of a read (0 for one that takes none).
    Axis(i64),
}

/// The run and the entity a physics call is made for.
#[derive(Clone, Copy)]
pub struct PhysicsContext<'a> {
    /// The bodies of the run, if it has any.
    pub bodies: Option<&'a dyn Bodies>,
    /// The entity the call runs for.
    pub entity: Option<Entity>,
    /// What its body will be, when the next step makes it ([`Bodies::coming`]).
    pub coming: BodyIs,
    /// Whether the game is paused.
    pub paused: bool,
}

/// The body requests and the last hit of one call into a script.
#[derive(Debug, Default)]
pub struct PhysicsCalls {
    requests: Vec<BodyCall>,
    hit: Option<Hit>,
    casts: u32,
}

/// The `ATL-SCR-0014` of `call` given the number `value` for its `what`, which takes `range`.
fn bad_number(call: PhysicsCall, what: &str, value: f64, range: &str) -> AtlasError {
    AtlasError::coded(Diagnostic::new(
        &ARGUMENT_RANGE,
        &[
            ("call", call.name().to_owned()),
            ("what", what.to_owned()),
            ("value", value.to_string()),
            ("range", range.to_owned()),
        ],
    ))
}

fn internal(call: PhysicsCall) -> AtlasError {
    AtlasError::Internal(format!("{} has the wrong arguments", call.name()))
}

/// Checks that the physics can work with every number of `call`: none past
/// [`MAX_PHYSICS_NUMBER`], but for the direction and the distance of a cast (its last four),
/// which only have to be finite.
fn in_range(call: PhysicsCall, numbers: &[f64]) -> Result<()> {
    let sweep = if call.takes_layers() { 4 } else { 0 };
    let placed = numbers.len().saturating_sub(sweep);
    for (at, n) in numbers.iter().enumerate() {
        let what = || format!("the argument {}", at + 1);
        if !n.is_finite() {
            return Err(bad_number(call, &what(), *n, "a finite number"));
        }
        if at < placed && n.abs() > MAX_PHYSICS_NUMBER {
            let range = format!("a number from -{MAX_PHYSICS_NUMBER:e} to {MAX_PHYSICS_NUMBER:e}");
            return Err(bad_number(call, &what(), *n, &range));
        }
    }
    Ok(())
}

/// The cast `call` makes of its finite `numbers`.
fn cast_of<'a>(call: PhysicsCall, numbers: &[f64], layers: &'a str) -> Result<Cast<'a>> {
    let sizes = call
        .numbers()
        .saturating_sub(PhysicsCall::RayCast.numbers());
    let (Some(size), Some(&[x, y, z, dx, dy, dz, distance])) =
        (numbers.get(..sizes), numbers.get(sizes..))
    else {
        return Err(internal(call));
    };
    for (at, n) in size.iter().enumerate() {
        if *n as Real <= 0.0 {
            let what = format!("the argument {}", at + 1);
            return Err(bad_number(call, &what, *n, "a size above 0"));
        }
    }
    let shape = match *size {
        [] => CastShape::Ray,
        [radius] => CastShape::Sphere(radius),
        [half_height, radius] => CastShape::Capsule(half_height, radius),
        [x, y, z] => CastShape::Box([x, y, z]),
        _ => return Err(internal(call)),
    };
    if distance < 0.0 {
        let range = "a distance of 0 or more";
        return Err(bad_number(call, "the distance", distance, range));
    }
    // Scaled by its largest part, so a very long or very short direction keeps its way when it
    // is made a unit vector.
    let largest = dx.abs().max(dy.abs()).max(dz.abs());
    if largest == 0.0 {
        let range = "a direction that is not zero";
        return Err(bad_number(call, "the direction", 0.0, range));
    }
    Ok(Cast {
        shape,
        origin: [x, y, z],
        direction: [dx, dy, dz].map(|d| d / largest),
        distance,
        layers,
    })
}

impl PhysicsCalls {
    /// Forgets the requests and the hit of the last call.
    pub fn clear(&mut self) {
        self.requests.clear();
        self.hit = None;
        self.casts = 0;
    }

    /// Takes a teleport when the entity has a body; whether it was taken.
    pub fn teleport(&mut self, with: PhysicsContext<'_>, numbers: &[f64]) -> bool {
        match (with.bodies, with.entity, Teleport::of(numbers)) {
            (Some(bodies), Some(entity), Some(teleport)) if bodies.has(entity) => {
                self.requests.push(BodyCall::Teleport(teleport));
                true
            }
            _ => false,
        }
    }

    /// Sends the requests of a call that ended well, in call order.
    pub fn send(&mut self, bodies: Option<&dyn Bodies>, entity: Option<Entity>) {
        let requests = std::mem::take(&mut self.requests);
        if let (Some(bodies), Some(entity), false) = (bodies, entity, requests.is_empty()) {
            bodies.send(entity, requests);
        }
    }

    /// The answer of `call` with `args`; a push waits for [`PhysicsCalls::send`].
    ///
    /// # Errors
    /// `ATL-SCR-0014` for a number that is not finite or out of range, or a cast past
    /// [`MAX_CASTS`]; `ATL-SCR-0015` for a body the call cannot act on; `ATL-SCR-0016` for a hit
    /// read without one; the run's error for an unknown layer.
    pub fn answer(
        &mut self,
        with: PhysicsContext<'_>,
        call: PhysicsCall,
        args: PhysicsArgs<'_>,
    ) -> Result<PhysicsAnswer> {
        match args {
            PhysicsArgs::Numbers(numbers, layers) if call.takes_layers() => {
                self.cast(with, call, numbers, layers)
            }
            PhysicsArgs::Numbers(numbers, _) => self.push(with, call, numbers),
            PhysicsArgs::Axis(axis) => self.read(with, call, axis),
        }
        .map(|answer| {
            if matches!(answer, PhysicsAnswer::Number(n) if n == 0.0) {
                // One zero for both signs, so a script prints and compares the same.
                PhysicsAnswer::Number(0.0)
            } else {
                answer
            }
        })
    }

    fn push(
        &mut self,
        with: PhysicsContext<'_>,
        call: PhysicsCall,
        numbers: &[f64],
    ) -> Result<PhysicsAnswer> {
        let &[x, y, z] = numbers else {
            return Err(internal(call));
        };
        in_range(call, numbers)?;
        with.pushable(call)?;
        let value = [x, y, z];
        self.requests.push(match call {
            PhysicsCall::SetVelocity => BodyCall::Velocity(value),
            PhysicsCall::SetAngularVelocity => BodyCall::AngularVelocity(value),
            PhysicsCall::AddImpulse => BodyCall::Impulse(value),
            PhysicsCall::AddForce => BodyCall::Force(value),
            _ => return Err(internal(call)),
        });
        Ok(PhysicsAnswer::Nothing)
    }

    fn cast(
        &mut self,
        with: PhysicsContext<'_>,
        call: PhysicsCall,
        numbers: &[f64],
        layers: &str,
    ) -> Result<PhysicsAnswer> {
        in_range(call, numbers)?;
        let cast = cast_of(call, numbers, layers)?;
        self.casts += 1;
        if self.casts > MAX_CASTS {
            let range = format!("at most {MAX_CASTS}");
            let what = "the number of casts in one call of the script";
            return Err(bad_number(call, what, f64::from(self.casts), &range));
        }
        self.hit = match with.bodies {
            Some(bodies) => bodies.cast(with.entity, &cast)?,
            None => None,
        };
        Ok(PhysicsAnswer::Hit(self.hit.is_some()))
    }

    fn read(
        &self,
        with: PhysicsContext<'_>,
        call: PhysicsCall,
        axis: i64,
    ) -> Result<PhysicsAnswer> {
        let name = call.name();
        match call {
            PhysicsCall::Velocity => {
                return axis_of(with.motion(call)?.linear, name, axis).map(PhysicsAnswer::Number)
            }
            PhysicsCall::AngularVelocity => {
                return axis_of(with.motion(call)?.angular, name, axis).map(PhysicsAnswer::Number)
            }
            _ => {}
        }
        let hit = self.hit.ok_or_else(|| {
            let reason = if self.casts > 0 {
                "the last cast hit nothing"
            } else {
                "no cast was made since the script's tick began"
            };
            AtlasError::coded(Diagnostic::new(
                &NO_HIT,
                &[("call", name.to_owned()), ("reason", reason.to_owned())],
            ))
        })?;
        Ok(match call {
            PhysicsCall::HitEntity => PhysicsAnswer::Id(entity_id(hit.entity)),
            PhysicsCall::HitDistance => PhysicsAnswer::Number(hit.distance),
            PhysicsCall::HitPoint => PhysicsAnswer::Number(axis_of(hit.point, name, axis)?),
            PhysicsCall::HitNormal => PhysicsAnswer::Number(axis_of(hit.normal, name, axis)?),
            _ => return Err(internal(call)),
        })
    }

    /// The answer of an `.as` call with the values the compiler gave it.
    ///
    /// # Errors
    /// The errors of [`PhysicsCalls::answer`]; `Internal` for arguments the compiler would not
    /// have given.
    pub(crate) fn script_answer(
        &mut self,
        with: PhysicsContext<'_>,
        call: PhysicsCall,
        layers: &str,
        args: &[Value],
    ) -> Result<Option<Value>> {
        let answer = match args {
            [] => self.answer(with, call, PhysicsArgs::Axis(0)),
            [Value::I32(axis)] => self.answer(with, call, PhysicsArgs::Axis(i64::from(*axis))),
            _ => {
                let numbers = script_numbers(args)?;
                self.answer(with, call, PhysicsArgs::Numbers(&numbers, layers))
            }
        }?;
        Ok(match answer {
            PhysicsAnswer::Nothing => None,
            PhysicsAnswer::Hit(hit) => Some(Value::Bool(hit)),
            PhysicsAnswer::Id(id) => Some(Value::I64(id)),
            PhysicsAnswer::Number(n) => Some(Value::F64(n)),
        })
    }
}

/// The numbers of an `.as` call that takes only doubles.
pub(crate) fn script_numbers(args: &[Value]) -> Result<Vec<f64>> {
    args.iter()
        .map(|a| match a {
            Value::F64(f) => Ok(*f),
            _ => Err(AtlasError::Internal("a body call takes numbers".to_owned())),
        })
        .collect()
}

impl PhysicsContext<'_> {
    /// What the body of the entity is, or will be after the next step makes it.
    fn kind(&self) -> BodyIs {
        match (self.bodies, self.entity) {
            (Some(bodies), Some(entity)) if bodies.has(entity) => bodies.kind(entity),
            _ => self.coming,
        }
    }

    fn refused(&self, call: PhysicsCall) -> AtlasError {
        let reason = match self.kind() {
            BodyIs::None if self.entity.is_none() => {
                "the tick declares no component, so it runs for no entity"
            }
            BodyIs::None => "the entity has no physics body",
            BodyIs::Static => "the body is static and never moves",
            BodyIs::Kinematic => "the body is kinematic and follows its LocalTransform",
            BodyIs::Character => "the body is a character, which its controller moves",
            BodyIs::Dynamic => "the game is paused, so no physics step takes the push",
        };
        AtlasError::coded(Diagnostic::new(
            &BODY_REFUSED,
            &[
                ("call", call.name().to_owned()),
                ("reason", reason.to_owned()),
            ],
        ))
    }

    /// Refuses a push the body would not follow.
    fn pushable(&self, call: PhysicsCall) -> Result<()> {
        if self.kind() == BodyIs::Dynamic && !self.paused {
            Ok(())
        } else {
            Err(self.refused(call))
        }
    }

    /// The velocities of the entity's body (at rest before the step that makes it).
    fn motion(&self, call: PhysicsCall) -> Result<BodyMotion> {
        match (self.bodies, self.entity, self.kind()) {
            (_, _, BodyIs::None) => Err(self.refused(call)),
            (Some(bodies), Some(entity), _) => Ok(bodies.motion(entity)),
            _ => Ok(BodyMotion::default()),
        }
    }
}

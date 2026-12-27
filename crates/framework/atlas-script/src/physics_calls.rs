//! The physics calls of a script (PH-15, [game script calls](../../../docs/design/foundations/game-script-calls.md)
//! section 9), the same for the `.as` and Lua scripts. Units are metres, seconds, kilograms and
//! radians; every place, direction, velocity and push is along the world's axes.
//!
//! - Pushes of the body of the entity the call runs for: `set_velocity(x, y, z)` (m/s),
//!   `set_angular_velocity(x, y, z)` (rad/s), `add_impulse(x, y, z)` (N s, at the centre of
//!   mass) and `add_force(x, y, z)` (N, during the next step only). They wait until the call
//!   ends well and are applied, with the teleports, in call order before the next physics step;
//!   a push that changes something wakes a sleeping body.
//! - A character: `character_walk(right, forward)` (m/s, along its own axes) or
//!   `character_walk(x, y, z)` (m/s, along the world's) walks it during the next step in place of
//!   the `move`, `jump` and `drop` of the input map, and `character_jump(height)` (m) jumps from
//!   the ground as high as that. The last of each before the step counts. `character_grounded()`
//!   is whether it stood on something after the newest step.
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

use crate::bodies::{Bodies, BodyCall, MAX_PHYSICS_NUMBER};
use crate::calls::{Answer, Call};
use crate::contacts::axis_of;
use crate::game::GamePause;
use crate::run::{Ask, Running};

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

/// The body requests and the last hit of one call into a script.
#[derive(Debug, Default)]
pub(crate) struct PhysicsCalls {
    pub(crate) requests: Vec<BodyCall>,
    hit: Option<Hit>,
    casts: u32,
}

impl PhysicsCalls {
    /// Forgets the requests and the hit of the last call.
    pub(crate) fn clear(&mut self) {
        self.requests.clear();
        self.hit = None;
        self.casts = 0;
    }

    /// Sends the requests of a call that ended well, in call order.
    pub(crate) fn send(&mut self, bodies: Option<&dyn Bodies>, entity: Option<Entity>) {
        let requests = std::mem::take(&mut self.requests);
        if let (Some(bodies), Some(entity), false) = (bodies, entity, requests.is_empty()) {
            bodies.send(entity, requests);
        }
    }
}

/// The `ATL-SCR-0014` of `call` given the number `value` for its `what`, which takes `range`.
pub(crate) fn bad_number(call: &Call, what: &str, value: f64, range: &str) -> AtlasError {
    AtlasError::coded(Diagnostic::new(
        &ARGUMENT_RANGE,
        &[
            ("call", call.flat.to_owned()),
            ("what", what.to_owned()),
            ("value", value.to_string()),
            ("range", range.to_owned()),
        ],
    ))
}

/// Checks that the physics can work with every number of `call`: none past
/// [`MAX_PHYSICS_NUMBER`], but for the last `sweep` ones (the direction and the distance of a
/// cast), which only have to be finite.
pub(crate) fn in_range(call: &Call, numbers: &[f64], sweep: usize) -> Result<()> {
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

/// The cast a call makes of its finite `numbers`: the sizes of its shape, then the place, the
/// direction and the distance.
fn cast_of<'a>(ask: &Ask<'a>, numbers: &[f64]) -> Result<Cast<'a>> {
    let call = ask.call;
    let sizes = numbers.len().saturating_sub(7);
    let (Some(size), Some(&[x, y, z, dx, dy, dz, distance])) =
        (numbers.get(..sizes), numbers.get(sizes..))
    else {
        return Err(ask.wrong());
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
        _ => return Err(ask.wrong()),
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
        layers: ask.name(0)?,
    })
}

/// A push of the body of the entity, `make` of its three numbers; it waits until the call of the
/// script ends well.
pub(crate) fn push(run: &mut Running<'_>, ask: &Ask<'_>, make: fn([f64; 3]) -> BodyCall) -> Answer {
    in_range(ask.call, &ask.numbers()?, 0)?;
    let value = ask.point(0)?;
    let paused = run.sinks.game.is_some_and(GamePause::paused);
    if kind(run, ask) != BodyIs::Dynamic || paused {
        return Err(refused(run, ask));
    }
    run.physics.requests.push(make(value));
    Ok(None)
}

/// Refuses `ask` for an entity that is not a character.
fn need_character(run: &Running<'_>, ask: &Ask<'_>) -> Result<()> {
    let reason = match kind(run, ask) {
        BodyIs::Character => return Ok(()),
        _ if run.entity.is_none() => "the tick declares no component, so it runs for no entity",
        _ => "the entity is not a character: it has no CharacterController",
    };
    Err(body_refused(ask.call, reason))
}

/// `character_grounded`: `false` before the step that makes the character.
pub(crate) fn grounded(run: &mut Running<'_>, ask: &Ask<'_>) -> Answer {
    need_character(run, ask)?;
    let grounded = match (run.sinks.bodies, run.entity) {
        (Some(bodies), Some(entity)) => bodies.grounded(entity),
        _ => false,
    };
    Ok(Some(Value::Bool(grounded)))
}

/// A request of the character of the entity; it waits until the call of the script ends well.
fn move_character(run: &mut Running<'_>, ask: &Ask<'_>, call: BodyCall) -> Answer {
    need_character(run, ask)?;
    if run.sinks.game.is_some_and(GamePause::paused) {
        let reason = "the game is paused, so no step moves the character";
        return Err(body_refused(ask.call, reason));
    }
    run.physics.requests.push(call);
    Ok(None)
}

/// `character_walk`: along its own axes (two numbers) or those of the world (three).
pub(crate) fn walk(run: &mut Running<'_>, ask: &Ask<'_>) -> Answer {
    let numbers = ask.numbers()?;
    in_range(ask.call, &numbers, 0)?;
    let call = match *numbers {
        [right, forward] => BodyCall::Stride([right, forward]),
        [x, y, z] => BodyCall::Walk([x, y, z]),
        _ => return Err(ask.wrong()),
    };
    move_character(run, ask, call)
}

/// `character_jump`.
pub(crate) fn jump(run: &mut Running<'_>, ask: &Ask<'_>) -> Answer {
    let height = ask.number(0)?;
    in_range(ask.call, &[height], 0)?;
    if height < 0.0 {
        return Err(bad_number(ask.call, "the height", height, "0 or more"));
    }
    move_character(run, ask, BodyCall::Jump(height))
}

/// A cast: whether it hit.
pub(crate) fn cast(run: &mut Running<'_>, ask: &Ask<'_>) -> Answer {
    let numbers = ask.numbers()?;
    in_range(ask.call, &numbers, 4)?;
    let cast = cast_of(ask, &numbers)?;
    let casts = run.physics.casts + 1;
    run.physics.casts = casts;
    if casts > MAX_CASTS {
        let range = format!("at most {MAX_CASTS}");
        let what = "the number of casts in one call of the script";
        return Err(bad_number(ask.call, what, f64::from(casts), &range));
    }
    run.physics.hit = match run.sinks.bodies {
        Some(bodies) => bodies.cast(run.entity, &cast)?,
        None => None,
    };
    Ok(Some(Value::Bool(run.physics.hit.is_some())))
}

/// The part of a velocity of the body (at rest before the step that makes it) along the axis the
/// call names.
pub(crate) fn motion(run: &Running<'_>, ask: &Ask<'_>, of: fn(&BodyMotion) -> [f64; 3]) -> Answer {
    let motion = match (run.sinks.bodies, run.entity, kind(run, ask)) {
        (_, _, BodyIs::None) => return Err(refused(run, ask)),
        (Some(bodies), Some(entity), _) => bodies.motion(entity),
        _ => BodyMotion::default(),
    };
    along(ask, of(&motion))
}

/// The hit of the last cast.
pub(crate) fn hit(run: &Running<'_>, ask: &Ask<'_>) -> Result<Hit> {
    run.physics.hit.ok_or_else(|| {
        let reason = if run.physics.casts > 0 {
            "the last cast hit nothing"
        } else {
            "no cast was made since the script's tick began"
        };
        AtlasError::coded(Diagnostic::new(
            &NO_HIT,
            &[
                ("call", ask.call.flat.to_owned()),
                ("reason", reason.to_owned()),
            ],
        ))
    })
}

/// The part of a vector of the last hit along the axis the call names.
pub(crate) fn hit_part(run: &Running<'_>, ask: &Ask<'_>, of: fn(&Hit) -> [f64; 3]) -> Answer {
    along(ask, of(&hit(run, ask)?))
}

/// The component of `vector` along the axis the call names.
fn along(ask: &Ask<'_>, vector: [f64; 3]) -> Answer {
    let part = axis_of(vector, ask.call.flat, ask.int(0)?)?;
    Ok(Some(Value::F64(one_zero(part))))
}

/// One zero for both signs, so a script prints and compares the same.
pub(crate) fn one_zero(n: f64) -> f64 {
    if n == 0.0 {
        0.0
    } else {
        n
    }
}

/// What the body of the entity is, or will be after the next step makes it.
fn kind(run: &Running<'_>, ask: &Ask<'_>) -> BodyIs {
    match (run.sinks.bodies, run.entity) {
        (Some(bodies), Some(entity)) if bodies.has(entity) => bodies.kind(entity),
        _ => run
            .coming
            .or_else(|| ask.world.map(|world| run.coming_in(world)))
            .unwrap_or_default(),
    }
}

/// The refusal of a call the body of the entity cannot answer or follow.
fn refused(run: &Running<'_>, ask: &Ask<'_>) -> AtlasError {
    let reason = match kind(run, ask) {
        BodyIs::None if run.entity.is_none() => {
            "the tick declares no component, so it runs for no entity"
        }
        BodyIs::None => "the entity has no physics body",
        BodyIs::Static => "the body is static and never moves",
        BodyIs::Kinematic => "the body is kinematic and follows its LocalTransform",
        BodyIs::Character => "the body is a character, which its controller moves",
        BodyIs::Dynamic => "the game is paused, so no physics step takes the push",
    };
    body_refused(ask.call, reason)
}

fn body_refused(call: &Call, reason: &str) -> AtlasError {
    AtlasError::coded(Diagnostic::new(
        &BODY_REFUSED,
        &[
            ("call", call.flat.to_owned()),
            ("reason", reason.to_owned()),
        ],
    ))
}

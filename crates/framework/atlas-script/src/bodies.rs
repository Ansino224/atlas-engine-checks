//! The physics body calls of a script (L-runtime-42), the same for the `.as` and Lua scripts:
//! `teleport(x, y, z)` and `teleport_rotated(x, y, z, qx, qy, qz, qw)` move the body of the
//! entity the call runs for at once (a respawn, a portal), with its velocity cleared. They
//! return whether the request was taken; the requests of a call that ends well reach
//! [`Bodies::send`] in call order, and the run applies them before its next physics step.

use atlas_core::Result;
use atlas_ecs::{Entity, World};
use atlas_lang::Value;
use atlas_math::Real;

use crate::calls::Answer;
use crate::physics_calls::{BodyIs, BodyMotion, Cast, Hit};
use crate::run::{Ask, Running};

/// How far the squared length of a rotation may be from 1 (a quaternion a script builds from
/// `sin` and `cos` is within about 1e-15).
const UNIT_SLACK: f64 = 1e-6; // fixed: refuses a quaternion that is not a rotation, takes rounding

/// The largest place, size, velocity, force or impulse a script may give the physics (metres,
/// seconds, newtons): the solver multiplies several of them, and past its number range it
/// freezes the body.
// fixed: the fourth power of 1e50 is far inside f64, that of 1e8 inside f32
pub const MAX_PHYSICS_NUMBER: f64 = if Real::MANTISSA_DIGITS > 24 {
    1e50
} else {
    1e8
};

/// A teleport request of a script call.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Teleport {
    /// The new place, in world coordinates.
    pub position: [f64; 3],
    /// The new rotation as `[x, y, z, w]`, a unit quaternion; `None` keeps the body's own.
    pub rotation: Option<[f64; 4]>,
}

impl Teleport {
    /// The request of `teleport` (three numbers) or `teleport_rotated` (seven), or `None` when a
    /// number is not finite or past [`MAX_PHYSICS_NUMBER`], the rotation is not a unit
    /// quaternion or the count is wrong.
    #[must_use]
    pub fn of(numbers: &[f64]) -> Option<Self> {
        if !numbers.iter().all(|n| n.abs() <= MAX_PHYSICS_NUMBER) {
            return None;
        }
        match *numbers {
            [x, y, z] => Some(Self {
                position: [x, y, z],
                rotation: None,
            }),
            [x, y, z, qx, qy, qz, qw] => {
                let length = qx * qx + qy * qy + qz * qz + qw * qw;
                ((length - 1.0).abs() <= UNIT_SLACK).then_some(Self {
                    position: [x, y, z],
                    rotation: Some([qx, qy, qz, qw]),
                })
            }
            _ => None,
        }
    }
}

/// A request of a script call about its entity's body; vectors are along the world's axes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BodyCall {
    /// `teleport` or `teleport_rotated`.
    Teleport(Teleport),
    /// `set_velocity`, m/s.
    Velocity([f64; 3]),
    /// `set_angular_velocity`, rad/s.
    AngularVelocity([f64; 3]),
    /// `add_impulse`, N s at the centre of mass.
    Impulse([f64; 3]),
    /// `add_force`, N during the next step.
    Force([f64; 3]),
    /// `character_walk` along the character's own right and front, m/s, during the next step.
    Stride([f64; 2]),
    /// `character_walk` along the world's axes, m/s, during the next step.
    Walk([f64; 3]),
    /// `character_jump`, up to this height in metres, not negative.
    Jump(f64),
}

/// The physics bodies of a run, as scripts move and query them.
pub trait Bodies {
    /// What the body of `entity` is now.
    fn kind(&self, entity: Entity) -> BodyIs;
    /// Whether `entity` has a body now.
    fn has(&self, entity: Entity) -> bool {
        self.kind(entity) != BodyIs::None
    }
    /// What the body of `entity`, which has none now, will be after the next step makes it from
    /// its components in `world` ([`BodyIs::None`] when it will have none).
    fn coming(&self, world: &World, entity: Entity) -> BodyIs;
    /// The velocities of the body of `entity` after the newest step (zero without one).
    fn motion(&self, entity: Entity) -> BodyMotion;
    /// Whether the character of `entity` stood on something after the newest step.
    fn grounded(&self, entity: Entity) -> bool {
        let _ = entity;
        false
    }
    /// What `cast` hits first in the world the newest step left, the body of `own` left out.
    ///
    /// # Errors
    /// The run's refusal of a layer name or of a cast the physics cannot make.
    fn cast(&self, own: Option<Entity>, cast: &Cast<'_>) -> Result<Option<Hit>>;
    /// The requests of a call that ended well, in call order, for the entity it ran for.
    fn send(&self, entity: Entity, calls: Vec<BodyCall>);
}

/// `teleport` and `teleport_rotated`: whether the entity has a body and the pose is one.
pub(crate) fn teleport(run: &mut Running<'_>, ask: &Ask<'_>) -> Answer {
    let to = Teleport::of(&ask.numbers()?);
    let body = match (run.sinks.bodies, run.entity) {
        (Some(bodies), Some(entity)) => bodies.has(entity),
        _ => false,
    };
    let taken = to.filter(|_| body).map(BodyCall::Teleport);
    let answer = taken.is_some();
    run.physics.requests.extend(taken);
    Ok(Some(Value::Bool(answer)))
}

#[cfg(test)]
mod tests {
    use super::Teleport;

    #[test]
    fn a_teleport_takes_a_finite_place_and_a_unit_rotation_only() {
        assert_eq!(
            Teleport::of(&[1.0, 2.0, 3.0]),
            Some(Teleport {
                position: [1.0, 2.0, 3.0],
                rotation: None
            })
        );
        let half = std::f64::consts::FRAC_1_SQRT_2;
        assert_eq!(
            Teleport::of(&[0.0, 0.0, 0.0, 0.0, half, 0.0, half]).and_then(|t| t.rotation),
            Some([0.0, half, 0.0, half])
        );
        // The squared length may miss 1 by the slack, not more.
        let near = (1.0_f64 + 1e-6).sqrt();
        assert!(Teleport::of(&[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, near * 0.999_999_9]).is_some());
        assert!(Teleport::of(&[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.001]).is_none());
        assert!(Teleport::of(&[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.999]).is_none());
        assert!(Teleport::of(&[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]).is_none());
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 1e51] {
            assert!(Teleport::of(&[bad, 0.0, 0.0]).is_none(), "{bad}");
            assert!(Teleport::of(&[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, bad]).is_none());
        }
        assert!(Teleport::of(&[0.0, 0.0]).is_none());
        assert!(Teleport::of(&[0.0; 4]).is_none());
    }
}

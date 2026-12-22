//! The physics body calls of a script (L-runtime-42), the same for the `.as` and Lua scripts:
//! `teleport(x, y, z)` and `teleport_rotated(x, y, z, qx, qy, qz, qw)` move the body of the
//! entity the call runs for at once (a respawn, a portal), with its velocity cleared. They
//! return whether the request was taken; the requests of a call that ends well reach
//! [`Bodies::send`] in call order, and the run applies them before its next physics step.

use atlas_core::Result;
use atlas_ecs::{Entity, World};
use atlas_math::Real;

use crate::contacts::Contacts;
use crate::game::GamePause;
use crate::physics_calls::{BodyIs, BodyMotion, Cast, Hit};
use crate::pointer::Pointer;
use crate::system::AnimParams;
use crate::run_settings::RunSettings;
use crate::values::GameValues;

/// The host calls of the body requests (`teleport` takes a place, `teleport_rotated` a place
/// and a unit quaternion).
pub const BODY_CALLS: [&str; 2] = ["teleport", "teleport_rotated"]; // fixed: the body calls of both script languages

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
    /// What `cast` hits first in the world the newest step left, the body of `own` left out.
    ///
    /// # Errors
    /// The run's refusal of a layer name or of a cast the physics cannot make.
    fn cast(&self, own: Option<Entity>, cast: &Cast<'_>) -> Result<Option<Hit>>;
    /// The requests of a call that ended well, in call order, for the entity it ran for.
    fn send(&self, entity: Entity, calls: Vec<BodyCall>);
}

/// Where the requests of a call go that wait until it ends well: those about the entity it runs
/// for (its animation graph, its physics body), the run's mouse pointer and the run's game
/// values. `None` drops them (the call that asked still ends well; a pointer call or a value
/// write then answers `false`, a value read the default).
#[derive(Clone, Copy, Default)]
pub struct EntitySinks<'a> {
    /// The animation parameters (`anim_*`).
    pub anims: Option<&'a dyn AnimParams>,
    /// The physics bodies (`teleport`, `teleport_rotated` and the calls of
    /// [`PHYSICS_CALLS`](crate::PHYSICS_CALLS)).
    pub bodies: Option<&'a dyn Bodies>,
    /// The mouse pointer (`pointer_hold`, `pointer_held`).
    pub pointer: Option<&'a dyn Pointer>,
    /// The game values (`value_set_number`, `value_set_bool`, `value_number`, `value_bool`).
    pub values: Option<&'a dyn GameValues>,
    /// The settings of the person who plays (`setting_set_number`, `setting_set_text`,
    /// `setting_number`, `setting_is`); `None` refuses a change and reads 0 and `false`.
    pub settings: Option<&'a dyn RunSettings>,
    /// The game pause (`pause_game`, `game_paused`, and which entry runs); `None` is a run that
    /// is never paused.
    pub game: Option<&'a dyn GamePause>,
    /// The contacts of the newest physics step (`contact_*`, GS-3b); `None` counts none.
    pub contacts: Option<&'a dyn Contacts>,
    /// The run's spawns (`spawn`, `despawn`, SPN-4); `None` answers `-1` and `false`.
    pub spawns: Option<&'a dyn crate::Spawner>,
    /// The run's log (`log_*`, LOG-6); `None` writes nothing and answers `false`.
    pub log: Option<&'a dyn crate::ScriptLog>,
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

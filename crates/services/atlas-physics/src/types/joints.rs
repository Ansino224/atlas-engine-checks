//! What joins two bodies: the kind of a joint, its motor and its description (split from
//! `types.rs`, PH-12).

use atlas_math::{Quat, Real, Vec3};

use super::{BodyId, JointId};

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
    /// Rotation about `axis` (in the frame of body B; in that of body A at the rest rotation).
    Revolute {
        /// Hinge axis.
        axis: Vec3,
        /// Smallest and largest angle, if limited (less than a full turn apart).
        limits: Option<[Real; 2]>,
        /// The motor, if driven.
        motor: Option<Motor>,
    },
    /// Translation along `axis` (in the frame of body B; in that of body A at the rest rotation).
    Prismatic {
        /// Slide axis.
        axis: Vec3,
        /// Smallest and largest distance, if limited.
        limits: Option<[Real; 2]>,
        /// The motor, if driven.
        motor: Option<Motor>,
    },
    /// Everything while the anchors are at most `length` apart (a rope).
    Distance {
        /// The largest distance between the anchors.
        length: Real,
    },
    /// Everything, pulled and pushed along the line between the anchors towards `length` apart.
    Spring {
        /// The distance at which it rests.
        length: Real,
        /// Pull per metre, per kilogram it moves (1/s2): the same motion at any mass.
        stiffness: Real,
        /// Pull per metre a second, per kilogram it moves (1/s).
        damping: Real,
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
    /// How body B is turned in the frame of body A at rest: the rotation a fixed joint or a
    /// slider keeps, and the zero angle of a hinge.
    pub rotation: Quat,
    /// Degrees of freedom.
    pub kind: JointKind,
    /// The two bodies still touch each other.
    pub contacts: bool,
    /// Solve as a reduced-coordinate (multibody) joint; needs [`Capabilities::multibody`](super::Capabilities::multibody).
    pub multibody: bool,
}

impl JointDesc {
    /// A joint of `kind` at the origins of the two bodies, which rest with equal rotations and
    /// still touch each other.
    #[must_use]
    pub fn new(body_a: BodyId, body_b: BodyId, kind: JointKind) -> Self {
        Self {
            body_a,
            body_b,
            anchor_a: Vec3::ZERO,
            anchor_b: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            kind,
            contacts: true,
            multibody: false,
        }
    }
}

/// What a joint carried during the last step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JointImpulse {
    /// The joint.
    pub joint: JointId,
    /// Size of the impulse between its two bodies (N s): divided by the step it is the force,
    /// its limits and its motor included. Torques are not counted.
    pub impulse: Real,
}

/// A joint that carried more than it holds and was removed
/// ([`break_joints`](crate::break_joints)).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BrokenJoint {
    /// The joint, no longer in the world.
    pub joint: JointId,
    /// Its first body.
    pub body_a: BodyId,
    /// Its second body.
    pub body_b: BodyId,
    /// The force it carried (N).
    pub force: Real,
}

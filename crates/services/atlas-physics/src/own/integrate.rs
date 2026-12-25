//! The motion of the bodies within a step: the state the solver works on, velocities from
//! forces, positions from velocities.

use super::bodies::{Bodies, Drive};
use super::grid;
use super::inner::{Mat3, Quat, Real, Vec3};
use crate::BodyKind;

/// What the solver knows of a body: how fast it is and how far it has gone in this step. Far
/// from the origin the distance gone keeps the digits a position would lose.
#[derive(Clone, Copy, Debug)]
pub(super) struct Motion {
    pub(super) linear: Vec3,
    pub(super) angular: Vec3,
    pub(super) moved: Vec3,
    pub(super) turned: Quat,
}

/// How a body answers an impulse: not at all when it is not dynamic. The inverse inertia is in
/// world axes, as the body is turned when the step starts.
#[derive(Clone, Copy, Debug)]
pub(super) struct Weight {
    pub(super) inverse_mass: Real,
    pub(super) inverse_inertia: Mat3,
}

const HELD: Weight = Weight {
    inverse_mass: 0.0,
    inverse_inertia: Mat3::ZERO,
}; // fixed: a body no impulse moves

/// The bodies of a step: the dynamic ones, the kinematic ones, and one that stands for every
/// static body.
#[derive(Default)]
pub(super) struct Movers {
    pub(super) motion: Vec<Motion>,
    pub(super) weight: Vec<Weight>,
    dynamic: usize,
}

/// The rotation `turn` followed by `angular` for `h` seconds.
fn turn(turn: Quat, angular: Vec3, h: Real) -> Quat {
    let half = 0.5 * h * angular;
    let change = Quat::from_xyzw(half.x, half.y, half.z, 0.0) * turn;
    (turn + change).normalize()
}

/// The inverse inertia of a body in world axes.
pub(super) fn world_inertia(rotation: Quat, inverse: Mat3) -> Mat3 {
    let axes = Mat3::from_quat(rotation);
    axes * inverse * axes.transpose()
}

impl Movers {
    /// Takes the bodies as they are at the start of a step.
    pub(super) fn load(&mut self, bodies: &Bodies) {
        self.motion.clear();
        self.weight.clear();
        let still = |linear, angular| Motion {
            linear,
            angular,
            moved: Vec3::ZERO,
            turned: Quat::IDENTITY,
        };
        let dynamic = &bodies.dynamic;
        self.dynamic = dynamic.linear.len();
        let common = &dynamic.common;
        for (index, (linear, angular)) in dynamic.linear.iter().zip(&dynamic.angular).enumerate() {
            self.motion.push(still(*linear, *angular));
            let inverse = dynamic.inverse_inertia[index];
            self.weight.push(Weight {
                inverse_mass: common.mass[index].recip(),
                inverse_inertia: world_inertia(common.rotation[index], inverse),
            });
        }
        let kinematic = &bodies.kinematic;
        for (linear, angular) in kinematic.linear.iter().zip(&kinematic.angular) {
            self.motion.push(still(*linear, *angular));
            self.weight.push(HELD);
        }
        self.motion.push(still(Vec3::ZERO, Vec3::ZERO));
        self.weight.push(HELD);
    }

    /// Where the body of a slot in use is among the movers.
    pub(super) fn index(&self, bodies: &Bodies, slot: u32) -> usize {
        match bodies.at(slot) {
            Some(place) if place.kind == BodyKind::Dynamic => place.index,
            Some(place) if place.kind == BodyKind::Kinematic => self.dynamic + place.index,
            _ => self.motion.len() - 1,
        }
    }

    /// Velocities after `h` seconds of gravity, forces and damping.
    pub(super) fn push(&mut self, gravity: Vec3, drive: &[Drive], force: &[Vec3], h: Real) {
        let bodies = self.motion.iter_mut().zip(&self.weight);
        for ((motion, weight), (drive, force)) in bodies.zip(drive.iter().zip(force)) {
            let pull = drive.gravity_scale * gravity + weight.inverse_mass * *force;
            motion.linear = (motion.linear + h * pull) / (1.0 + h * drive.linear_damping);
            motion.angular /= 1.0 + h * drive.angular_damping;
        }
    }

    /// Positions after `h` seconds at the velocities of now.
    pub(super) fn advance(&mut self, h: Real) {
        for motion in &mut self.motion {
            motion.moved += h * motion.linear;
            motion.turned = turn(motion.turned, motion.angular, h);
        }
    }

    /// Gives the dynamic bodies back as the step leaves them.
    pub(super) fn store(&self, bodies: &mut Bodies) {
        let dynamic = &mut bodies.dynamic;
        for (index, motion) in self.motion[..self.dynamic].iter().enumerate() {
            dynamic.linear[index] = motion.linear;
            dynamic.angular[index] = motion.angular;
            let (position, rest) = (&mut dynamic.common.position, &mut dynamic.rest);
            grid::advance(&mut position[index], &mut rest[index], motion.moved);
            let rotation = &mut dynamic.common.rotation[index];
            *rotation = (motion.turned * *rotation).normalize();
        }
    }
}

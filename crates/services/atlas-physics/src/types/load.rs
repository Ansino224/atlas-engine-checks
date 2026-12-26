//! What acts on a body during the next step besides the gravity of the world: fields, wind,
//! water, thrusters. Whoever knows them asks them outside and gives the backend the sums.

use atlas_core::{err, Result};
#[cfg(any(feature = "own", feature = "rapier", feature = "rapier-f32"))]
use atlas_math::Mat3;
use atlas_math::{Real, Vec3};

use super::finite;
use crate::errors::INVALID_VALUE;

/// What acts on a body during the next step ([`crate::PhysicsBackend::add_loads`]). The default
/// does nothing.
///
/// A drag pulls a body to the speed of what is around it, by the difference of the two speeds
/// times the drag. It is solved with the step, so however large it is, the body reaches that
/// speed and does not pass it. It comes on top of the damping of the body.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct BodyLoad {
    /// Of a field, the same for every mass (m/s²). [`crate::BodyDesc::gravity_scale`] does not
    /// change it.
    pub acceleration: Vec3,
    /// At the centre of mass (N).
    pub force: Vec3,
    /// About the centre of mass, in world axes (N m).
    pub torque: Vec3,
    /// How strongly the medium holds the body (N s/m), 0 or more.
    pub drag: Real,
    /// The velocity of the medium where the body is (m/s).
    pub medium_velocity: Vec3,
    /// How strongly the medium holds the turning of the body (N m s), 0 or more.
    pub angular_drag: Real,
    /// How fast the medium turns where the body is (rad/s).
    pub medium_spin: Vec3,
}

impl BodyLoad {
    /// This load with another [`acceleration`](Self::acceleration).
    #[must_use]
    pub const fn with_acceleration(mut self, acceleration: Vec3) -> Self {
        self.acceleration = acceleration;
        self
    }

    /// This load with another [`force`](Self::force).
    #[must_use]
    pub const fn with_force(mut self, force: Vec3) -> Self {
        self.force = force;
        self
    }

    /// This load with another [`torque`](Self::torque).
    #[must_use]
    pub const fn with_torque(mut self, torque: Vec3) -> Self {
        self.torque = torque;
        self
    }

    /// This load with another [`drag`](Self::drag) in a medium of this velocity.
    #[must_use]
    pub const fn with_drag(mut self, drag: Real, medium_velocity: Vec3) -> Self {
        self.drag = drag;
        self.medium_velocity = medium_velocity;
        self
    }

    /// This load with another [`angular_drag`](Self::angular_drag) in a medium that turns so.
    #[must_use]
    pub const fn with_angular_drag(mut self, angular_drag: Real, medium_spin: Vec3) -> Self {
        self.angular_drag = angular_drag;
        self.medium_spin = medium_spin;
        self
    }

    /// Checks every value is finite and no drag is negative.
    ///
    /// # Errors
    /// `ATL-PHYS-0002` naming the bad value.
    pub fn validate(&self) -> Result<()> {
        finite("load acceleration", self.acceleration)?;
        finite("load force", self.force)?;
        finite("load torque", self.torque)?;
        finite("medium velocity", self.medium_velocity)?;
        finite("medium spin", self.medium_spin)?;
        for (what, drag) in [("drag", self.drag), ("angular drag", self.angular_drag)] {
            if !drag.is_finite() || drag < 0.0 {
                return Err(err!(INVALID_VALUE, what = what));
            }
        }
        Ok(())
    }
}

/// The loads of one body, added in the order they came. Of each drag it keeps the sum and the
/// sum times the speed of the medium, so any number of media add up.
#[cfg(any(feature = "own", feature = "rapier", feature = "rapier-f32"))]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct LoadSum {
    pub(crate) acceleration: Vec3,
    pub(crate) force: Vec3,
    pub(crate) torque: Vec3,
    pub(crate) drag: Real,
    pub(crate) drag_push: Vec3,
    pub(crate) angular_drag: Real,
    pub(crate) angular_push: Vec3,
}

#[cfg(any(feature = "own", feature = "rapier", feature = "rapier-f32"))]
impl LoadSum {
    pub(crate) fn add(&mut self, load: &BodyLoad) {
        self.acceleration += load.acceleration;
        self.force += load.force;
        self.torque += load.torque;
        self.drag += load.drag;
        self.drag_push += load.drag * load.medium_velocity;
        self.angular_drag += load.angular_drag;
        self.angular_push += load.angular_drag * load.medium_spin;
    }
}

/// What a drag on the turning leaves of a spin: the inverse of one plus `rate` times the inverse
/// inertia. The matrix is made small first, or its determinant would overflow under a great drag.
#[cfg(any(feature = "own", feature = "rapier", feature = "rapier-f32"))]
pub(crate) fn turning_left(rate: Real, inverse_inertia: Mat3) -> Mat3 {
    if rate == 0.0 {
        return Mat3::IDENTITY;
    }
    let held = rate * inverse_inertia;
    let small = (1.0 + held.x_axis.x + held.y_axis.y + held.z_axis.z).recip();
    (small * (Mat3::IDENTITY + held)).inverse() * small
}

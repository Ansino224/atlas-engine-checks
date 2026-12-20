//! The lens (the projection) and the camera state the renderer reads.

use atlas_core::{err, Result};
use atlas_math::{Mat4, Quat, Real, Vec3};

use crate::errors::BAD_LENS;

/// The projection of a camera.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lens {
    /// Perspective: things get smaller with distance.
    Perspective {
        /// Vertical field of view, in radians (above 0, below pi).
        fov_y: Real,
        /// Near plane distance (above 0).
        near: Real,
        /// Far plane distance (above `near`).
        far: Real,
    },
    /// Orthographic: no foreshortening (2D, top-down, maps).
    Orthographic {
        /// Height of the view, in world units (above 0).
        height: Real,
        /// Near plane distance (0 or more).
        near: Real,
        /// Far plane distance (above `near`).
        far: Real,
    },
}

impl Default for Lens {
    /// A perspective lens of 60 degrees, from 0.1 to 1000 units (the runtime's default view).
    fn default() -> Self {
        Self::Perspective {
            fov_y: std::f64::consts::FRAC_PI_3 as Real,
            near: 0.1,
            far: 1_000.0,
        }
    }
}

fn lerp(a: Real, b: Real, t: Real) -> Real {
    a + (b - a) * t
}

impl Lens {
    /// Checks the lens.
    ///
    /// # Errors
    /// `ATL-CAMERA-0001` naming what is wrong: a field of view outside `(0, pi)`, an
    /// orthographic height of 0 or less, a near plane below its minimum, a far plane not beyond
    /// the near one, or a value that is not a number.
    pub fn validate(&self) -> Result<()> {
        let bad = |reason: &str| Err(err!(BAD_LENS, reason = reason));
        let (near, far, near_ok) = match *self {
            Self::Perspective { fov_y, near, far } => {
                if !(fov_y > 0.0 && fov_y < std::f64::consts::PI as Real) {
                    return bad("the field of view must be above 0 and below pi radians");
                }
                (near, far, near > 0.0)
            }
            Self::Orthographic { height, near, far } => {
                if !(height > 0.0 && height.is_finite()) {
                    return bad("the orthographic height must be above 0");
                }
                (near, far, near >= 0.0)
            }
        };
        if !near_ok {
            return bad("the near plane is too close");
        }
        if !(far > near && far.is_finite()) {
            return bad("the far plane must be beyond the near plane");
        }
        Ok(())
    }

    /// The lens a fraction `t` of the way to `other`: two lenses of one kind blend each value,
    /// two of different kinds switch to `other` from the middle on.
    #[must_use]
    pub fn blend(&self, other: &Self, t: Real) -> Self {
        match (*self, *other) {
            (
                Self::Perspective { fov_y, near, far },
                Self::Perspective {
                    fov_y: f2,
                    near: n2,
                    far: r2,
                },
            ) => Self::Perspective {
                fov_y: lerp(fov_y, f2, t),
                near: lerp(near, n2, t),
                far: lerp(far, r2, t),
            },
            (
                Self::Orthographic { height, near, far },
                Self::Orthographic {
                    height: h2,
                    near: n2,
                    far: r2,
                },
            ) => Self::Orthographic {
                height: lerp(height, h2, t),
                near: lerp(near, n2, t),
                far: lerp(far, r2, t),
            },
            _ if t < 0.5 => *self,
            _ => *other,
        }
    }
}

/// What a camera is at one tick: where it is, where it looks (camera to world; it looks along
/// its local `-Z`) and its lens. It is the only thing the renderer reads from a camera.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraState {
    /// World position.
    pub position: Vec3,
    /// Orientation, camera to world.
    pub rotation: Quat,
    /// The projection.
    pub lens: Lens,
}

impl CameraState {
    /// A camera at `position` looking at `target`, `up` as the vertical hint. A target at the
    /// position looks along `-Z`; an `up` along the view direction is replaced by a
    /// perpendicular axis, so the rotation is always a unit quaternion.
    #[must_use]
    pub fn looking_at(position: Vec3, target: Vec3, up: Vec3, lens: Lens) -> Self {
        let direction = (target - position).try_normalize().unwrap_or(Vec3::NEG_Z);
        let up = if direction.cross(up).length_squared() < 1e-12 {
            direction.any_orthonormal_vector()
        } else {
            up
        };
        let view = Mat4::look_to_rh(Vec3::ZERO, direction, up);
        Self {
            position,
            rotation: Quat::from_mat4(&view.inverse()).normalize(),
            lens,
        }
    }

    /// The direction the camera looks along.
    #[must_use]
    pub fn forward(&self) -> Vec3 {
        self.rotation * Vec3::NEG_Z
    }

    /// The state a fraction `t` (`0..=1`) of the way to `other`: position linearly, rotation
    /// along the short way (normalised linear blend, no trigonometry), lens by
    /// [`Lens::blend`]. `t` of 0 is `self` and 1 is `other`, exactly.
    #[must_use]
    pub fn blend(&self, other: &Self, t: Real) -> Self {
        if t <= 0.0 {
            return *self;
        }
        if t >= 1.0 {
            return *other;
        }
        let target = if self.rotation.dot(other.rotation) < 0.0 {
            -other.rotation
        } else {
            other.rotation
        };
        Self {
            position: self.position.lerp(other.position, t),
            rotation: (self.rotation * (1.0 - t) + target * t).normalize(),
            lens: self.lens.blend(&other.lens, t),
        }
    }
}

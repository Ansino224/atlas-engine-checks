//! Camera and light. Positions are `f64`; only camera-relative values ever reach the GPU.

use atlas_math::{Mat4, Quat, Real, ToGpu, Vec3};

/// The least depth of a parallel projection's box, metres.
const MIN_ORTHO_DEPTH: Real = 1e-3; // fixed: the matrix divides by it

/// Camera looking along its local `-Z` axis: a perspective lens, or a parallel projection with
/// [`Camera::ortho_height`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    /// World position.
    pub position: Vec3,
    /// Orientation (camera to world).
    pub rotation: Quat,
    /// Vertical field of view in radians (of the perspective lens).
    pub fov_y: Real,
    /// Near plane distance.
    pub near: Real,
    /// The view distance: how far the grid reaches (and distance-based effects, later). The
    /// projection itself has no far plane: depth is reversed (near is 1, infinity is 0) with an
    /// infinite far plane, ADR 0038 D3.
    pub far: Real,
    /// `Some`: a parallel (orthographic) projection of this many metres from the bottom to the top
    /// of the picture, between the near plane (which may lie behind the camera, below 0) and the
    /// far plane; distance fog is off, because a parallel view has no eye to measure from.
    pub ortho_height: Option<Real>,
}

impl Camera {
    /// Camera at `position` looking at `target`, with `up` as the vertical hint.
    ///
    /// Degenerate input is repaired instead of producing NaNs: a target equal to the position
    /// looks along `-Z`, and an `up` parallel to the view direction is replaced by a
    /// perpendicular axis.
    #[must_use]
    pub fn looking_at(position: Vec3, target: Vec3, up: Vec3) -> Self {
        let direction = (target - position).try_normalize().unwrap_or(Vec3::NEG_Z);
        let up = if direction.cross(up).length_squared() < 1e-12 {
            direction.any_orthonormal_vector()
        } else {
            up
        };
        let view = Mat4::look_to_rh(Vec3::ZERO, direction, up);
        Self {
            position,
            rotation: Quat::from_mat4(&view.inverse()),
            fov_y: Real::to_radians(60.0),
            near: 0.1,
            far: 1_000.0,
            ortho_height: None,
        }
    }

    /// The reversed projection times the rotation-only view matrix, in `f64`. Perspective: an
    /// infinite one, depth is `near / distance`, 1 at the near plane and towards 0 at infinity,
    /// so a float depth buffer keeps its precision far away (LG-0). Orthographic: depth falls
    /// linearly from 1 at the near plane to 0 at the far plane.
    fn matrix(&self, aspect: Real) -> Mat4 {
        let projection = match self.ortho_height {
            Some(height) => {
                let (y, far) = (0.5 * height, self.ortho_far());
                // Near and far swapped: reversed.
                Mat4::orthographic_rh(-y * aspect, y * aspect, -y, y, far, self.near)
            }
            None => Mat4::perspective_infinite_reverse_rh(self.fov_y, aspect, self.near),
        };
        projection * Mat4::from_quat(self.rotation.inverse())
    }

    /// The far plane of the parallel projection: past the near plane whatever the fields say.
    pub(crate) fn ortho_far(&self) -> Real {
        self.far.max(self.near + MIN_ORTHO_DEPTH)
    }

    /// [`Camera::matrix`] in `f32` for the GPU. World-space points must be passed relative to
    /// the camera position.
    #[must_use]
    pub(crate) fn view_projection(&self, aspect: Real) -> [f32; 16] {
        self.matrix(aspect).to_gpu().to_cols_array()
    }

    /// The inverse of [`Camera::view_projection`], inverted in `f64`: from clip space to
    /// camera-relative world directions (the sky's view rays).
    #[must_use]
    pub(crate) fn inverse_view_projection(&self, aspect: Real) -> [f32; 16] {
        self.matrix(aspect).inverse().to_gpu().to_cols_array()
    }
}

/// One directional light plus a constant ambient term.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    /// Direction the light travels (need not be normalised).
    pub direction: Vec3,
    /// Fraction of the surface colour that is always visible, `0..=1`.
    pub ambient: f32,
}

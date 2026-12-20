//! The CPU frustum test of a frame (audit 2026-11-28, O13): an item whose bounding sphere is
//! wholly outside the camera's view is not uploaded or drawn. The test is conservative: the
//! sphere bounds every vertex of the mesh under any affine matrix (its radius is scaled by an
//! upper bound of the largest stretch of the linear part, see [`item_sphere`]), it is grown by a
//! small margin for the rounding of camera-relative values to `f32`, and anything that is not a
//! finite number is kept. A perspective view has no far plane (the projection is infinite, ADR
//! 0038 D3), so only the near plane and the four sides cull; a parallel view has one.

use atlas_math::{Mat4, Quat, Real, Vec3};

use crate::instances::MeshInfo;
use crate::Camera;

/// How much a bounding sphere is grown, relative to its radius plus its distance from the
/// camera: more than the `f32` rounding of the camera-relative matrix the GPU draws with.
const MARGIN: Real = 1e-4; // fixed: about a thousand times the f32 epsilon

/// The camera's view volume: its near plane and its four side planes, in its own frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Frustum {
    /// World directions to the camera's frame (looking down `-Z`).
    to_view: Quat,
    near: Real,
    /// The far plane of a parallel view; a perspective one has none.
    far: Option<Real>,
    /// The half width and half height of the view at the camera (0 for a perspective view).
    half_x: Real,
    half_y: Real,
    /// The half width and half height of the view per metre of depth (0 for a parallel view).
    tan_x: Real,
    tan_y: Real,
    /// The lengths of the side planes' unnormalised normals.
    norm_x: Real,
    norm_y: Real,
}

impl Frustum {
    /// The view of `camera` on a target of `aspect` (width over height); `None` when the values
    /// cannot make a view (a field of view outside `0..pi`, an aspect that is not above zero, a
    /// rotation that is not a unit quaternion), and then nothing is culled.
    pub(crate) fn new(camera: &Camera, aspect: Real) -> Option<Self> {
        let size = match camera.ortho_height {
            Some(height) => 0.5 * height,
            None => (camera.fov_y * 0.5).tan(),
        };
        let usable = size.is_finite()
            && size > 0.0
            && aspect.is_finite()
            && aspect > 0.0
            && camera.rotation.is_normalized();
        if !usable {
            return None;
        }
        let parallel = camera.ortho_height.is_some();
        let (tan_x, tan_y) = if parallel {
            (0.0, 0.0)
        } else {
            (size * aspect, size)
        };
        let (half_x, half_y) = if parallel {
            (size * aspect, size)
        } else {
            (0.0, 0.0)
        };
        Some(Self {
            to_view: camera.rotation.inverse(),
            near: if parallel {
                camera.near
            } else {
                camera.near.max(0.0)
            },
            far: parallel.then(|| camera.ortho_far()),
            half_x,
            half_y,
            tan_x,
            tan_y,
            norm_x: (1.0 + tan_x * tan_x).sqrt(),
            norm_y: (1.0 + tan_y * tan_y).sqrt(),
        })
    }

    /// Whether the sphere at the camera-relative `centre` with `radius` may be seen: `false`
    /// only when it is wholly behind the near plane, beyond one side or past the far plane of a
    /// parallel view.
    pub(crate) fn sees(&self, centre: Vec3, radius: Real) -> bool {
        let v = self.to_view * centre;
        let depth = -v.z;
        let r = radius + MARGIN * (radius + v.abs().max_element());
        let (rx, ry) = (r * self.norm_x, r * self.norm_y);
        let (x, y) = (
            self.half_x + depth * self.tan_x,
            self.half_y + depth * self.tan_y,
        );
        let outside = self.near - depth > r
            || self.far.is_some_and(|far| depth - far > r)
            || v.x - x > rx
            || -v.x - x > rx
            || v.y - y > ry
            || -v.y - y > ry;
        !outside
    }
}

/// The camera-relative bounding sphere of a mesh drawn under the camera-relative `matrix`: its
/// centre transformed, its radius scaled by the largest stretch of the linear part. The stretch
/// is bounded from above by Gershgorin's theorem on the Gram matrix of the columns (the largest
/// eigenvalue of `M^T M` is at most its largest absolute row sum): exact for rotations, uniform
/// and axis scales, and still an upper bound under shear.
pub(crate) fn item_sphere(matrix: &Mat4, info: &MeshInfo) -> (Vec3, Real) {
    let columns = [
        matrix.x_axis.truncate(),
        matrix.y_axis.truncate(),
        matrix.z_axis.truncate(),
    ];
    let row = |i: usize| -> Real { columns.iter().map(|c| columns[i].dot(*c).abs()).sum() };
    let stretch = row(0).max(row(1)).max(row(2)).sqrt();
    (matrix.transform_point3(info.centre), info.radius * stretch)
}

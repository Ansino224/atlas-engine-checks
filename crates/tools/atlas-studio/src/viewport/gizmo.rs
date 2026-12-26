//! The transform gizmo as pure data: where its handles are, how big they are on screen, which one
//! is under a point, and how a drag of the pointer turns into a move, a rotation or a scale. The
//! handles stand in a [`Frame`]: world axes in global space, the entity's own axes in local space
//! (and always for the scale tool). No GPU and no panel state; the viewport panel feeds it the
//! camera and the pointer. The triangles it is drawn with are in `gizmo_solid.rs`.

#![expect(clippy::many_single_char_names, reason = "projection and screen maths")]

use atlas_math::{Quat, Vec3};

use super::camera::ViewportCamera;
pub use super::gizmo_solid::solids;

/// The length of a handle as a share of the view's height, so it keeps its size on screen at any
/// distance and resolution.
pub const SIZE_FRACTION: f64 = 0.18; // fixed: about a fifth of the view, large enough to grab
/// How close (logical pixels) the pointer must be to a line handle to take it.
pub const PICK_PX: f64 = 8.0; // fixed: a comfortable target for a thin handle
/// The width of an axis shaft, pixels.
pub const SHAFT_PX: f64 = 3.0; // fixed: solid, not a hairline
/// The side of the centre square, pixels.
pub const CENTER_PX: f64 = 12.0; // fixed: larger than the cube, it is the free handle
/// Degrees of rotation for one pixel dragged along a ring.
pub const ROTATE_DEG_PER_PX: f64 = 0.5; // fixed: fine control, a quarter turn in 180 px
/// The angle to the view (degrees) below which an axis handle is gone and not pickable.
const FADE_OUT_DEG: f64 = 5.0; // fixed: the axis is nearly a point on screen
/// The angle to the view (degrees) above which an axis handle is fully drawn.
const FADE_IN_DEG: f64 = 15.0; // fixed: foreshortened but still clear
/// The default step of a snapped move, metres (the person may change it, see `snap`).
pub const SNAP_MOVE: f64 = 0.5; // fixed: half a metre
/// The default step of a snapped rotation, radians (15 degrees).
pub const SNAP_ROTATE: f64 = std::f64::consts::PI / 12.0; // fixed: the usual angle step
/// The default step of a snapped scale factor.
pub const SNAP_SCALE: f64 = 0.1; // fixed: a tenth
/// The smallest factor a scale drag reaches (never zero or negative).
const MIN_FACTOR: f64 = 0.01; // fixed: keeps the scale invertible
/// Straight pieces a rotation ring is drawn with.
pub(super) const RING_SEGMENTS: usize = 48; // fixed: round at editor sizes
/// The share of the handle length the rotation ring has as radius.
pub(super) const RING_RADIUS: f64 = 0.8; // fixed: inside the move handle's reach
/// The share of the ring radius the outer view ring has as radius.
pub(super) const VIEW_RING: f64 = 1.2; // fixed: just outside the three rings
/// The share of the handle length the arrow head takes.
pub(super) const TIP: f64 = 0.12; // fixed: a small head
/// Where a plane square starts and ends along its two axes, as shares of the handle length.
pub(super) const PLANE: (f64, f64) = (0.2, 0.45); // fixed: off the shafts, inside the rings
/// Axes closer than this to the view direction cannot be dragged along.
const PARALLEL: f64 = 1.0e-4; // fixed: below it the drag has no stable meaning

/// What the gizmo does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    /// Select only: no handles (`Q`, studio-ux-v2 TT-6).
    Select,
    /// Translate along an axis.
    #[default]
    Move,
    /// Rotate about an axis.
    Rotate,
    /// Scale along an axis.
    Scale,
}

/// A world axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    /// World x.
    X,
    /// World y.
    Y,
    /// World z.
    Z,
}

impl Axis {
    /// The three axes.
    pub const ALL: [Self; 3] = [Self::X, Self::Y, Self::Z];

    /// The unit vector.
    #[must_use]
    pub fn dir(self) -> Vec3 {
        match self {
            Self::X => Vec3::X,
            Self::Y => Vec3::Y,
            Self::Z => Vec3::Z,
        }
    }

    /// 0, 1 or 2.
    #[must_use]
    pub fn index(self) -> usize {
        match self {
            Self::X => 0,
            Self::Y => 1,
            Self::Z => 2,
        }
    }
}

/// One part of the gizmo that can be hovered and dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    /// An axis arrow, a scale cube or a rotation ring.
    Axis(Axis),
    /// The square in the plane across this axis (move and scale two axes at once).
    Plane(Axis),
    /// The square at the pivot (move in the view plane, scale all axes).
    Center,
    /// The outer ring about the view direction (rotate only).
    View,
}

/// Which axes the move and rotate handles follow (`T` toggles; the scale handles always follow
/// the entity).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Space {
    /// The world axes.
    #[default]
    Global,
    /// The axes of the last selected entity, turned with it.
    Local,
}

impl Space {
    /// The other space.
    #[must_use]
    pub fn other(self) -> Self {
        match self {
            Self::Global => Self::Local,
            Self::Local => Self::Global,
        }
    }
}

/// Where the gizmo of a selection stands and what a group turns and scales about.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PivotMode {
    /// The origin of the last selected entity.
    #[default]
    Pivot,
    /// The centre of the selection's world bounds.
    Center,
}

impl PivotMode {
    /// The other mode.
    #[must_use]
    pub fn other(self) -> Self {
        match self {
            Self::Pivot => Self::Center,
            Self::Center => Self::Pivot,
        }
    }
}

/// Where the gizmo stands and how it is turned: its handles lie along the axes of `orient`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    /// The pivot, world space.
    pub at: Vec3,
    /// The turn of the handles (identity: the world axes).
    pub orient: Quat,
    /// The person's gizmo size as a factor of the handle length (1 is [`SIZE_FRACTION`]).
    pub scale: f64,
}

impl From<Vec3> for Frame {
    /// A frame on the world axes at the default size.
    fn from(at: Vec3) -> Self {
        Self {
            at,
            orient: Quat::IDENTITY,
            scale: 1.0,
        }
    }
}

impl Frame {
    /// The world direction of `axis` of this frame.
    #[must_use]
    pub fn dir(&self, axis: Axis) -> Vec3 {
        self.orient * axis.dir()
    }

    /// The two unit vectors spanning the plane across `axis` (their cross product is the axis).
    #[must_use]
    pub fn plane(&self, axis: Axis) -> (Vec3, Vec3) {
        let (a, b) = plane(axis);
        (self.orient * a, self.orient * b)
    }
}

/// What the viewport keeps of the gizmo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GizmoState {
    /// The tool shown.
    pub tool: Tool,
    /// The handle under the pointer.
    pub hover: Option<Handle>,
    /// The handle being dragged.
    pub active: Option<Handle>,
    /// Where the gizmo stands (the last selected entity's origin, or the centre of the
    /// selection); none draws nothing.
    pub pivot: Option<Vec3>,
    /// The turn of the handles: identity in global space, the last selected entity's world
    /// rotation in local space and for the scale tool.
    pub orient: Quat,
    /// Global or local axes.
    pub space: Space,
    /// Pivot or centre.
    pub pivot_mode: PivotMode,
    /// It moves the pivot of a group alone (*Edit Pivot*).
    pub pivot_only: bool,
    /// The person's gizmo size as a factor (`studio.gizmo.size` over 100).
    pub scale: f64,
}

impl Default for GizmoState {
    fn default() -> Self {
        Self {
            tool: Tool::default(),
            hover: None,
            active: None,
            pivot: None,
            orient: Quat::IDENTITY,
            space: Space::default(),
            pivot_mode: PivotMode::default(),
            pivot_only: false,
            scale: 1.0,
        }
    }
}

impl GizmoState {
    /// The frame the handles stand in; none with no pivot.
    #[must_use]
    pub fn frame(&self) -> Option<Frame> {
        self.pivot.map(|at| Frame {
            at,
            orient: self.orient,
            scale: self.scale,
        })
    }

    /// Whether the handles follow the entity: in local space, and always for the scale tool
    /// (a scale is on the entity's own axes).
    #[must_use]
    pub fn follows_entity(&self) -> bool {
        self.space == Space::Local || self.tool == Tool::Scale
    }
}

/// One solid triangle of a handle, world space, linear colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GizmoTri {
    /// The handle it belongs to.
    pub handle: Handle,
    /// First corner.
    pub a: Vec3,
    /// Second corner.
    pub b: Vec3,
    /// Third corner.
    pub c: Vec3,
    /// Linear RGBA.
    pub color: [f32; 4],
}

/// Where a world point appears in a view of `w` by `h` logical pixels (origin top left); none
/// behind the eye of a perspective view.
#[must_use]
pub fn project(camera: &ViewportCamera, p: Vec3, w: f64, h: f64) -> Option<[f64; 2]> {
    let (right, up, forward) = camera.axes();
    let v = p - camera.eye();
    let z = v.dot(forward);
    if (z <= 0.0 && !camera.is_parallel()) || w <= 0.0 || h <= 0.0 {
        return None;
    }
    let half = camera.half_height(z);
    let nx = v.dot(right) / (half * w / h);
    let ny = v.dot(up) / half;
    Some([(nx + 1.0) * 0.5 * w, (1.0 - ny) * 0.5 * h])
}

/// The world length of a handle of `frame`: a fixed share of the view's height wherever it
/// stands, times the frame's size factor.
#[must_use]
pub fn handle_size(camera: &ViewportCamera, frame: impl Into<Frame>) -> f64 {
    let frame = frame.into();
    let (_, _, forward) = camera.axes();
    let depth = (frame.at - camera.eye()).dot(forward).max(camera.clip().0);
    SIZE_FRACTION * frame.scale * 2.0 * camera.half_height(depth)
}

/// The world length of one pixel of the gizmo of `frame` (scaled with it), in a view `view_h`
/// pixels high.
pub(super) fn pixel_world(camera: &ViewportCamera, frame: Frame, view_h: f64) -> f64 {
    handle_size(camera, frame) / (SIZE_FRACTION * view_h.max(1.0))
}

/// The two unit vectors spanning the plane a rotation ring about the world `axis` lies in (their
/// cross product is the axis).
fn plane(axis: Axis) -> (Vec3, Vec3) {
    match axis {
        Axis::X => (Vec3::Y, Vec3::Z),
        Axis::Y => (Vec3::Z, Vec3::X),
        Axis::Z => (Vec3::X, Vec3::Y),
    }
}

/// The point of the ring about `axis` of `frame` at `angle` radians (counter-clockwise about the
/// axis).
pub(super) fn ring_point(frame: &Frame, radius: f64, axis: Axis, angle: f64) -> Vec3 {
    let (a, b) = frame.plane(axis);
    let (s, c) = angle.sin_cos();
    frame.at + (a * c + b * s) * radius
}

/// The straight pieces of the skeleton of the handle of `axis`: a shaft and head for the move
/// tool, a ring for the rotate tool, a shaft with a cube for the scale tool.
#[must_use]
pub fn segments(tool: Tool, pivot: impl Into<Frame>, size: f64, axis: Axis) -> Vec<(Vec3, Vec3)> {
    let frame = pivot.into();
    let (pivot, dir) = (frame.at, frame.dir(axis));
    let tip = pivot + dir * size;
    let mut out = Vec::new();
    match tool {
        Tool::Select => {}
        Tool::Move => {
            out.push((pivot, tip));
            let (a, b) = frame.plane(axis);
            let base = tip - dir * (size * TIP * 2.0);
            for side in [a, b, -a, -b] {
                out.push((tip, base + side * (size * TIP)));
            }
        }
        Tool::Rotate => {
            let radius = size * RING_RADIUS;
            let point = |i: usize| {
                let angle = std::f64::consts::TAU * i as f64 / RING_SEGMENTS as f64;
                ring_point(&frame, radius, axis, angle)
            };
            for i in 0..RING_SEGMENTS {
                out.push((point(i), point(i + 1)));
            }
        }
        Tool::Scale => {
            let half = size * TIP;
            out.push((pivot, tip - dir * half));
            out.push((tip - dir * half, tip + dir * half));
        }
    }
    out
}

/// How much of an axis handle is drawn, `0..=1`: all of it from 15 degrees between the axis and
/// the view direction, none below 5, and a straight fade between.
#[must_use]
pub fn axis_visibility(camera: &ViewportCamera, pivot: impl Into<Frame>, axis: Axis) -> f32 {
    let frame = pivot.into();
    let view = -camera.toward_eye(frame.at);
    let angle = frame.dir(axis).dot(view).abs().min(1.0).acos().to_degrees();
    ((angle - FADE_OUT_DEG) / (FADE_IN_DEG - FADE_OUT_DEG)).clamp(0.0, 1.0) as f32
}

fn distance_to_segment(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let ab = [b[0] - a[0], b[1] - a[1]];
    let ap = [p[0] - a[0], p[1] - a[1]];
    let len2 = ab[0] * ab[0] + ab[1] * ab[1];
    let t = if len2 > 0.0 {
        ((ap[0] * ab[0] + ap[1] * ab[1]) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let d = [ap[0] - ab[0] * t, ap[1] - ab[1] * t];
    (d[0] * d[0] + d[1] * d[1]).sqrt()
}

/// The smallest area (square pixels) a plane square must show to be picked: edge-on it is a line
/// and takes nothing.
const MIN_PLANE_AREA: f64 = 16.0; // fixed: a few pixels across

/// Whether `p` is inside the convex quadrilateral `q` (either winding) with some area.
fn inside(p: [f64; 2], q: &[[f64; 2]; 4]) -> bool {
    let area = (0..4)
        .map(|i| q[i][0] * q[(i + 1) % 4][1] - q[(i + 1) % 4][0] * q[i][1])
        .sum::<f64>()
        .abs()
        / 2.0;
    if area < MIN_PLANE_AREA {
        return false;
    }
    let side = |i: usize| {
        let (a, b) = (q[i], q[(i + 1) % 4]);
        (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
    };
    let signs: Vec<f64> = (0..4).map(side).collect();
    signs.iter().all(|s| *s >= 0.0) || signs.iter().all(|s| *s <= 0.0)
}

/// The distance in pixels from `at` to the closed ring through `points`.
fn ring_distance(at: [f64; 2], points: &[[f64; 2]]) -> f64 {
    let n = points.len();
    (0..n)
        .map(|i| distance_to_segment(at, points[i], points[(i + 1) % n]))
        .fold(f64::MAX, f64::min)
}

/// The handle of `tool` under `at` (logical pixels of a `w` by `h` view): the centre square or a
/// plane square when the point is inside it, an axis handle within [`PICK_PX`] of its line, a
/// ring within [`PICK_PX`] of its circle; the nearest when several qualify. An axis handle seen
/// along the view (under 5 degrees) is not pickable.
#[must_use]
pub fn pick_handle(
    camera: &ViewportCamera,
    tool: Tool,
    pivot: impl Into<Frame>,
    at: [f64; 2],
    w: f64,
    h: f64,
) -> Option<Handle> {
    let frame = pivot.into();
    let pivot = frame.at;
    let size = handle_size(camera, frame);
    let screen = |p: Vec3| project(camera, p, w, h);
    let mut best: Option<(f64, Handle)> = None;
    let mut offer = |distance: f64, handle: Handle| {
        if distance <= PICK_PX && best.is_none_or(|(d, _)| distance < d) {
            best = Some((distance, handle));
        }
    };
    let center = screen(pivot)?;
    match tool {
        Tool::Select => {}
        Tool::Move | Tool::Scale => {
            let half = CENTER_PX * frame.scale / 2.0;
            if (at[0] - center[0]).abs() <= half && (at[1] - center[1]).abs() <= half {
                return Some(Handle::Center);
            }
            for axis in Axis::ALL {
                let (a, b) = frame.plane(axis);
                let corner = |i: f64, j: f64| screen(pivot + a * (i * size) + b * (j * size));
                let quad = [
                    corner(PLANE.0, PLANE.0),
                    corner(PLANE.1, PLANE.0),
                    corner(PLANE.1, PLANE.1),
                    corner(PLANE.0, PLANE.1),
                ];
                if let [Some(p), Some(q), Some(r), Some(s)] = quad {
                    if inside(at, &[p, q, r, s]) {
                        return Some(Handle::Plane(axis));
                    }
                }
                if axis_visibility(camera, frame, axis) > 0.0 {
                    if let Some(tip) = screen(pivot + frame.dir(axis) * size) {
                        offer(distance_to_segment(at, center, tip), Handle::Axis(axis));
                    }
                }
            }
        }
        Tool::Rotate => {
            let ring = |point: &dyn Fn(f64) -> Vec3| -> Option<Vec<[f64; 2]>> {
                (0..RING_SEGMENTS)
                    .map(|i| {
                        screen(point(
                            std::f64::consts::TAU * i as f64 / RING_SEGMENTS as f64,
                        ))
                    })
                    .collect()
            };
            for axis in Axis::ALL {
                let radius = size * RING_RADIUS;
                if let Some(points) = ring(&|a| ring_point(&frame, radius, axis, a)) {
                    offer(ring_distance(at, &points), Handle::Axis(axis));
                }
            }
            let (right, up, _) = camera.axes();
            let radius = size * RING_RADIUS * VIEW_RING;
            let view = |a: f64| {
                let (s, c) = a.sin_cos();
                pivot + (right * c + up * s) * radius
            };
            if let Some(points) = ring(&view) {
                offer(ring_distance(at, &points), Handle::View);
            }
        }
    }
    best.map(|(_, handle)| handle)
}

fn snapped(value: f64, step: Option<f64>) -> f64 {
    step.map_or(value, |s| (value / s).round() * s)
}

/// The position along the line `origin + dir * t` nearest to the ray of the pointer at `at`;
/// none when the line points along the view.
fn along(
    camera: &ViewportCamera,
    origin: Vec3,
    dir: Vec3,
    at: [f64; 2],
    w: f64,
    h: f64,
) -> Option<f64> {
    let ray = camera.ray(at[0], at[1], w, h);
    let (ro, rd) = (ray.origin, ray.dir.normalize());
    let n = dir.cross(rd);
    if n.length() < PARALLEL {
        return None;
    }
    // The point of the line nearest to the ray: t = ((ro - origin) x rd) . n / |n|^2.
    Some((ro - origin).cross(rd).dot(n) / n.length_squared())
}

/// How far (metres) a pointer drag from `from` to `to` moves along `axis` of the frame from its
/// pivot, rounded to the step `snap` when given.
#[must_use]
pub fn move_distance(
    camera: &ViewportCamera,
    pivot: impl Into<Frame>,
    axis: Axis,
    (from, to): ([f64; 2], [f64; 2]),
    (w, h): (f64, f64),
    snap: Option<f64>,
) -> f64 {
    let frame = pivot.into();
    let (pivot, dir) = (frame.at, frame.dir(axis));
    match (
        along(camera, pivot, dir, from, w, h),
        along(camera, pivot, dir, to, w, h),
    ) {
        (Some(a), Some(b)) => snapped(b - a, snap),
        _ => 0.0,
    }
}

/// Where the ray of the pointer at `at` meets the plane through `pivot` with `normal`.
fn on_plane(
    camera: &ViewportCamera,
    pivot: Vec3,
    normal: Vec3,
    at: [f64; 2],
    (w, h): (f64, f64),
) -> Option<Vec3> {
    let ray = camera.ray(at[0], at[1], w, h);
    let rd = ray.dir.normalize();
    let facing = rd.dot(normal);
    (facing.abs() > PARALLEL).then(|| ray.origin + rd * ((pivot - ray.origin).dot(normal) / facing))
}

/// How far a pointer drag moves the pivot in the plane of a plane square (`Plane`: the plane
/// across that axis of the frame; `Center`: the plane facing the view), as a world vector, each
/// part along the frame's axes rounded to the step `snap` when given. Zero for any other handle or
/// when the plane is edge-on.
#[must_use]
pub fn move_in_plane(
    camera: &ViewportCamera,
    pivot: impl Into<Frame>,
    handle: Handle,
    span: ([f64; 2], [f64; 2]),
    size: (f64, f64),
    snap: Option<f64>,
) -> Vec3 {
    let frame = pivot.into();
    let pivot = frame.at;
    let normal = match handle {
        Handle::Plane(axis) => frame.dir(axis),
        Handle::Center => camera.toward_eye(pivot),
        _ => return Vec3::ZERO,
    };
    let (from, to) = span;
    match (
        on_plane(camera, pivot, normal, from, size),
        on_plane(camera, pivot, normal, to, size),
    ) {
        (Some(a), Some(b)) => {
            let d = frame.orient.inverse() * (b - a);
            frame.orient * Vec3::new(snapped(d.x, snap), snapped(d.y, snap), snapped(d.z, snap))
        }
        _ => Vec3::ZERO,
    }
}

/// The angle (radians) a drag from `from` to `to` turns by on a ring through `ring(angle)`: the
/// drag projected on the screen tangent of the ring where it was taken, half a degree a pixel,
/// positive along increasing `angle`; rounded to the step `snap` (radians) when given.
fn turn_on_ring(
    camera: &ViewportCamera,
    ring: impl Fn(f64) -> Vec3,
    (from, to): ([f64; 2], [f64; 2]),
    (w, h): (f64, f64),
    snap: Option<f64>,
) -> f64 {
    const SAMPLES: usize = 2 * RING_SEGMENTS; // fixed: twice the drawn pieces
    const EPSILON: f64 = 0.01; // fixed: a hundredth of a radian for the tangent
    let angle = |i: usize| std::f64::consts::TAU * i as f64 / SAMPLES as f64;
    let screen = |a: f64| project(camera, ring(a), w, h);
    let near = (0..SAMPLES)
        .filter_map(|i| {
            let p = screen(angle(i))?;
            Some((i, (p[0] - from[0]).hypot(p[1] - from[1])))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1));
    let Some((i, _)) = near else { return 0.0 };
    let (Some(before), Some(after)) = (screen(angle(i) - EPSILON), screen(angle(i) + EPSILON))
    else {
        return 0.0;
    };
    let t = [after[0] - before[0], after[1] - before[1]];
    let len = t[0].hypot(t[1]);
    if len < 1.0e-9 {
        return 0.0;
    }
    let along = ((to[0] - from[0]) * t[0] + (to[1] - from[1]) * t[1]) / len;
    snapped((along * ROTATE_DEG_PER_PX).to_radians(), snap)
}

/// The angle (radians, right-handed about `axis` of the frame) a pointer drag from `from` to `to`
/// turns by along the ring of that axis: one pixel along the ring's tangent is half a degree.
#[must_use]
pub fn rotate_angle(
    camera: &ViewportCamera,
    pivot: impl Into<Frame>,
    axis: Axis,
    span: ([f64; 2], [f64; 2]),
    size: (f64, f64),
    snap: Option<f64>,
) -> f64 {
    let frame = pivot.into();
    let radius = handle_size(camera, frame) * RING_RADIUS;
    turn_on_ring(
        camera,
        |a| ring_point(&frame, radius, axis, a),
        span,
        size,
        snap,
    )
}

/// As [`rotate_angle`] for the outer ring: the angle about the direction from the pivot to the
/// eye.
#[must_use]
pub fn rotate_view_angle(
    camera: &ViewportCamera,
    pivot: impl Into<Frame>,
    span: ([f64; 2], [f64; 2]),
    size: (f64, f64),
    snap: Option<f64>,
) -> f64 {
    let frame = pivot.into();
    let pivot = frame.at;
    let (right, up, _) = camera.axes();
    let radius = handle_size(camera, frame) * RING_RADIUS * VIEW_RING;
    let ring = |a: f64| {
        let (s, c) = a.sin_cos();
        pivot + (right * c + up * s) * radius
    };
    turn_on_ring(camera, ring, span, size, snap)
}

/// The factor a pointer drag from `from` to `to` scales by along `axis` of the frame: the drag
/// measured along the handle on screen, one handle length being one more than the start. Rounded
/// to the step `snap` when given, never below a hundredth.
#[must_use]
pub fn scale_factor(
    camera: &ViewportCamera,
    pivot: impl Into<Frame>,
    axis: Axis,
    (from, to): ([f64; 2], [f64; 2]),
    (w, h): (f64, f64),
    snap: Option<f64>,
) -> f64 {
    let frame = pivot.into();
    let pivot = frame.at;
    let size = handle_size(camera, frame);
    let (Some(o), Some(t)) = (
        project(camera, pivot, w, h),
        project(camera, pivot + frame.dir(axis) * size, w, h),
    ) else {
        return 1.0;
    };
    let u = [t[0] - o[0], t[1] - o[1]];
    let len2 = u[0] * u[0] + u[1] * u[1];
    if len2 < 1.0 {
        return 1.0;
    }
    let d = [to[0] - from[0], to[1] - from[1]];
    let factor = 1.0 + (d[0] * u[0] + d[1] * u[1]) / len2;
    snapped(factor, snap).max(MIN_FACTOR)
}

/// The factor of a drag on a plane square or the centre square: right and up on screen grow the
/// scale by one factor per handle length of pixels.
#[must_use]
pub fn scale_free_factor((from, to): ([f64; 2], [f64; 2]), h: f64, snap: Option<f64>) -> f64 {
    let factor = 1.0 + ((to[0] - from[0]) - (to[1] - from[1])) / (SIZE_FRACTION * h.max(1.0));
    snapped(factor, snap).max(MIN_FACTOR)
}

/// What a drag changed, for the readout at the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Delta {
    /// A move along one axis: the metres moved and the coordinate the pivot reached on it.
    MoveAxis(f64, f64),
    /// A move in a plane or the view plane: world metres, and the point the pivot reached.
    Move(Vec3, Vec3),
    /// A rotation, radians.
    Rotate(f64),
    /// A scale factor, and the scale the entity reached along the axis for a one-axis drag.
    Scale(f64, Option<f64>),
}

/// The text of a readout after its axis letter: `+1.50 m -> 3.50` (the arrow is U+2192),
/// `+1.25, +0.00, -0.50 m -> 3.25, 1.00, -0.50`, `+20.0 deg` (the degree sign), `x1.50 -> 1.50`.
#[must_use]
pub fn hud_text(delta: Delta) -> String {
    // Adding zero turns a negative zero into a positive one: no `-0.00`.
    let clean = |v: f64| v + 0.0;
    match delta {
        Delta::MoveAxis(d, v) => format!("{:+.2} m \u{2192} {:.2}", clean(d), clean(v)),
        Delta::Move(d, p) => format!(
            "{:+.2}, {:+.2}, {:+.2} m \u{2192} {:.2}, {:.2}, {:.2}",
            clean(d.x),
            clean(d.y),
            clean(d.z),
            clean(p.x),
            clean(p.y),
            clean(p.z)
        ),
        Delta::Rotate(radians) => format!("{:+.1}\u{b0}", clean(radians.to_degrees())),
        Delta::Scale(f, None) => format!("x{f:.2}"),
        Delta::Scale(f, Some(v)) => format!("x{f:.2} \u{2192} {:.2}", clean(v)),
    }
}

/// The readout shown beside the pointer while a handle is dragged.
#[derive(Clone, Debug, PartialEq)]
pub struct Hud {
    /// The axis dragged along (its letter is shown in its colour); none for a plane, the centre
    /// or the view ring.
    pub axis: Option<Axis>,
    /// The delta and the value reached ([`hud_text`]).
    pub text: String,
    /// Whether the value is snapped to a step (a magnet is shown).
    pub snapped: bool,
    /// The placement that moved the selection instead of the handle (its name is shown).
    pub place: Option<super::surface::PlaceMode>,
    /// The pointer, logical pixels from the top left of the view.
    pub at: [f64; 2],
}

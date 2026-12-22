//! The solid triangles the gizmo is drawn with: shafts with cones or cubes, plane squares, the
//! centre square and the rotation rings, turned with the gizmo's frame (local or global space).
//! Moved out of `gizmo.rs` (TT-1, 2026-11-30) when that file reached its size budget.

use atlas_math::Vec3;

use super::camera::ViewportCamera;
use super::gizmo::{
    axis_visibility, handle_size, pixel_world, ring_point, Axis, Frame, GizmoState, GizmoTri,
    Handle, Tool, CENTER_PX, PLANE, RING_RADIUS, RING_SEGMENTS, SHAFT_PX, TIP, VIEW_RING,
};
use super::overlay::{HOVER, OUTLINE};

/// The side of a scale cube, pixels.
pub const CUBE_PX: f64 = 8.0; // fixed: a handle you can hit
/// Sides of a cone.
const CONE_SIDES: usize = 8; // fixed: round enough at 8 px
/// The alpha of a rotation ring on the far side of the pivot.
const BACK_ALPHA: f32 = 0.25; // fixed: the back half is a hint
/// The alpha of a plane square.
const PLANE_ALPHA: f32 = 0.55; // fixed: translucent, the scene shows through
/// How much of white the handle under the pointer is mixed with.
const BRIGHTEN: f32 = 0.45; // fixed: clearly lighter, same hue

/// Linear colours of the axes: `#e5534b`, a green, `#4f8fe0`.
const AXIS_COLOR: [[f32; 4]; 3] = [
    [0.783, 0.087, 0.071, 1.0],
    [0.15, 0.62, 0.09, 1.0],
    [0.078, 0.275, 0.745, 1.0],
]; // fixed: the axis tokens of the viewport
/// The colour of the centre square.
const CENTER_COLOR: [f32; 4] = [0.85, 0.85, 0.85, 1.0]; // fixed: neutral, belongs to no axis
/// The colour of the outer view ring.
const VIEW_COLOR: [f32; 4] = [0.6, 0.62, 0.66, 1.0]; // fixed: neutral, belongs to no axis

/// Two unit vectors perpendicular to `dir` and to each other.
fn perpendicular(dir: Vec3) -> (Vec3, Vec3) {
    let u = dir.any_orthonormal_vector();
    (u, dir.cross(u).normalize())
}

fn lit(color: [f32; 4], on: bool) -> [f32; 4] {
    if on {
        let mix = |c: f32| c + (1.0 - c) * BRIGHTEN;
        [mix(color[0]), mix(color[1]), mix(color[2]), color[3]]
    } else {
        color
    }
}

/// The triangles being collected for one handle.
struct Solid<'a> {
    handle: Handle,
    color: [f32; 4],
    out: &'a mut Vec<GizmoTri>,
}

impl Solid<'_> {
    fn tri(&mut self, a: Vec3, b: Vec3, c: Vec3) {
        self.out.push(GizmoTri {
            handle: self.handle,
            a,
            b,
            c,
            color: self.color,
        });
    }

    fn quad(&mut self, corner: Vec3, e1: Vec3, e2: Vec3) {
        self.tri(corner, corner + e1, corner + e1 + e2);
        self.tri(corner, corner + e1 + e2, corner + e2);
    }

    /// A square-section bar from `from` to `to`, `half` from its axis to each side.
    fn bar(&mut self, from: Vec3, to: Vec3, half: f64) {
        let (u, v) = perpendicular((to - from).normalize_or_zero());
        let corners = [u + v, u - v, -u - v, -u + v].map(|c| c * half);
        for i in 0..4 {
            let (a, b) = (corners[i], corners[(i + 1) % 4]);
            self.quad(from + a, b - a, to - from);
        }
    }

    fn cone(&mut self, base: Vec3, tip: Vec3, radius: f64) {
        let (u, v) = perpendicular((tip - base).normalize_or_zero());
        let rim = |i: usize| {
            let (s, c) = (std::f64::consts::TAU * i as f64 / CONE_SIDES as f64).sin_cos();
            base + (u * c + v * s) * radius
        };
        for i in 0..CONE_SIDES {
            self.tri(rim(i), rim(i + 1), tip);
            self.tri(base, rim(i + 1), rim(i));
        }
    }

    /// A cube about `center` with its faces across the three axes of `frame`.
    fn cube(&mut self, frame: &Frame, center: Vec3, half: f64) {
        let axes = Axis::ALL.map(|a| frame.dir(a));
        for (i, n) in axes.iter().enumerate() {
            let (u, v) = (axes[(i + 1) % 3], axes[(i + 2) % 3]);
            for sign in [-1.0, 1.0] {
                let corner = center + *n * (sign * half) - (u + v) * half;
                self.quad(corner, u * (2.0 * half), v * (2.0 * half));
            }
        }
    }

    /// A ring of bars through `point(angle)`; `faint` tells the segments on the far side.
    fn ring(&mut self, point: impl Fn(f64) -> Vec3, half: f64, faint: impl Fn(Vec3) -> bool) {
        let at = |i: usize| point(std::f64::consts::TAU * i as f64 / RING_SEGMENTS as f64);
        let strong = self.color;
        for i in 0..RING_SEGMENTS {
            let (a, b) = (at(i), at(i + 1));
            self.color = if faint((a + b) * 0.5) {
                [strong[0], strong[1], strong[2], strong[3] * BACK_ALPHA]
            } else {
                strong
            };
            self.bar(a, b, half);
        }
        self.color = strong;
    }
}

/// The colour of `handle`: lighter while it is dragged; the hover token `viewport.hover` while
/// the pointer is over it and nothing is dragged (studio-ux-v2 TT-6), with its own alpha.
fn shade(handle: Handle, color: [f32; 4], state: &GizmoState) -> [f32; 4] {
    if state.active.is_some() {
        lit(color, state.active == Some(handle))
    } else if state.hover == Some(handle) {
        [HOVER[0], HOVER[1], HOVER[2], color[3]]
    } else {
        color
    }
}

fn open_solid<'a>(
    handle: Handle,
    color: [f32; 4],
    state: &GizmoState,
    out: &'a mut Vec<GizmoTri>,
) -> Solid<'a> {
    let color = shade(handle, color, state);
    Solid { handle, color, out }
}

/// The solid triangles of the gizmo for a view `view_h` pixels high: shafts 3 px across with
/// cones, 8 px cubes, plane squares and a 12 px centre square (every size times the person's
/// gizmo size); rings whose far half is faint, and an outer ring about the view direction. The
/// axes are those of the gizmo's frame (turned with the entity in local space). The handle under
/// the pointer takes the hover colour, the dragged one is lighter. Empty with no pivot and for
/// the select tool. While a pivot is edited what belongs to no axis (the centre square, the outer
/// ring) takes the selection colour.
#[must_use]
pub fn solids(camera: &ViewportCamera, state: &GizmoState, view_h: f64) -> Vec<GizmoTri> {
    let Some(frame) = state.frame() else {
        return Vec::new();
    };
    let pivot = frame.at;
    let size = handle_size(camera, frame);
    let px = pixel_world(camera, frame, view_h);
    let mut out = Vec::new();
    let toward_eye = camera.toward_eye(pivot);
    let (right, up, _) = camera.axes();
    let neutral = |color| if state.pivot_only { OUTLINE } else { color };
    match state.tool {
        Tool::Select => {}
        Tool::Move | Tool::Scale => {
            for axis in Axis::ALL {
                let dir = frame.dir(axis);
                let mut color = AXIS_COLOR[axis.index()];
                color[3] *= axis_visibility(camera, frame, axis);
                let mut s = open_solid(Handle::Axis(axis), color, state, &mut out);
                let tip = pivot + dir * size;
                if state.tool == Tool::Move {
                    let head = size * TIP * 2.0;
                    s.bar(pivot, tip - dir * head, SHAFT_PX / 2.0 * px);
                    s.cone(tip - dir * head, tip, size * TIP * 0.6);
                } else {
                    s.bar(pivot, tip, SHAFT_PX / 2.0 * px);
                    s.cube(&frame, tip, CUBE_PX / 2.0 * px);
                }
                let (a, b) = frame.plane(axis);
                let mut color = AXIS_COLOR[axis.index()];
                color[3] = PLANE_ALPHA;
                let mut p = open_solid(Handle::Plane(axis), color, state, &mut out);
                let span = (PLANE.1 - PLANE.0) * size;
                p.quad(pivot + (a + b) * (PLANE.0 * size), a * span, b * span);
            }
            let half = CENTER_PX / 2.0 * px;
            let mut c = open_solid(Handle::Center, neutral(CENTER_COLOR), state, &mut out);
            c.quad(
                pivot - (right + up) * half,
                right * (2.0 * half),
                up * (2.0 * half),
            );
        }
        Tool::Rotate => {
            for axis in Axis::ALL {
                let radius = size * RING_RADIUS;
                let mut s = open_solid(
                    Handle::Axis(axis),
                    AXIS_COLOR[axis.index()],
                    state,
                    &mut out,
                );
                s.ring(
                    |angle| ring_point(&frame, radius, axis, angle),
                    SHAFT_PX / 2.0 * px,
                    |p| (p - pivot).dot(toward_eye) < 0.0,
                );
            }
            let radius = size * RING_RADIUS * VIEW_RING;
            let mut s = open_solid(Handle::View, neutral(VIEW_COLOR), state, &mut out);
            s.ring(
                |angle| {
                    let (sn, cs) = angle.sin_cos();
                    pivot + (right * cs + up * sn) * radius
                },
                SHAFT_PX / 2.0 * px,
                |_| false,
            );
        }
    }
    out
}

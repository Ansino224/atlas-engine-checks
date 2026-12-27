//! The gizmo as pure data: constant size on screen, handle picking, the maths of a drag, and the
//! projected handles of each tool against a text golden.

#![expect(
    clippy::float_cmp,
    reason = "the expected values are exact by construction"
)]

use std::f64::consts::PI;
use std::fmt::Write as _;

use atlas_math::Vec3;

use super::camera::ViewportCamera;
use super::gizmo::{
    axis_visibility, handle_size, hud_text, move_distance, pick_handle, project, rotate_angle,
    scale_factor, segments, solids, Axis, Delta, GizmoState, GizmoTri, Handle, Tool, CENTER_PX,
    PICK_PX, SNAP_MOVE, SNAP_ROTATE, SNAP_SCALE,
};

const VIEW: (f64, f64) = (800.0, 600.0);

fn camera() -> ViewportCamera {
    ViewportCamera::default()
}

fn at(c: &ViewportCamera, p: Vec3) -> [f64; 2] {
    project(c, p, VIEW.0, VIEW.1).unwrap()
}

fn screen_length(c: &ViewportCamera, pivot: Vec3, axis: Axis) -> f64 {
    let size = handle_size(c, pivot);
    let (a, b) = (at(c, pivot), at(c, pivot + axis.dir() * size));
    ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt()
}

#[test]
fn gizmo_handles_keep_their_screen_size_at_any_distance() {
    let pivot = Vec3::new(1.0, 0.5, -2.0);
    let mut c = camera();
    let near = screen_length(&c, pivot, Axis::Y);
    c.distance *= 7.0;
    let far = screen_length(&c, pivot, Axis::Y);
    // The share of the view height is fixed up to the perspective of the handle's own tilt.
    assert!(near > 40.0 && far > 40.0, "{near} {far}");
    assert!((near - far).abs() / near < 0.15, "{near} {far}");
    assert!(handle_size(&c, pivot) > handle_size(&camera(), pivot) * 5.0);
}

#[test]
fn a_point_on_a_handle_picks_it_and_a_far_point_picks_nothing() {
    let c = camera();
    let pivot = Vec3::new(0.0, 1.0, 0.0);
    let size = handle_size(&c, pivot);
    for axis in Axis::ALL {
        let on = at(&c, pivot + axis.dir() * (size * 0.6));
        let picked = pick_handle(&c, Tool::Move, pivot, on, VIEW.0, VIEW.1);
        assert_eq!(picked, Some(Handle::Axis(axis)), "{axis:?}");
    }
    let on = at(&c, pivot + Vec3::X * (size * 0.6));
    // Just inside the radius still takes it, just outside does not.
    let near = [on[0], on[1] + PICK_PX * 0.5];
    assert_eq!(
        pick_handle(&c, Tool::Move, pivot, near, VIEW.0, VIEW.1),
        Some(Handle::Axis(Axis::X))
    );
    let tip = at(&c, pivot + Vec3::X * size);
    let (dx, dy) = (tip[0] - at(&c, pivot)[0], tip[1] - at(&c, pivot)[1]);
    let norm = dx.hypot(dy);
    let beside = [
        on[0] - dy / norm * PICK_PX * 2.5,
        on[1] + dx / norm * PICK_PX * 2.5,
    ];
    assert_ne!(
        pick_handle(&c, Tool::Move, pivot, beside, VIEW.0, VIEW.1),
        Some(Handle::Axis(Axis::X))
    );
    let off = [on[0], on[1] + PICK_PX * 3.0 + 40.0];
    assert_eq!(
        pick_handle(&c, Tool::Move, pivot, off, VIEW.0, VIEW.1),
        None
    );
}

#[test]
fn a_rotation_ring_is_picked_on_its_circle_and_not_in_its_middle() {
    let c = camera();
    let pivot = Vec3::new(0.0, 1.0, 0.0);
    let size = handle_size(&c, pivot);
    // The rings of two axes cross on the axes themselves, so take a point between them.
    let on = at(&c, pivot + (Vec3::Z + Vec3::X).normalize() * (size * 0.8));
    assert_eq!(
        pick_handle(&c, Tool::Rotate, pivot, on, VIEW.0, VIEW.1),
        Some(Handle::Axis(Axis::Y))
    );
    let middle = at(&c, pivot + Vec3::new(0.0, 0.0, 0.0));
    let near_middle = [middle[0] + 2.0, middle[1] + 2.0];
    assert_ne!(
        pick_handle(&c, Tool::Rotate, pivot, near_middle, VIEW.0, VIEW.1),
        Some(Handle::Axis(Axis::Y))
    );
}

#[test]
fn a_drag_along_an_axis_measures_metres_on_that_axis() {
    let c = camera();
    let pivot = Vec3::new(0.0, 1.0, 0.0);
    let from = at(&c, pivot + Vec3::X * 0.5);
    let to = at(&c, pivot + Vec3::X * 2.0);
    let d = move_distance(&c, pivot, Axis::X, (from, to), VIEW, None);
    assert!((d - 1.5).abs() < 1e-6, "{d}");
    let back = move_distance(&c, pivot, Axis::X, (to, from), VIEW, None);
    assert!((back + 1.5).abs() < 1e-6, "{back}");
}

#[test]
fn a_move_snaps_to_its_step() {
    let c = camera();
    let pivot = Vec3::new(0.0, 1.0, 0.0);
    let from = at(&c, pivot);
    let to = at(&c, pivot + Vec3::X * 1.3);
    let d = move_distance(&c, pivot, Axis::X, (from, to), VIEW, Some(SNAP_MOVE));
    assert_eq!(d, 3.0 * SNAP_MOVE);
}

#[test]
fn an_axis_along_the_view_does_not_move() {
    let mut c = camera();
    c.yaw = 0.0;
    c.pitch = 0.0;
    let pivot = c.target;
    let from = [400.0, 300.0];
    let to = [400.0, 300.0];
    // Looking along z through the middle of the view: dragging z has no stable meaning.
    assert_eq!(
        move_distance(&c, pivot, Axis::Z, (from, to), VIEW, None),
        0.0
    );
}

#[test]
fn a_scale_drag_along_the_handle_is_a_factor_and_never_reaches_zero() {
    let c = camera();
    let pivot = Vec3::new(0.0, 1.0, 0.0);
    let origin = at(&c, pivot);
    let tip = at(&c, pivot + Vec3::X * handle_size(&c, pivot));
    let u = [tip[0] - origin[0], tip[1] - origin[1]];
    let from = [origin[0] + u[0] * 0.5, origin[1] + u[1] * 0.5];
    let half = [from[0] + u[0] * 0.5, from[1] + u[1] * 0.5];
    let f = scale_factor(&c, pivot, Axis::X, (from, half), VIEW, None);
    assert!((f - 1.5).abs() < 1e-9, "{f}");
    let snapped_to = [from[0] + u[0] * 0.23, from[1] + u[1] * 0.23];
    let s = scale_factor(
        &c,
        pivot,
        Axis::X,
        (from, snapped_to),
        VIEW,
        Some(SNAP_SCALE),
    );
    assert!((s - 12.0 * SNAP_SCALE).abs() < 1e-9, "{s}");
    let crushed = [from[0] - u[0] * 9.0, from[1] - u[1] * 9.0];
    assert_eq!(
        scale_factor(&c, pivot, Axis::X, (from, crushed), VIEW, None),
        0.01
    );
}

/// One line per handle: its triangle count, the box its triangles cover on screen and the
/// colour of the first one.
fn projected(tool: Tool) -> String {
    let c = camera();
    let state = GizmoState {
        tool,
        pivot: Some(Vec3::new(2.0, 1.0, 0.0)),
        ..GizmoState::default()
    };
    let tris = solids(&c, &state, VIEW.1);
    let mut handles: Vec<Handle> = Vec::new();
    for t in &tris {
        if !handles.contains(&t.handle) {
            handles.push(t.handle);
        }
    }
    let mut out = String::new();
    for handle in handles {
        let mine = of(&tris, handle);
        let points: Vec<[f64; 2]> = mine
            .iter()
            .flat_map(|t| [t.a, t.b, t.c])
            .map(|p| at(&c, p))
            .collect();
        let fold = |pick: fn(f64, f64) -> f64, k: usize, start: f64| {
            points.iter().fold(start, |m, p| pick(m, p[k]))
        };
        writeln!(
            out,
            "{handle:?} {} tris x {:.1}..{:.1} y {:.1}..{:.1} {:?}",
            mine.len(),
            fold(f64::min, 0, f64::MAX),
            fold(f64::max, 0, f64::MIN),
            fold(f64::min, 1, f64::MAX),
            fold(f64::max, 1, f64::MIN),
            mine[0].color
        )
        .unwrap();
    }
    out
}

fn text_golden(name: &str, text: &str) {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("golden")
        .join(format!("{name}.txt"));
    if std::env::var_os("ATLAS_STUDIO_UPDATE_GOLDEN").is_some() {
        std::fs::write(&path, text).unwrap();
    }
    let want = std::fs::read_to_string(&path).unwrap_or_default();
    assert_eq!(
        want.replace("\r\n", "\n"),
        text,
        "{name} differs; rerun with ATLAS_STUDIO_UPDATE_GOLDEN=1 after reviewing it"
    );
}

#[test]
fn the_handles_of_each_tool_match_their_projected_golden() {
    text_golden("viewport_gizmo_solid_move", &projected(Tool::Move));
    text_golden("viewport_gizmo_solid_rotate", &projected(Tool::Rotate));
    text_golden("viewport_gizmo_solid_scale", &projected(Tool::Scale));
}

fn state(tool: Tool, pivot: Vec3) -> GizmoState {
    GizmoState {
        tool,
        pivot: Some(pivot),
        ..GizmoState::default()
    }
}

fn of(tris: &[GizmoTri], handle: Handle) -> Vec<&GizmoTri> {
    tris.iter().filter(|t| t.handle == handle).collect()
}

fn area(t: &GizmoTri) -> f64 {
    (t.b - t.a).cross(t.c - t.a).length() * 0.5
}

/// The spread, in view pixels, of the screen points of `tris` along `dir`.
fn spread(c: &ViewportCamera, tris: &[&GizmoTri], dir: [f64; 2]) -> f64 {
    let along: Vec<f64> = tris
        .iter()
        .flat_map(|t| [t.a, t.b, t.c])
        .map(|p| {
            let s = at(c, p);
            s[0] * dir[0] + s[1] * dir[1]
        })
        .collect();
    along.iter().copied().fold(f64::MIN, f64::max) - along.iter().copied().fold(f64::MAX, f64::min)
}

#[test]
fn gizmo_handles_are_solid_with_planes_and_centre() {
    let c = camera();
    let pivot = Vec3::new(0.0, 1.0, 0.0);
    let h = VIEW.1;
    assert!(solids(&c, &GizmoState::default(), h).is_empty());
    let tris = solids(&c, &state(Tool::Move, pivot), h);
    assert!(tris.iter().all(|t| area(t) > 0.0), "no degenerate triangle");
    for axis in Axis::ALL {
        // A shaft and a cone of triangles, not lines.
        assert!(of(&tris, Handle::Axis(axis)).len() >= 20, "{axis:?}");
        // A plane square of two triangles.
        assert_eq!(of(&tris, Handle::Plane(axis)).len(), 2, "{axis:?}");
    }
    // The centre square is 12 px on a side, facing the view.
    let centre = of(&tris, Handle::Center);
    assert_eq!(centre.len(), 2);
    for dir in [[1.0, 0.0], [0.0, 1.0]] {
        let px = spread(&c, &centre, dir);
        assert!((px - CENTER_PX).abs() < 0.5, "{px}");
    }
    // The shaft of an axis is about 3 px across.
    let size = handle_size(&c, pivot);
    let up = at(&c, pivot + Vec3::Y * size);
    let base = at(&c, pivot);
    let len = (up[0] - base[0]).hypot(up[1] - base[1]);
    let normal = [-(up[1] - base[1]) / len, (up[0] - base[0]) / len];
    let shaft: Vec<&GizmoTri> = of(&tris, Handle::Axis(Axis::Y))
        .into_iter()
        .filter(|t| {
            let ys = [t.a.y, t.b.y, t.c.y].map(|y| y - pivot.y);
            ys.iter().all(|y| *y <= size * 0.77) && ys.iter().any(|y| *y < size * 0.5)
        })
        .collect();
    assert!(!shaft.is_empty());
    let across = spread(&c, &shaft, normal);
    assert!((2.5..=4.6).contains(&across), "shaft {across} px across");
    // Scale draws cubes at the tips; rotate draws rings, the back half faint, and a view ring.
    let scale = solids(&c, &state(Tool::Scale, pivot), h);
    assert!(of(&scale, Handle::Axis(Axis::X)).len() >= 20);
    let rotate = solids(&c, &state(Tool::Rotate, pivot), h);
    let ring = of(&rotate, Handle::Axis(Axis::Y));
    assert!(ring.iter().any(|t| t.color[3] == 1.0));
    assert!(ring.iter().any(|t| (t.color[3] - 0.25).abs() < 1e-6));
    assert!(!of(&rotate, Handle::View).is_empty());
}

#[test]
fn the_handle_under_the_pointer_is_drawn_brighter() {
    let c = camera();
    let pivot = Vec3::new(0.0, 1.0, 0.0);
    let plain = solids(&c, &state(Tool::Move, pivot), VIEW.1);
    let lit = solids(
        &c,
        &GizmoState {
            hover: Some(Handle::Axis(Axis::Y)),
            ..state(Tool::Move, pivot)
        },
        VIEW.1,
    );
    let first = |tris: &[GizmoTri], h| of(tris, h)[0].color;
    let (a, b) = (
        first(&plain, Handle::Axis(Axis::Y)),
        first(&lit, Handle::Axis(Axis::Y)),
    );
    assert!(b[0] + b[1] + b[2] > a[0] + a[1] + a[2], "{a:?} {b:?}");
    assert_eq!(
        first(&plain, Handle::Axis(Axis::X)),
        first(&lit, Handle::Axis(Axis::X))
    );
}

#[test]
fn gizmo_picks_handle_area_not_only_line_distance() {
    let c = camera();
    let pivot = Vec3::new(0.0, 1.0, 0.0);
    let size = handle_size(&c, pivot);
    let pick = |p: [f64; 2]| pick_handle(&c, Tool::Move, pivot, p, VIEW.0, VIEW.1);
    // Inside the square of the plane across y, far from every line of the gizmo.
    let inside = pivot + (Vec3::X + Vec3::Z) * (size * 0.3);
    assert_eq!(pick(at(&c, inside)), Some(Handle::Plane(Axis::Y)));
    // The centre square takes a point a few pixels from the pivot.
    let p = at(&c, pivot);
    assert_eq!(pick([p[0] + 5.0, p[1] - 4.0]), Some(Handle::Center));
    assert_eq!(pick([p[0] + 40.0, p[1] + 90.0]), None);
    // The scale cube is picked over its area, not only on its edges.
    let tip = at(&c, pivot + Vec3::X * size);
    let scale = pick_handle(
        &c,
        Tool::Scale,
        pivot,
        [tip[0] + 3.0, tip[1] + 3.0],
        VIEW.0,
        VIEW.1,
    );
    assert_eq!(scale, Some(Handle::Axis(Axis::X)));
}

#[test]
fn axis_handle_fades_and_is_not_pickable_below_5_degrees_to_view() {
    let pivot = Vec3::new(0.0, 1.0, 0.0);
    let looking_off_z = |degrees: f64| ViewportCamera {
        target: pivot,
        yaw: degrees.to_radians(),
        pitch: 0.0,
        ..camera()
    };
    for (degrees, want) in [
        (30.0, 1.0),
        (15.0, 1.0),
        (10.0, 0.5),
        (5.0, 0.0),
        (0.0, 0.0),
    ] {
        let seen = axis_visibility(&looking_off_z(degrees), pivot, Axis::Z);
        assert!((seen - want).abs() < 1e-3, "{degrees} degrees: {seen}");
    }
    // Across the view the axis is fully seen.
    assert!((axis_visibility(&looking_off_z(0.0), pivot, Axis::X) - 1.0).abs() < 1e-6);
    // Below 5 degrees a point on it picks nothing of that axis; above, it does.
    for (degrees, pickable) in [(4.0, false), (30.0, true)] {
        let c = looking_off_z(degrees);
        let size = handle_size(&c, pivot);
        let on = at(&c, pivot + Vec3::Z * (size * 0.8));
        let picked = pick_handle(&c, Tool::Move, pivot, on, VIEW.0, VIEW.1);
        assert_eq!(
            picked == Some(Handle::Axis(Axis::Z)),
            pickable,
            "{degrees}: {picked:?}"
        );
    }
}

#[test]
fn rotate_uses_drag_along_ring_tangent_not_swept_angle() {
    let c = camera();
    let pivot = Vec3::new(0.0, 1.0, 0.0);
    let size = handle_size(&c, pivot);
    let ring = segments(Tool::Rotate, pivot, size, Axis::Y);
    let (p0, p1) = (at(&c, ring[0].0), at(&c, ring[0].1));
    let from = [f64::midpoint(p0[0], p1[0]), f64::midpoint(p0[1], p1[1])];
    let len = (p1[0] - p0[0]).hypot(p1[1] - p0[1]);
    let tangent = [(p1[0] - p0[0]) / len, (p1[1] - p0[1]) / len];
    let along = |px: f64| [from[0] + tangent[0] * px, from[1] + tangent[1] * px];
    let turn = |to: [f64; 2], snap| rotate_angle(&c, pivot, Axis::Y, (from, to), VIEW, snap);
    // One pixel along the tangent is half a degree, counter-clockwise about the axis (the
    // tangent is taken at the nearest of a few samples, so the match is to a thousandth).
    assert!((turn(along(40.0), None) - 20.0_f64.to_radians()).abs() < 1e-3);
    assert!((turn(along(-10.0), None) + 5.0_f64.to_radians()).abs() < 1e-3);
    // Across the tangent nothing turns, however far the pointer goes.
    let across = [from[0] - tangent[1] * 80.0, from[1] + tangent[0] * 80.0];
    assert!(turn(across, None).abs() < 2e-2);
    // Ctrl rounds to steps of 15 degrees.
    assert!((turn(along(40.0), Some(SNAP_ROTATE)) - SNAP_ROTATE).abs() < 1e-12);
}

#[test]
fn drag_hud_label_shows_delta() {
    assert_eq!(
        hud_text(Delta::Move(
            Vec3::new(1.25, 0.0, -0.5),
            Vec3::new(3.25, 1.0, -0.5)
        )),
        "+1.25, +0.00, -0.50 m \u{2192} 3.25, 1.00, -0.50"
    );
    assert_eq!(
        hud_text(Delta::MoveAxis(-0.5, 1.5)),
        "-0.50 m \u{2192} 1.50"
    );
    assert_eq!(
        hud_text(Delta::MoveAxis(-0.0, 0.0)),
        "+0.00 m \u{2192} 0.00"
    );
    assert_eq!(
        hud_text(Delta::Rotate(20.0_f64.to_radians())),
        "+20.0\u{b0}"
    );
    assert_eq!(hud_text(Delta::Rotate(-PI / 12.0)), "-15.0\u{b0}");
    assert_eq!(hud_text(Delta::Scale(1.5, None)), "x1.50");
    assert_eq!(
        hud_text(Delta::Scale(1.5, Some(3.0))),
        "x1.50 \u{2192} 3.00"
    );
}

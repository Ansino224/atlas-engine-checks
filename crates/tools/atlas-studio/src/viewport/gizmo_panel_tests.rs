//! The gizmo in the Studio, driven by platform events: press on a handle, drag, release; the
//! transform value, one undo step, the change stream, the tool keys and the camera drags that
//! must keep working around it.

#![expect(
    clippy::float_cmp,
    reason = "the expected values are exact by construction"
)]

use atlas_math::{Quat, Transform, Vec3};
use atlas_platform::{ButtonState, Key as PKey, MouseButton, PlatformEvent};
use atlas_ui::layout::Rect;

use super::bridge::local_transform;
use super::bridge_tests::SCENE;
use super::camera::ViewportCamera;
use super::gizmo::{handle_size, project, solids, Axis, Handle, PivotMode, Space, Tool};
use super::panel::{view_node, ID};
use crate::project::{obj, text};
use crate::session::ThemeChoice;
use crate::strings::Lang;
use crate::studio_support::{key, Rig, CTRL};

pub(crate) fn rig(test: &str) -> Rig {
    let mut r = Rig::with(test, SCENE, (1280, 720), Lang::En, ThemeChoice::Dark);
    // Selecting by a click in the view also focuses it, which the tool keys need.
    let p = screen(&r, Vec3::new(2.0, 1.0, 0.0));
    r.events(&[at(p.0, p.1), mouse(true), mouse(false)]);
    assert_eq!(r.selected(), ["ent_sphere"]);
    r
}

pub(crate) fn view_rect(r: &Rig) -> Rect {
    let content = r.panel(ID).expect("viewport shown");
    let node = view_node(r.tree(), content).expect("view node");
    r.tree().layout_abs_rect(node).expect("laid out")
}

pub(crate) fn camera(r: &Rig) -> ViewportCamera {
    *r.studio().shared().view.camera()
}

/// Where a world point appears in the window, in logical pixels.
pub(crate) fn screen(r: &Rig, p: Vec3) -> (f64, f64) {
    let rect = view_rect(r);
    let l = project(&camera(r), p, f64::from(rect.w), f64::from(rect.h)).unwrap();
    (f64::from(rect.x) + l[0], f64::from(rect.y) + l[1])
}

pub(crate) fn mouse(pressed: bool) -> PlatformEvent {
    button(MouseButton::Left, pressed)
}

pub(crate) fn button(button: MouseButton, pressed: bool) -> PlatformEvent {
    PlatformEvent::MouseButton {
        button,
        state: if pressed {
            ButtonState::Pressed
        } else {
            ButtonState::Released
        },
    }
}

pub(crate) fn at(x: f64, y: f64) -> PlatformEvent {
    PlatformEvent::MouseMove { x, y }
}

pub(crate) fn pivot(r: &Rig) -> Vec3 {
    r.studio().shared().view.gizmo().pivot.expect("a pivot")
}

pub(crate) fn size(r: &Rig) -> f64 {
    handle_size(&camera(r), pivot(r))
}

/// The point `t` of a handle length along `axis` from the pivot, in the window.
pub(crate) fn on(r: &Rig, axis: Axis, t: f64) -> (f64, f64) {
    screen(r, pivot(r) + axis.dir() * (size(r) * t))
}

/// Press at `from`, move through `to` in steps, release; `held` keys are down around it.
fn drag(r: &mut Rig, from: (f64, f64), to: (f64, f64), held: &[PKey]) {
    let mut ev: Vec<PlatformEvent> = held.iter().map(|k| key(*k, true)).collect();
    ev.extend([at(from.0, from.1), mouse(true)]);
    r.events(&ev);
    for i in 1..=3 {
        let f = f64::from(i) / 3.0;
        r.events(&[at(
            from.0 + (to.0 - from.0) * f,
            from.1 + (to.1 - from.1) * f,
        )]);
    }
    let mut ev = vec![mouse(false)];
    ev.extend(held.iter().map(|k| key(*k, false)));
    r.events(&ev);
}

pub(crate) fn local(r: &Rig, id: &str) -> Transform {
    let p = r.studio().shared().project.as_ref().unwrap();
    let row = p.scene().unwrap().entity(id).unwrap();
    local_transform(
        row.fields
            .iter()
            .find(|(k, _)| k == "transform")
            .map(|(_, v)| v),
    )
}

pub(crate) fn revision(r: &Rig) -> u64 {
    let p = r.studio().shared().project.as_ref().unwrap();
    p.scene().unwrap().revision()
}

fn tool(r: &Rig) -> Tool {
    r.studio().shared().view.gizmo().tool
}

#[test]
fn gizmo_handles_follow_selection_at_constant_screen_size() {
    let mut r = rig("gz-follow");
    assert_eq!(pivot(&r), Vec3::new(2.0, 1.0, 0.0));
    let tris = super::gizmo::solids(&camera(&r), r.studio().shared().view.gizmo(), 720.0);
    assert!(!tris.is_empty());
    let screen_len = |r: &Rig| {
        let (a, b) = (screen(r, pivot(r)), on(r, Axis::Y, 1.0));
        (b.0 - a.0).hypot(b.1 - a.1)
    };
    let near = screen_len(&r);
    r.s.app_mut()
        .shared_mut()
        .view
        .camera_op(|c| c.distance *= 3.0);
    let far = screen_len(&r);
    assert!((near - far).abs() / near < 0.15, "{near} {far}");
    r.click_row("ent_crate", &[]);
    assert_eq!(pivot(&r), Vec3::new(-2.0, 0.5, 1.0));
    // A child is placed through its parent: the lever is at (1, 0, 0) under the crate.
    r.click_row("ent_lever", &[]);
    assert_eq!(pivot(&r), Vec3::new(-1.0, 0.5, 1.0));
    r.click_row("ent_empty", &[]);
    assert_eq!(pivot(&r), Vec3::ZERO);
}

#[test]
fn translate_drag_moves_entity_along_axis() {
    let mut r = rig("gz-move");
    let (from, to) = (on(&r, Axis::X, 0.6), {
        let p = pivot(&r) + Axis::X.dir() * (size(&r) * 0.6 + 1.0);
        screen(&r, p)
    });
    drag(&mut r, from, to, &[]);
    let t = local(&r, "ent_sphere").translation;
    assert!(
        (t - Vec3::new(3.0, 1.0, 0.0)).abs().max_element() < 1e-3,
        "{t:?}"
    );
    assert_eq!(r.selected(), ["ent_sphere"]);
    // The picture and the gizmo follow the written value.
    let item = &r.studio().shared().view.draw.of("ent_sphere")[0];
    assert!((item.matrix.w_axis.truncate() - t).abs().max_element() < 1e-6);
    assert!((pivot(&r) - t).abs().max_element() < 1e-6);
}

#[test]
fn translate_drag_under_a_parent_writes_the_local_value() {
    let mut r = rig("gz-move-child");
    r.click_row("ent_lever", &[]);
    let from = on(&r, Axis::Y, 0.6);
    let to = screen(&r, pivot(&r) + Axis::Y.dir() * (size(&r) * 0.6 + 2.0));
    drag(&mut r, from, to, &[]);
    let t = local(&r, "ent_lever").translation;
    assert!(
        (t - Vec3::new(1.0, 2.0, 0.0)).abs().max_element() < 1e-3,
        "{t:?}"
    );
}

#[test]
fn translate_drag_with_snap_rounds_to_step() {
    let mut r = rig("gz-snap");
    let from = on(&r, Axis::X, 0.6);
    let to = screen(&r, pivot(&r) + Axis::X.dir() * (size(&r) * 0.6 + 1.3));
    drag(&mut r, from, to, &[CTRL]);
    let t = local(&r, "ent_sphere").translation;
    assert_eq!(t, Vec3::new(3.5, 1.0, 0.0));
}

#[test]
fn rotate_drag_changes_rotation_about_axis() {
    let mut r = rig("gz-rotate");
    r.key(PKey::Char('E'), &[]);
    assert_eq!(tool(&r), Tool::Rotate);
    let ring = |r: &Rig, angle: f64| {
        let p = pivot(r) + (Vec3::Z * angle.cos() + Vec3::X * angle.sin()) * (size(r) * 0.8);
        screen(r, p)
    };
    let (from, to) = (ring(&r, 0.45), ring(&r, 1.35));
    drag(&mut r, from, to, &[CTRL]);
    let q: Quat = local(&r, "ent_sphere").rotation;
    assert!(q.x.abs() < 1e-9 && q.z.abs() < 1e-9, "{q:?}");
    let angle = 2.0 * q.y.atan2(q.w);
    let step = std::f64::consts::PI / 12.0;
    assert!(angle.abs() > step * 0.5, "{angle}");
    assert!(
        ((angle / step).round() * step - angle).abs() < 1e-9,
        "{angle}"
    );
    // The position is untouched.
    assert_eq!(
        local(&r, "ent_sphere").translation,
        Vec3::new(2.0, 1.0, 0.0)
    );
}

#[test]
fn scale_drag_scales_along_axis() {
    let mut r = rig("gz-scale");
    r.key(PKey::Char('R'), &[]);
    assert_eq!(tool(&r), Tool::Scale);
    let origin = screen(&r, pivot(&r));
    let tip = on(&r, Axis::X, 1.0);
    let u = (tip.0 - origin.0, tip.1 - origin.1);
    let from = (origin.0 + u.0 * 0.5, origin.1 + u.1 * 0.5);
    let to = (from.0 + u.0 * 0.5, from.1 + u.1 * 0.5);
    drag(&mut r, from, to, &[]);
    let s = local(&r, "ent_sphere").scale;
    assert!(
        (s - Vec3::new(1.5, 1.0, 1.0)).abs().max_element() < 1e-3,
        "{s:?}"
    );
}

#[test]
fn one_drag_is_one_undo_step() {
    let mut r = rig("gz-undo");
    let before = revision(&r);
    let from = on(&r, Axis::X, 0.6);
    let to = screen(&r, pivot(&r) + Axis::X.dir() * (size(&r) * 0.6 + 1.0));
    drag(&mut r, from, to, &[]);
    assert_eq!(
        revision(&r),
        before + 1,
        "a drag of several moves is one edit"
    );
    assert!((local(&r, "ent_sphere").translation.x - 3.0).abs() < 1e-3);
    r.key(PKey::Char('Z'), &[CTRL]);
    assert_eq!(
        local(&r, "ent_sphere").translation,
        Vec3::new(2.0, 1.0, 0.0)
    );
    assert_eq!(r.selected(), ["ent_sphere"]);
    assert!((pivot(&r) - Vec3::new(2.0, 1.0, 0.0)).abs().max_element() < 1e-9);
}

#[test]
fn gizmo_edit_appears_in_change_stream() {
    let mut r = rig("gz-stream");
    let since = i64::try_from(revision(&r)).unwrap();
    let from = on(&r, Axis::Y, 0.6);
    let to = screen(&r, pivot(&r) + Axis::Y.dir() * (size(&r) * 0.6 + 1.0));
    drag(&mut r, from, to, &[]);
    let out =
        r.s.app_mut()
            .shared_mut()
            .run(
                "scene.changes",
                obj(&[("since", atlas_reflect::Value::Int(since))]),
            )
            .unwrap();
    let Some(atlas_reflect::Value::List(changes)) = out.field("changes") else {
        panic!("no changes in {out:?}");
    };
    assert_eq!(changes.len(), 1, "{changes:?}");
    assert_eq!(changes[0].field("command"), Some(&text("scene.entity.set")));
    assert_eq!(
        changes[0].field("ids"),
        Some(&atlas_reflect::Value::List(vec![text("ent_sphere")]))
    );
}

#[test]
fn w_e_r_switch_tool() {
    let mut r = rig("gz-keys");
    assert_eq!(tool(&r), Tool::Move);
    r.key(PKey::Char('R'), &[]);
    assert_eq!(tool(&r), Tool::Scale);
    r.key(PKey::Char('E'), &[]);
    assert_eq!(tool(&r), Tool::Rotate);
    r.key(PKey::Char('W'), &[]);
    assert_eq!(tool(&r), Tool::Move);
    // While the right button is held the same keys fly the camera instead.
    r.key(PKey::Char('E'), &[]);
    let rect = view_rect(&r);
    let (x, y) = (
        f64::from(rect.x + rect.w / 2.0),
        f64::from(rect.y + rect.h / 2.0),
    );
    r.events(&[at(x, y), button(MouseButton::Right, true)]);
    r.key(PKey::Char('R'), &[]);
    r.events(&[button(MouseButton::Right, false)]);
    assert_eq!(tool(&r), Tool::Rotate);
}

#[test]
fn drag_outside_handles_still_orbits_camera() {
    let mut r = rig("gz-orbit");
    let rect = view_rect(&r);
    let (x, y) = (f64::from(rect.x + 40.0), f64::from(rect.y + 40.0));
    let start = camera(&r);
    // Middle drag away from any handle orbits.
    r.events(&[at(x, y), button(MouseButton::Middle, true)]);
    r.events(&[at(x + 50.0, y + 10.0)]);
    r.events(&[button(MouseButton::Middle, false)]);
    assert_ne!(camera(&r).yaw, start.yaw);
    // So does Alt and a left drag that starts on a handle.
    let before = camera(&r);
    let on_handle = on(&r, Axis::X, 0.6);
    drag(
        &mut r,
        on_handle,
        (on_handle.0 + 50.0, on_handle.1),
        &[PKey::Alt],
    );
    assert_ne!(camera(&r).yaw, before.yaw);
    assert_eq!(
        local(&r, "ent_sphere").translation,
        Vec3::new(2.0, 1.0, 0.0)
    );
    // A left drag over empty space edits nothing.
    let revision_before = revision(&r);
    drag(&mut r, (x, y), (x + 60.0, y), &[]);
    assert_eq!(revision(&r), revision_before);
}

#[test]
fn picking_a_handle_wins_over_picking_the_entity_behind() {
    let mut r = rig("gz-wins");
    let rect = view_rect(&r);
    let (w, h) = (f64::from(rect.w), f64::from(rect.h));
    // A point on the Y handle that, without the gizmo, would pick another entity.
    let handle_point = (3..10)
        .map(|i| on(&r, Axis::Y, f64::from(i) / 10.0))
        .find(|p| {
            let ray = camera(&r).ray(p.0 - f64::from(rect.x), p.1 - f64::from(rect.y), w, h);
            let view = &r.studio().shared().view;
            super::pick::pick(&ray, view.draw.items(), &view.meshes)
                .is_some_and(|hit| hit.entity != "ent_sphere")
        })
        .expect("a handle point over another entity");
    let before = revision(&r);
    r.events(&[
        at(handle_point.0, handle_point.1),
        mouse(true),
        mouse(false),
    ]);
    assert_eq!(
        r.selected(),
        ["ent_sphere"],
        "the click did not select behind"
    );
    assert_eq!(revision(&r), before, "a click on a handle writes nothing");
    assert_eq!(r.studio().shared().view.gizmo().active, None);
}

#[test]
fn a_drag_back_to_the_start_writes_nothing() {
    let mut r = rig("gz-back");
    let before = revision(&r);
    let from = on(&r, Axis::X, 0.6);
    let away = screen(&r, pivot(&r) + Axis::X.dir() * (size(&r) * 0.6 + 1.0));
    r.events(&[at(from.0, from.1), mouse(true)]);
    r.events(&[at(away.0, away.1)]);
    r.events(&[at(from.0, from.1)]);
    r.events(&[mouse(false)]);
    assert_eq!(revision(&r), before);
    assert_eq!(
        local(&r, "ent_sphere").translation,
        Vec3::new(2.0, 1.0, 0.0)
    );
}

const TURNED: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_parent\", name: \"P\", transform: { position: [0.0, 0.0, 0.0],
        rotation: [0.0, 0.7071067811865476, 0.0, 0.7071067811865476], scale: [2.0, 2.0, 2.0] } },
    { id: \"ent_child\", name: \"C\", transform: { position: [1.0, 0.0, 0.0] } },
  ],
  relations: [
    { kind: \"parent\", from: \"ent_child\", to: \"ent_parent\" },
  ],
}
";

#[test]
fn a_move_under_a_turned_and_scaled_parent_writes_the_local_value() {
    let mut r = Rig::with(
        "gz-turned",
        TURNED,
        (1280, 720),
        Lang::En,
        ThemeChoice::Dark,
    );
    r.click_row("ent_child", &[]);
    assert!((pivot(&r) - Vec3::new(0.0, 0.0, -2.0)).abs().max_element() < 1e-9);
    let from = on(&r, Axis::X, 0.6);
    let to = screen(&r, pivot(&r) + Axis::X.dir() * (size(&r) * 0.6 + 1.0));
    drag(&mut r, from, to, &[]);
    let t = local(&r, "ent_child").translation;
    assert!(
        (t - Vec3::new(1.0, 0.0, 0.5)).abs().max_element() < 1e-3,
        "{t:?}"
    );
}

/// A box turned a quarter about y (its own x points to world -z) and two plain boxes either side
/// of the origin.
const TRIO: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_turned\", name: \"Turned\", transform: { position: [0.0, 0.5, 0.0],
        rotation: [0.0, 0.7071067811865476, 0.0, 0.7071067811865476] },
      Look: { r: 0.6, g: 0.4, b: 0.2, sx: 1.0, sy: 1.0, sz: 1.0 } },
    { id: \"ent_leftbox\", name: \"Left\", transform: { position: [-2.0, 0.5, 0.0] },
      Look: { r: 0.2, g: 0.4, b: 0.6, sx: 1.0, sy: 1.0, sz: 1.0 } },
    { id: \"ent_rightbox\", name: \"Right\", transform: { position: [2.0, 0.5, 0.0] },
      Look: { r: 0.2, g: 0.6, b: 0.4, sx: 1.0, sy: 1.0, sz: 1.0 } },
  ],
}
";

/// The turned box's own x axis in the world.
pub(super) const TURNED_X: Vec3 = Vec3::new(0.0, 0.0, -1.0);

/// A rig on `TRIO` with the turned box selected by a click in the view (which focuses it).
pub(crate) fn trio(test: &str) -> Rig {
    let mut r = Rig::with(test, TRIO, (1280, 720), Lang::En, ThemeChoice::Dark);
    let p = screen(&r, Vec3::new(0.0, 0.5, 0.0));
    r.events(&[at(p.0, p.1), mouse(true), mouse(false)]);
    assert_eq!(r.selected(), ["ent_turned"]);
    r
}

/// Clicks the button `name` of the toolbar row (the tools left the viewport in CG-1).
fn strip(r: &mut Rig, name: &str) {
    let node = r.toolbar_node(name).expect("toolbar button");
    r.click_node(node, &[]);
}

fn space(r: &Rig) -> Space {
    r.studio().shared().view.gizmo().space
}

/// The farthest a handle's triangles reach from the pivot along `dir`, in handle lengths.
fn reach(r: &Rig, handle: Handle, dir: Vec3) -> f64 {
    let g = *r.studio().shared().view.gizmo();
    let p = pivot(r);
    solids(&camera(r), &g, 720.0)
        .iter()
        .filter(|t| t.handle == handle)
        .flat_map(|t| [t.a, t.b, t.c])
        .map(|v| (v - p).dot(dir))
        .fold(f64::MIN, f64::max)
        / size(r)
}

#[test]
fn t_toggles_space() {
    let mut r = trio("gz-t-space");
    assert_eq!(space(&r), Space::Global);
    r.key(PKey::Char('T'), &[]);
    assert_eq!(space(&r), Space::Local);
    r.key(PKey::Char('T'), &[]);
    assert_eq!(space(&r), Space::Global);
    // The toolbar's Local button runs the same command.
    strip(&mut r, "local");
    assert_eq!(space(&r), Space::Local);
    // The key acts from any panel (finding 7 of the Studio audit): pressed in the hierarchy too.
    r.click_row("ent_leftbox", &[]);
    r.key(PKey::Char('T'), &[]);
    assert_eq!(space(&r), Space::Global);
}

#[test]
fn local_space_handles_follow_rotation() {
    let mut r = trio("gz-local");
    // Global: the x arrow points along world x.
    assert!((reach(&r, Handle::Axis(Axis::X), Vec3::X) - 1.0).abs() < 0.05);
    r.key(PKey::Char('T'), &[]);
    let g = *r.studio().shared().view.gizmo();
    assert!((g.orient * Vec3::X - TURNED_X).length() < 1e-9, "{g:?}");
    // Local: the x arrow points along the box's own x, and no longer along world x.
    assert!((reach(&r, Handle::Axis(Axis::X), TURNED_X) - 1.0).abs() < 0.05);
    assert!(reach(&r, Handle::Axis(Axis::X), Vec3::X) < 0.1);
    // A drag on it moves the box along its own x.
    let from = screen(&r, pivot(&r) + TURNED_X * (size(&r) * 0.6));
    let to = screen(&r, pivot(&r) + TURNED_X * (size(&r) * 0.6 + 1.0));
    drag(&mut r, from, to, &[]);
    let t = local(&r, "ent_turned").translation;
    assert!(
        (t - Vec3::new(0.0, 0.5, -1.0)).abs().max_element() < 1e-3,
        "{t:?}"
    );
}

#[test]
fn local_scale_follows_the_rotated_axis() {
    let mut r = trio("gz-local-scale");
    r.key(PKey::Char('R'), &[]);
    // Scale is on the entity's own axes in either space.
    assert_eq!(space(&r), Space::Global);
    let origin = screen(&r, pivot(&r));
    let tip = screen(&r, pivot(&r) + TURNED_X * size(&r));
    let u = (tip.0 - origin.0, tip.1 - origin.1);
    // Past the plane squares, which may cover the shaft's first half from this view.
    let from = (origin.0 + u.0 * 0.7, origin.1 + u.1 * 0.7);
    let to = (from.0 + u.0 * 0.5, from.1 + u.1 * 0.5);
    drag(&mut r, from, to, &[]);
    let s = local(&r, "ent_turned").scale;
    assert!(
        (s - Vec3::new(1.5, 1.0, 1.0)).abs().max_element() < 1e-3,
        "{s:?}"
    );
    // The box grew along the axis that was dragged: world z.
    let item = &r.studio().shared().view.draw.of("ent_turned")[0];
    let x = item.matrix.transform_vector3(Vec3::X);
    assert!((x.z.abs() - 1.5).abs() < 1e-3, "{x:?}");
}

/// Selects the left and the right box and shows the gizmo at the centre of both.
fn pair(test: &str) -> Rig {
    let mut r = Rig::with(test, TRIO, (1280, 720), Lang::En, ThemeChoice::Dark);
    r.click_row("ent_leftbox", &[]);
    r.click_row("ent_rightbox", &[CTRL]);
    assert_eq!(r.selected(), ["ent_leftbox", "ent_rightbox"]);
    // Pivot: the last selected entity's origin.
    assert_eq!(pivot(&r), Vec3::new(2.0, 0.5, 0.0));
    strip(&mut r, "pivot");
    assert_eq!(
        r.studio().shared().view.gizmo().pivot_mode,
        PivotMode::Center
    );
    assert!((pivot(&r) - Vec3::new(0.0, 0.5, 0.0)).abs().max_element() < 1e-9);
    r
}

/// A point of the y rotation ring, `angle` radians from z towards x.
fn y_ring(r: &Rig, angle: f64) -> (f64, f64) {
    let p = pivot(r) + (Vec3::Z * angle.cos() + Vec3::X * angle.sin()) * (size(r) * 0.8);
    screen(r, p)
}

/// The angle of a rotation about y.
fn y_angle(q: Quat) -> f64 {
    assert!(q.x.abs() < 1e-9 && q.z.abs() < 1e-9, "{q:?}");
    2.0 * q.y.atan2(q.w)
}

#[test]
fn group_rotates_about_its_centre() {
    let mut r = pair("gz-group-turn");
    strip(&mut r, "rotate");
    let (from, to) = (y_ring(&r, 0.45), y_ring(&r, 1.35));
    drag(&mut r, from, to, &[CTRL]);
    let (left, right) = (local(&r, "ent_leftbox"), local(&r, "ent_rightbox"));
    let q = left.rotation;
    assert!(y_angle(q).abs() > 0.1, "{q:?}");
    assert!((right.rotation.dot(q).abs() - 1.0).abs() < 1e-9);
    let c = Vec3::new(0.0, 0.5, 0.0);
    let want = |p: Vec3| c + q * (p - c);
    for (got, start) in [(left, -2.0), (right, 2.0)] {
        let w = want(Vec3::new(start, 0.5, 0.0));
        assert!((got.translation - w).abs().max_element() < 1e-6, "{got:?}");
    }
    assert!((left.translation - Vec3::new(-2.0, 0.5, 0.0)).length() > 0.1);
}

#[test]
fn alt_rotates_each_about_its_pivot() {
    let mut r = pair("gz-group-alt");
    strip(&mut r, "rotate");
    let (from, to) = (y_ring(&r, 0.45), y_ring(&r, 1.35));
    // Alt goes down after the press: Alt before it would orbit.
    r.events(&[at(from.0, from.1), mouse(true), key(PKey::Alt, true)]);
    for i in 1..=3 {
        let f = f64::from(i) / 3.0;
        r.events(&[at(
            from.0 + (to.0 - from.0) * f,
            from.1 + (to.1 - from.1) * f,
        )]);
    }
    r.events(&[mouse(false), key(PKey::Alt, false)]);
    let (left, right) = (local(&r, "ent_leftbox"), local(&r, "ent_rightbox"));
    assert!(y_angle(left.rotation).abs() > 0.1);
    assert!((right.rotation.dot(left.rotation).abs() - 1.0).abs() < 1e-9);
    assert_eq!(left.translation, Vec3::new(-2.0, 0.5, 0.0));
    assert_eq!(right.translation, Vec3::new(2.0, 0.5, 0.0));
}

#[test]
fn group_drag_is_one_undo_step() {
    let mut r = pair("gz-group-undo");
    let from = on(&r, Axis::X, 0.6);
    let to = screen(&r, pivot(&r) + Axis::X.dir() * (size(&r) * 0.6 + 1.0));
    drag(&mut r, from, to, &[]);
    assert!((local(&r, "ent_leftbox").translation.x + 1.0).abs() < 1e-3);
    assert!((local(&r, "ent_rightbox").translation.x - 3.0).abs() < 1e-3);
    r.key(PKey::Char('Z'), &[CTRL]);
    assert_eq!(
        local(&r, "ent_leftbox").translation,
        Vec3::new(-2.0, 0.5, 0.0)
    );
    assert_eq!(
        local(&r, "ent_rightbox").translation,
        Vec3::new(2.0, 0.5, 0.0)
    );
}

#[test]
fn a_selected_child_moves_once_with_its_selected_parent() {
    let mut r = rig("gz-group-child");
    r.click_row("ent_crate", &[]);
    r.click_row("ent_lever", &[CTRL]);
    assert_eq!(r.selected(), ["ent_crate", "ent_lever"]);
    let from = on(&r, Axis::X, 0.6);
    let to = screen(&r, pivot(&r) + Axis::X.dir() * (size(&r) * 0.6 + 1.0));
    drag(&mut r, from, to, &[]);
    let t = local(&r, "ent_crate").translation;
    assert!(
        (t - Vec3::new(-1.0, 0.5, 1.0)).abs().max_element() < 1e-3,
        "{t:?}"
    );
    // The lever follows its parent and is not moved a second time.
    assert_eq!(local(&r, "ent_lever").translation, Vec3::new(1.0, 0.0, 0.0));
}

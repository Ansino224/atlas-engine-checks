//! The owner's report on the Gate A scene (2026-11-30): scaling a parent shows its children
//! following while the handle is dragged, the tool strip picks a tool whatever panel had the
//! focus, entities in the same place are reached by clicking again, the environment is no box
//! in the picture, and a parent shows its own icon.

use atlas_math::{Mat4, Vec3};
use atlas_platform::{ButtonState, MouseButton, PlatformEvent};
use atlas_ui::layout::Rect;
use atlas_ui_style::StudioIcon;

use super::camera::ViewportCamera;
use super::gizmo::{handle_size, project, Axis, Tool};
use super::panel::{view_node, ID};
use crate::session::ThemeChoice;
use crate::strings::Lang;
use crate::studio_support::Rig;

/// The Gate A scene as the owner opened it: an environment, a floor with two crates in the same
/// place under it.
const GATE: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_environment1\", name: \"Environment\",
      Environment: { sky_zenith: [0.05, 0.2, 0.65], sky_horizon: [0.4, 0.58, 0.85], sky_ground: [0.16, 0.13, 0.1], ambient: 0.4,
        sun_altitude: 60.0, sun_azimuth: 150.0, sun_color: [1.0, 0.95, 0.88], sun_intensity: 1.6,
        exposure: \"sunlight\", exposure_offset: 0.0, tone_curve: \"agx\", fog_start: 30.0, fog_end: 400.0 } },
    { id: \"ent_floor\", name: \"Floor\", transform: { position: [0.0, -0.5, 0.0] },
      Look: { r: 0.5, g: 0.5, b: 0.5, sx: 0.5, sy: 0.5, sz: 0.5 } },
    { id: \"ent_cratea\", name: \"Crate A\", transform: { position: [1.0, 1.0, 0.0] },
      Look: { r: 0.5, g: 0.5, b: 0.5, sx: 0.5, sy: 0.5, sz: 0.5 } },
    { id: \"ent_crateb\", name: \"Crate B\", transform: { position: [1.0, 1.0, 0.0] },
      Look: { r: 0.5, g: 0.5, b: 0.5, sx: 0.5, sy: 0.5, sz: 0.5 } },
  ],
  relations: [
    { kind: \"parent\", from: \"ent_cratea\", to: \"ent_floor\" },
    { kind: \"parent\", from: \"ent_crateb\", to: \"ent_floor\" },
  ],
}
";

fn rig(test: &str) -> Rig {
    Rig::with(test, GATE, (1280, 720), Lang::En, ThemeChoice::Dark)
}

fn view_rect(r: &Rig) -> Rect {
    let content = r.panel(ID).expect("viewport shown");
    let node = view_node(r.tree(), content).expect("view node");
    r.tree().layout_abs_rect(node).expect("laid out")
}

fn camera(r: &Rig) -> ViewportCamera {
    *r.studio().shared().view.camera()
}

/// Where a world point appears in the window, in logical pixels.
fn screen(r: &Rig, p: Vec3) -> (f64, f64) {
    let rect = view_rect(r);
    let l = project(&camera(r), p, f64::from(rect.w), f64::from(rect.h)).expect("in front");
    (f64::from(rect.x) + l[0], f64::from(rect.y) + l[1])
}

fn at(p: (f64, f64)) -> PlatformEvent {
    PlatformEvent::MouseMove { x: p.0, y: p.1 }
}

fn mouse(pressed: bool) -> PlatformEvent {
    PlatformEvent::MouseButton {
        button: MouseButton::Left,
        state: if pressed {
            ButtonState::Pressed
        } else {
            ButtonState::Released
        },
    }
}

fn matrix_of(r: &Rig, id: &str) -> Mat4 {
    r.studio().shared().view.draw.of(id)[0].matrix
}

fn close(a: Mat4, b: Mat4) -> bool {
    a.to_cols_array()
        .iter()
        .zip(b.to_cols_array())
        .all(|(x, y)| (x - y).abs() < 1e-6)
}

#[test]
fn scaling_a_parent_shows_its_children_scaled_while_the_handle_is_dragged() {
    let mut r = rig("report-parent-drag");
    r.click_row("ent_floor", &[]);
    r.s.app_mut().shared_mut().view.set_tool(Tool::Scale);
    let pivot = r.studio().shared().view.gizmo().pivot.expect("a pivot");
    let size = handle_size(&camera(&r), pivot);
    let origin = screen(&r, pivot);
    let tip = screen(&r, pivot + Axis::X.dir() * size);
    let u = (tip.0 - origin.0, tip.1 - origin.1);
    let from = (origin.0 + u.0 * 0.5, origin.1 + u.1 * 0.5);
    let to = (from.0 + u.0 * 0.5, from.1 + u.1 * 0.5);
    let before = matrix_of(&r, "ent_cratea");
    r.events(&[at(from), mouse(true)]);
    r.events(&[at(to)]);
    let dragging = matrix_of(&r, "ent_cratea");
    assert!(
        !close(dragging, before),
        "the child stays where it was while its parent is scaled"
    );
    r.events(&[mouse(false)]);
    let written = matrix_of(&r, "ent_cratea");
    assert!(
        close(dragging, written),
        "the picture while dragging differs from the written result:\n{dragging:?}\n{written:?}"
    );
}

#[test]
fn the_tool_strip_picks_the_tool_after_a_hierarchy_click() {
    let mut r = rig("report-strip");
    r.click_row("ent_cratea", &[]);
    let scale = r.toolbar_node("scale").expect("the scale button");
    r.click_node(scale, &[]);
    assert_eq!(r.studio().shared().view.gizmo().tool, Tool::Scale);
    // A click on the toolbar is no click in the picture: the selection stays.
    assert_eq!(r.selected(), ["ent_cratea"]);
    let rotate = r.toolbar_node("rotate").expect("the rotate button");
    r.click_node(rotate, &[]);
    assert_eq!(r.studio().shared().view.gizmo().tool, Tool::Rotate);
    assert_eq!(r.selected(), ["ent_cratea"]);
}

#[test]
fn the_tool_keys_act_from_the_hierarchy_and_from_the_view() {
    let mut r = rig("report-keys");
    r.click_row("ent_cratea", &[]);
    r.key(atlas_platform::Key::Char('R'), &[]);
    assert_eq!(
        r.studio().shared().view.gizmo().tool,
        Tool::Scale,
        "a letter pressed in the hierarchy is the tool's (finding 7 of the Studio audit)"
    );
    let p = screen(&r, Vec3::new(1.0, 0.5, 0.0));
    r.events(&[at(p), mouse(true), mouse(false)]);
    r.key(atlas_platform::Key::Char('E'), &[]);
    assert_eq!(r.studio().shared().view.gizmo().tool, Tool::Rotate);
}

#[test]
fn clicking_again_on_entities_in_the_same_place_selects_the_next_one() {
    let mut r = rig("report-cycle");
    // Both crates stand at (1, 0.5, 0) in the world; a view click picks the nearer by id first.
    let p = screen(&r, Vec3::new(1.0, 0.5, 0.0));
    r.events(&[at(p), mouse(true), mouse(false)]);
    assert_eq!(r.selected(), ["ent_cratea"]);
    r.events(&[at(p), mouse(true), mouse(false)]);
    assert_eq!(r.selected(), ["ent_crateb"]);
    r.events(&[at(p), mouse(true), mouse(false)]);
    assert_eq!(r.selected(), ["ent_cratea"]);
}

#[test]
fn the_environment_is_no_box_in_the_picture_and_takes_no_gizmo() {
    let mut r = rig("report-environment");
    assert!(
        r.studio()
            .shared()
            .view
            .draw
            .of("ent_environment1")
            .is_empty(),
        "the environment is drawn as a box at the origin"
    );
    r.click_row("ent_environment1", &[]);
    assert_eq!(r.selected(), ["ent_environment1"]);
    assert_eq!(r.studio().shared().view.gizmo().pivot, None);
    // A placed entity still gets its box and its gizmo.
    r.click_row("ent_floor", &[]);
    assert!(r.studio().shared().view.gizmo().pivot.is_some());
}

#[test]
fn a_parent_row_shows_its_own_icon_with_a_chevron_not_a_folder() {
    let r = rig("report-icons");
    let project = r.studio().shared().project.as_ref().expect("open");
    let entities = project.scene().expect("a scene").entities();
    let rows = crate::panels::hierarchy::rows(entities, &std::collections::BTreeSet::new());
    let floor = rows
        .iter()
        .find(|row| row.id == "ent_floor")
        .expect("floor");
    assert!(floor.has_children);
    assert_eq!(floor.icon, StudioIcon::Entity);
    let env = rows
        .iter()
        .find(|row| row.id == "ent_environment1")
        .expect("environment");
    assert_eq!(env.icon, StudioIcon::Environment);
}

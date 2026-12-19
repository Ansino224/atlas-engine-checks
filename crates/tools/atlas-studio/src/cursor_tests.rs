//! The shape of the mouse pointer (L-studio-60), chosen with no window.

use atlas_platform::{ButtonState, CursorShape, MouseButton, PlatformEvent};

use crate::chrome::{BODY, DOCK};
use crate::panels::{console, hierarchy};
use crate::studio_support::{Rig, FRAME};

fn to(x: f32, y: f32) -> PlatformEvent {
    PlatformEvent::MouseMove {
        x: f64::from(x),
        y: f64::from(y),
    }
}

fn left(state: ButtonState) -> PlatformEvent {
    PlatformEvent::MouseButton {
        button: MouseButton::Left,
        state,
    }
}

/// The shape with the pointer moved to a point.
fn over(r: &mut Rig, (x, y): (f32, f32)) -> CursorShape {
    r.s.frame(&[to(x, y)], FRAME);
    r.studio().cursor()
}

fn divider(r: &Rig, path: &[&str]) -> (f32, f32) {
    let mut all = vec!["studio", BODY, DOCK];
    all.extend(path);
    r.centre(r.s.node(&all).unwrap())
}

#[test]
fn the_pointer_shows_what_it_is_over() {
    let mut r = Rig::new("cursor-over");
    let view = r.panel(crate::viewport::panel::ID).unwrap();
    let middle = r.centre(view);
    assert_eq!(over(&mut r, middle), CursorShape::Default);
    // The strips between the panels, by their direction.
    let column = divider(&r, &["d0"]);
    let row = divider(&r, &["p1", "d0"]);
    assert_eq!(over(&mut r, column), CursorShape::ResizeColumn);
    assert_eq!(over(&mut r, row), CursorShape::ResizeRow);
    // A panel beside a strip, and one tab strip, are not strips.
    for id in [hierarchy::ID, console::ID] {
        let at = r.centre(r.panel(id).unwrap());
        assert_eq!(over(&mut r, at), CursorShape::Default, "{id}");
    }
    // A text field of a panel.
    let panel = r.panel(hierarchy::ID).unwrap();
    let field = r
        .under(panel, &["search", "filter"])
        .expect("the filter field");
    let at = r.centre(field);
    assert_eq!(over(&mut r, at), CursorShape::Text);
    // A button, and a point outside every node.
    let play = r.toolbar_node("rotate").unwrap();
    let at = r.centre(play);
    assert_eq!(over(&mut r, at), CursorShape::Default);
}

#[test]
fn a_dragged_strip_keeps_its_shape() {
    let mut r = Rig::new("cursor-drag");
    let (x, y) = divider(&r, &["d0"]);
    r.s.frame(&[to(x, y), left(ButtonState::Pressed)], FRAME);
    assert_eq!(over(&mut r, (x + 80.0, y)), CursorShape::ResizeColumn);
    // Faster than the strip can follow, over a panel it cannot reach.
    assert_eq!(over(&mut r, (5.0, y)), CursorShape::ResizeColumn);
    r.s.frame(&[left(ButtonState::Released)], FRAME);
    r.settle();
    assert_eq!(over(&mut r, (5.0, 400.0)), CursorShape::Default);
}

#[test]
fn a_gizmo_drag_shows_the_move_arrows() {
    let mut r = Rig::new("cursor-gizmo");
    let handle = Some(crate::viewport::gizmo::Handle::Center);
    let view = r.panel(crate::viewport::panel::ID).unwrap();
    let middle = r.centre(view);
    let shared = r.s.app_mut().shared_mut();
    shared.view.gizmo_op(|g| g.active = handle);
    assert_eq!(over(&mut r, middle), CursorShape::Move);
    let shared = r.s.app_mut().shared_mut();
    shared.view.gizmo_op(|g| g.active = None);
    assert_eq!(over(&mut r, middle), CursorShape::Default);
}

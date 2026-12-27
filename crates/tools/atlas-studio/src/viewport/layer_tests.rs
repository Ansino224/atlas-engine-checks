//! The marks of the view as a layer (UIA-7): icons, name labels and the box of a selection are
//! drawn over the picture from the camera of the frame; they are no nodes, so a camera that turns
//! declares nothing, and a click on one is the view's to find.

use atlas_platform::{Key as PKey, MouseButton, PlatformEvent};
use atlas_ui::{LocalKey, UiNode};

use super::axes::axis_balls;
use super::gizmo::Axis;
use super::gizmo_panel_tests::{at, button, camera, mouse, on, view_rect};
use super::icon_tests::rig;
use super::icons::{icon_name, shown, ICON_SIZE};
use super::overlay::AXES;
use super::panel::{view_node, ID};
use crate::panel::Panel;
use crate::studio_support::{key, Rig, FRAME};

fn view(r: &Rig) -> UiNode {
    view_node(r.tree(), r.panel(ID).unwrap()).unwrap()
}

/// The middle of the icon of `id` in the window, from the camera.
pub(crate) fn place(r: &Rig, id: &str) -> Option<(f64, f64)> {
    let v = view_rect(r);
    let size = (f64::from(v.w), f64::from(v.h));
    let all = shown(&r.studio().shared().view.draw, &camera(r), size);
    let icon = all.into_iter().find(|i| i.entity == id)?;
    Some((f64::from(v.x) + icon.at[0], f64::from(v.y) + icon.at[1]))
}

/// How opaque the interface is over the picture at a point of the window.
pub(crate) fn alpha(r: &Rig, (x, y): (f64, f64)) -> u8 {
    let s = r.s.host().surface();
    let (col, row) = (x.round() as usize, y.round() as usize);
    s.data[row * s.stride + col * 4 + 3]
}

/// Whether another icon or an overlay of the view is at a point of the window.
fn covered(r: &Rig, (x, y): (f64, f64)) -> bool {
    let (picture, tree) = (view_rect(r), r.tree());
    let size = (f64::from(picture.w), f64::from(picture.h));
    let reach = f64::from(ICON_SIZE) / 2.0 + 1.0;
    let icons = shown(&r.studio().shared().view.draw, &camera(r), size);
    let icon = icons.iter().any(|i| {
        let at = (
            f64::from(picture.x) + i.at[0],
            f64::from(picture.y) + i.at[1],
        );
        (at.0 - x).abs() < reach && (at.1 - y).abs() < reach
    });
    let canvas = r.under(view(r), &["marks"]);
    let mut parts = tree.children(view(r)).filter(|n| Some(*n) != canvas);
    icon || parts.any(|node| {
        let part = tree.layout_abs_rect(node).unwrap();
        let (dx, dy) = (x as f32 - part.x, y as f32 - part.y);
        dx >= -1.0 && dx <= part.w + 1.0 && dy >= -1.0 && dy <= part.h + 1.0
    })
}

/// A drag of the view with `Alt` held: the camera turns about what is under the pointer.
pub(crate) fn orbit(r: &mut Rig) -> impl Fn(u8) -> PlatformEvent {
    let v = view_rect(r);
    let from = (f64::from(v.x + v.w / 2.0), f64::from(v.y + v.h - 40.0));
    r.events(&[key(PKey::Alt, true), at(from.0, from.1), mouse(true)]);
    r.events(&[at(from.0 + 6.0, from.1)]);
    r.settle();
    move |i| at(from.0 + 6.0 * f64::from(i), from.1 - f64::from(i))
}

pub(crate) fn let_go(r: &mut Rig) {
    r.events(&[button(MouseButton::Left, false), key(PKey::Alt, false)]);
    r.settle();
}

#[test]
fn marks_follow_the_camera_without_declaration() {
    let mut r = rig("uia7-follow");
    let turn = orbit(&mut r);
    let lamp = "ent_lamps1";
    // The plate beside the glyph, inside the circle.
    let edge = f64::from(ICON_SIZE) / 2.0 - 3.0;
    let mut clear = 0;
    for i in 2..12_u8 {
        let before = place(&r, lamp).expect("the lamp is in the view");
        let report = r.s.frame(&[turn(i)], FRAME);
        assert_eq!(report.declared, 0, "move {i}: {:?}", report.parts);
        let now = place(&r, lamp).expect("the lamp is in the view");
        assert!((now.0 - before.0).abs() > 0.1, "move {i}: the view turned");
        for dx in [-edge, edge] {
            assert!(alpha(&r, (now.0 + dx, now.1)) > 0, "move {i} at {now:?}");
        }
        // Just past the plate there is the picture alone, where nothing else of the view is.
        let past = (now.0, now.1 - f64::from(ICON_SIZE));
        if !covered(&r, past) {
            assert_eq!(alpha(&r, past), 0, "move {i}: nothing is left behind");
            clear += 1;
        }
    }
    assert!(clear > 0, "the picture beside the lamp was seen");
    let_go(&mut r);
}

#[test]
fn mark_click_selects_its_entity() {
    let mut r = rig("uia7-click");
    let turn = orbit(&mut r);
    for i in 2..8_u8 {
        r.s.frame(&[turn(i)], FRAME);
    }
    let_go(&mut r);
    r.key(PKey::Char('Q'), &[]);
    for id in ["ent_lamps1", "ent_camera1"] {
        assert!(
            r.under(view(&r), &[icon_name(id).as_str()]).is_none(),
            "{id}: a mark is no node"
        );
        let (x, y) = place(&r, id).expect("in the view");
        r.events(&[at(x, y), mouse(true), mouse(false)]);
        r.settle();
        assert_eq!(r.selected(), [id]);
    }
}

#[test]
fn the_nearest_ball_of_the_turned_gizmo_is_over_the_others() {
    let mut r = rig("uia7-axes");
    let turn = orbit(&mut r);
    let mut orders = std::collections::BTreeSet::new();
    for i in 2..40_u8 {
        let report = r.s.frame(&[turn(i)], FRAME);
        assert_eq!(report.declared, 0, "move {i}");
        let want: Vec<_> = axis_balls(&camera(&r))
            .into_iter()
            .map(|(axis, _)| LocalKey::named(["axis_x", "axis_y", "axis_z"][axis.index()]))
            .collect();
        let gizmo = r.under(view(&r), &[AXES]).expect("the axis gizmo");
        let got: Vec<_> = r.tree().children(gizmo).collect();
        let got: Vec<_> = got.iter().filter_map(|n| r.tree().local_key(*n)).collect();
        assert_eq!(got, want, "move {i}: back to front");
        orders.insert(format!("{want:?}"));
    }
    assert!(orders.len() > 1, "the turn changed the order");
    let_go(&mut r);
}

#[test]
fn the_face_of_the_view_tells_a_drag_and_the_stats() {
    let mut r = Rig::with(
        "uia7-face",
        super::bridge_tests::SCENE,
        (1280, 720),
        crate::strings::Lang::En,
        crate::session::ThemeChoice::Dark,
    );
    let face = |r: &Rig| {
        let mut all = r.studio().panels().panels();
        all.find(|p| p.id() == ID).and_then(Panel::face)
    };
    r.click_row("ent_sphere", &[]);
    let rest = face(&r);
    assert!(rest.is_some());
    let from = on(&r, Axis::X, 0.8);
    r.events(&[at(from.0, from.1), mouse(true), at(from.0 + 20.0, from.1)]);
    assert_ne!(face(&r), rest, "a handle held");
    r.events(&[mouse(false)]);
    assert_eq!(face(&r), rest);
    // The press gave the view the focus, and `F3` is its key.
    r.key(PKey::F(3), &[]);
    assert_ne!(face(&r), rest, "the stats plate");
    r.key(PKey::F(3), &[]);
    assert_eq!(face(&r), rest);
}

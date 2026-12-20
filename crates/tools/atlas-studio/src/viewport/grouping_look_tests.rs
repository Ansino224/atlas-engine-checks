//! What the view shows of a group (GR-4, scene-grouping 3.2): one outline round all its parts,
//! the box of the entered group, the tint of an edited pivot, and the menus with the pivot.

#![allow(
    clippy::float_cmp,
    reason = "the expected numbers are exact by construction"
)]

use atlas_math::{Aabb, Vec3};
use atlas_platform::{Key as PKey, MouseButton, PlatformEvent};
use atlas_ui::UiNode;
use atlas_ui_style::ColorRole;

use super::bridge::{parent_matrix, world_turn};
use super::gizmo::solids;
use super::gizmo_panel_tests::{at, mouse, screen};
use super::grouping::entered_box;
use super::grouping_tests::{click, double, open, rig, run, GROUPS, LEFT, LOOSE, NEARA};
use super::overlay::{marks, LineKind, OUTLINE};
use super::pivot;
use super::state::ViewState;
use crate::menus_tests::{disabled, header};
use crate::studio_support::Rig;

fn view(r: &Rig) -> &ViewState {
    &r.studio().shared().view
}

#[test]
fn entered_group_shows_its_bounds() {
    let mut r = rig("gr4-box");
    click(&mut r, LEFT, &[]);
    assert!(entered_box(view(&r)).is_empty(), "selected, not entered");
    double(&mut r, NEARA);
    assert_eq!(view(&r).entered(), Some("ent_outer"));
    let lines = entered_box(view(&r));
    assert_eq!(lines.len(), 12);
    let theme = r.studio().prefs().look();
    let edge = crate::look::linear(theme.color(ColorRole::BorderStrong));
    let mut box_ = Aabb::new(lines[0].from, lines[0].from);
    for l in &lines {
        assert_eq!((l.kind, l.color), (LineKind::Entered, edge));
        let along = (l.to - l.from).abs();
        let sides = along.to_array().iter().filter(|s| **s > 0.0).count();
        assert_eq!(sides, 1, "an edge");
        box_ = Aabb::new(box_.min.min(l.from), box_.max.max(l.to));
    }
    // Round all three boxes.
    assert_eq!(box_.min, Vec3::new(-3.5, 0.0, -0.5));
    assert_eq!(box_.max, Vec3::new(3.5, 3.0, 0.5));
    // Inside the inner one, only its two.
    double(&mut r, NEARA);
    assert_eq!(view(&r).entered(), Some("ent_inner"));
    let lines = entered_box(view(&r));
    let least = lines.iter().map(|l| l.from.x).fold(f64::MAX, f64::min);
    assert_eq!(least, 2.5);
    r.key(PKey::Escape, &[]);
    r.key(PKey::Escape, &[]);
    assert!(entered_box(view(&r)).is_empty());
}

#[test]
fn a_group_is_outlined_whole_and_a_folder_not() {
    let mut r = rig("gr4-outline");
    r.click_row("ent_outer", &[]);
    let of: Vec<String> = marks(view(&r)).into_iter().map(|m| m.entity).collect();
    assert!(of.iter().any(|id| id == "ent_outer"), "{of:?}");
    let parts = view(&r).draw.with_under("ent_outer");
    let parts: Vec<&str> = parts.map(|i| i.entity.as_str()).collect();
    assert_eq!(parts, ["ent_lefta", "ent_neara", "ent_upper"]);
    r.click_row("ent_folder", &[]);
    r.events(&[at(1.0, 1.0)]);
    assert!(marks(view(&r)).is_empty());
}

#[test]
fn an_edited_pivot_is_tinted() {
    let mut r = rig("gr4-tint");
    r.click_row("ent_outer", &[]);
    r.key(PKey::Char('W'), &[]);
    let tinted = |r: &Rig| {
        let v = view(r);
        let all = solids(v.camera(), v.gizmo(), 720.0);
        all.iter().filter(|t| t.color[..3] == OUTLINE[..3]).count()
    };
    assert_eq!(tinted(&r), 0);
    run(&mut r, pivot::EDIT, &[]);
    assert!(tinted(&r) > 0);
    r.key(PKey::Char('E'), &[]);
    assert!(tinted(&r) > 0, "the outer ring of the turn");
    run(&mut r, pivot::EDIT, &[]);
    assert_eq!(tinted(&r), 0);
}

/// A right click on the world point `p`; the open menu.
fn context(r: &mut Rig, p: Vec3) -> UiNode {
    let (x, y) = screen(r, p);
    let right = |down| match mouse(down) {
        PlatformEvent::MouseButton { state, .. } => PlatformEvent::MouseButton {
            button: MouseButton::Right,
            state,
        },
        other => other,
    };
    r.events(&[at(x, y), right(true)]);
    r.events(&[right(false)]);
    r.settle();
    let panel = r.panel(super::panel::ID).expect("the viewport");
    r.under(panel, &["context"]).expect("the context menu")
}

const ITEMS: [&str; 3] = ["edit_pivot", "pivot_centre", "pivot_primary"]; // fixed: their names

fn items(r: &Rig, menu: UiNode) -> [bool; 3] {
    ITEMS.map(|id| r.under(menu, &[id]).is_some())
}

#[test]
fn the_context_menu_of_a_group_has_the_pivot() {
    let mut r = rig("gr4-menu");
    let menu = context(&mut r, NEARA);
    assert_eq!(r.selected(), ["ent_outer"], "the group is selected whole");
    assert_eq!(items(&r, menu), [true; 3]);
    r.key(PKey::Escape, &[]);
    // A part selected before keeps the selection of its group; a loose part has no pivot.
    let menu = context(&mut r, LOOSE);
    assert_eq!(r.selected(), ["ent_loose"]);
    assert_eq!(items(&r, menu), [false; 3]);
    r.key(PKey::Escape, &[]);
    // A group with no primary part has no Pivot to Primary.
    r.click_row("ent_inner", &[]);
    let menu = context(&mut r, NEARA);
    assert_eq!(
        r.selected(),
        ["ent_inner"],
        "a right click in the selection"
    );
    assert_eq!(items(&r, menu), [true, true, false]);
    let item = r.under(menu, &[ITEMS[1]]).expect("Pivot to Centre");
    r.click_node(item, &[]);
    r.settle();
    assert_eq!(view(&r).gizmo().pivot, Some(Vec3::new(3.0, 1.5, 0.0)));
}

#[test]
fn the_edit_menu_has_edit_pivot_for_a_group() {
    let mut r = rig("gr4-edit-menu");
    let off = |r: &mut Rig| {
        let bar = ["studio", "header", "menubar"];
        let bar = r.s.node(&bar).expect("the menu bar");
        let title = r.under(bar, &["edit"]).expect("Edit");
        r.click_node(title, &[]);
        let menu = header(r, "edit_menu");
        let item = r.under(menu, &["studio_scene_edit_pivot"]);
        let off = disabled(r, item.expect("Edit Pivot"));
        r.key(PKey::Escape, &[]);
        off
    };
    assert!(off(&mut r));
    r.click_row("ent_loose", &[]);
    assert!(off(&mut r));
    r.click_row("ent_outer", &[]);
    assert!(!off(&mut r));
}

#[test]
fn parts_and_outermost_walk_folders_and_groups() {
    let r = open("gr4-walk", GROUPS);
    let groups = view(&r).draw.groups();
    let top = |hit: &str, entered: Option<&str>| groups.outermost(hit, entered).to_owned();
    assert_eq!(top("ent_upper", None), "ent_outer");
    assert_eq!(top("ent_upper", Some("ent_outer")), "ent_inner");
    assert_eq!(top("ent_upper", Some("ent_inner")), "ent_upper");
    assert_eq!(top("ent_lefta", Some("ent_inner")), "ent_lefta");
    assert_eq!(top("ent_outer", Some("ent_outer")), "ent_outer");
    assert_eq!(top("ent_loose", Some("ent_inner")), "ent_loose");
    assert_eq!(
        groups.parts("ent_inner"),
        ["ent_inner", "ent_neara", "ent_upper"]
    );
    assert_eq!(groups.parts("ent_folder").len(), 7);
    assert_eq!(groups.parts("ent_loose"), ["ent_loose"]);
    assert_eq!(
        groups.group_above("ent_outer"),
        None,
        "a folder is no group"
    );
    let tops = ["ent_inner".to_owned(), "ent_folder".to_owned()];
    assert!(groups.belongs("ent_upper", &tops));
    assert!(groups.belongs("ent_folder", &tops));
    assert!(!groups.belongs("ent_lefta", &tops), "not through a folder");
    assert_eq!(
        groups.entered(None, Some("ent_outer")).as_deref(),
        Some("ent_outer")
    );
    assert_eq!(groups.entered(None, Some("ent_folder")), None);
    assert_eq!(groups.entered(Some("ent_loose"), Some("ent_outer")), None);
}

/// The turn of an entity in the world is right-handed and of length one under a mirror too.
#[test]
fn a_world_turn_is_a_turn_under_a_mirror() {
    let r = open("gr4-turn", GROUPS);
    let scene = r.studio().shared().project.as_ref().and_then(|p| p.scene());
    let inner = parent_matrix(scene.expect("a scene"), "ent_upper");
    assert_eq!(inner.w_axis.truncate(), Vec3::new(3.0, 0.0, 0.0));
    let half = atlas_math::Quat::from_rotation_y(0.5);
    let mirrored = atlas_math::Mat4::from_scale(Vec3::new(-2.0, 1.0, 1.0));
    let turn = world_turn(&mirrored, half);
    assert!((turn.length() - 1.0).abs() < 1e-12);
    let seen = mirrored.transform_vector3(half * Vec3::X).normalize();
    assert!((turn * Vec3::X - seen).length() < 1e-12);
    assert!((turn * Vec3::Y - Vec3::Y).length() < 1e-12);
}

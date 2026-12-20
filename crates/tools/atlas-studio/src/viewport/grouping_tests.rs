//! Folders and groups in the viewport (GR-4, scene-grouping 3.2), driven by platform events: a
//! click picks the outermost group, a double-click enters it, `Escape` leaves one level, an
//! `Alt`-click picks the part hit, and locked and hidden parts are not picked.
//! `grouping_edit_tests.rs` has the moves and the pivot.

use std::time::Duration;

use atlas_math::{Mat4, Vec3};
use atlas_platform::{Key as PKey, PlatformEvent};
use atlas_reflect::Value;

use super::gizmo_panel_tests::{at, camera, mouse, screen, view_rect};
use crate::panels::hierarchy::{EYE, LOCK};
use crate::project::{obj, text};
use crate::session::ThemeChoice;
use crate::strings::Lang;
use crate::studio_support::{key, Rig, CTRL, SHIFT};

/// A folder with a loose box and a group; in the group a box and a group of two boxes.
pub(super) const GROUPS: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_folder\", name: \"Folder\", Folder: {} },
    { id: \"ent_loose\", name: \"Loose\", transform: { position: [0.0, 0.5, 0.0] },
      Look: { r: 0.6, g: 0.4, b: 0.2, sx: 1.0, sy: 1.0, sz: 1.0 } },
    { id: \"ent_outer\", name: \"Outer\", transform: { position: [0.0, 0.0, 1.0] },
      Group: { primary: \"ent_lefta\" } },
    { id: \"ent_lefta\", name: \"Left\", transform: { position: [-3.0, 0.5, -1.0] },
      Look: { r: 0.6, g: 0.4, b: 0.2, sx: 1.0, sy: 1.0, sz: 1.0 } },
    { id: \"ent_inner\", name: \"Inner\", transform: { position: [3.0, 0.0, -1.0] }, Group: {} },
    { id: \"ent_neara\", name: \"Near\", transform: { position: [0.0, 0.5, 0.0] },
      Look: { r: 0.6, g: 0.4, b: 0.2, sx: 1.0, sy: 1.0, sz: 1.0 } },
    { id: \"ent_upper\", name: \"Upper\", transform: { position: [0.0, 2.5, 0.0] },
      Look: { r: 0.6, g: 0.4, b: 0.2, sx: 1.0, sy: 1.0, sz: 1.0 } },
  ],
  relations: [
    { kind: \"parent\", from: \"ent_loose\", to: \"ent_folder\" },
    { kind: \"parent\", from: \"ent_outer\", to: \"ent_folder\" },
    { kind: \"parent\", from: \"ent_lefta\", to: \"ent_outer\" },
    { kind: \"parent\", from: \"ent_inner\", to: \"ent_outer\" },
    { kind: \"parent\", from: \"ent_neara\", to: \"ent_inner\" },
    { kind: \"parent\", from: \"ent_upper\", to: \"ent_inner\" },
  ],
}
";

// Where the boxes of [`GROUPS`] are.
pub(super) const LOOSE: Vec3 = Vec3::new(0.0, 0.5, 0.0);
pub(super) const LEFT: Vec3 = Vec3::new(-3.0, 0.5, 0.0);
pub(super) const NEARA: Vec3 = Vec3::new(3.0, 0.5, 0.0);
pub(super) const UPPER: Vec3 = Vec3::new(3.0, 2.5, 0.0);

pub(super) fn open(test: &str, scene: &str) -> Rig {
    let mut r = Rig::with(test, scene, (1280, 900), Lang::En, ThemeChoice::Dark);
    // Groups start folded; the tests click rows of every level.
    run(&mut r, crate::panels::hierarchy::group::EXPAND_ALL, &[]);
    // No handles: a click is on the scene.
    r.key(PKey::Char('Q'), &[]);
    r
}

pub(super) fn rig(test: &str) -> Rig {
    open(test, GROUPS)
}

/// So long after the last click that the next one does not make a double click with it.
fn wait(r: &mut Rig) {
    r.s.frame(&[], Duration::from_secs(2));
}

fn press(p: (f64, f64), held: &[PKey]) -> Vec<PlatformEvent> {
    let mut ev = vec![at(p.0, p.1)];
    ev.extend(held.iter().map(|k| key(*k, true)));
    ev.extend([mouse(true), mouse(false)]);
    ev.extend(held.iter().map(|k| key(*k, false)));
    ev
}

/// One click on the world point `p` with the `held` keys down.
pub(super) fn click(r: &mut Rig, p: Vec3, held: &[PKey]) {
    wait(r);
    let ev = press(screen(r, p), held);
    r.events(&ev);
}

pub(super) fn double(r: &mut Rig, p: Vec3) {
    wait(r);
    let ev = press(screen(r, p), &[]);
    r.events(&ev);
    r.events(&ev);
}

/// A click on the sky, where the picture has no buttons.
fn click_nothing(r: &mut Rig) {
    wait(r);
    let v = view_rect(r);
    let ev = press((f64::from(v.x) + 8.0, f64::from(v.y) + 60.0), &[]);
    r.events(&ev);
}

pub(super) fn drag(r: &mut Rig, from: (f64, f64), to: (f64, f64), held: &[PKey]) {
    let mut ev: Vec<PlatformEvent> = held.iter().map(|k| key(*k, true)).collect();
    ev.extend([at(from.0, from.1), mouse(true)]);
    r.events(&ev);
    for i in 1..=3 {
        let f = f64::from(i) / 3.0;
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        r.events(&[at(from.0 + dx * f, from.1 + dy * f)]);
    }
    let mut ev = vec![mouse(false)];
    ev.extend(held.iter().map(|k| key(*k, false)));
    r.events(&ev);
}

/// Runs a command as a menu does.
pub(super) fn run(r: &mut Rig, id: &str, args: &[(&str, Value)]) {
    r.s.app_mut().shared_mut().run(id, obj(args)).unwrap();
    r.settle();
}

/// Writes three numbers at `path` of `id`.
pub(super) fn set(r: &mut Rig, id: &str, path: &str, v: Vec3) {
    let value = Value::List(v.to_array().map(Value::Float).to_vec());
    let args = [("id", text(id)), ("path", text(path)), ("value", value)];
    run(r, "scene.entity.set", &args);
}

pub(super) fn world(r: &Rig, id: &str) -> Mat4 {
    r.studio().shared().view.draw.of(id)[0].matrix
}

fn toggle(r: &mut Rig, id: &str, part: &str) {
    let node = r.under(r.row(id), &[part]).expect("a part of the row");
    r.click_node(node, &[]);
}

/// The window rectangle around the drawn boxes of `ids`, 5 pixels larger on every side.
fn around(r: &Rig, ids: &[&str]) -> ((f64, f64), (f64, f64)) {
    let (mut lo, mut hi) = ((f64::MAX, f64::MAX), (f64::MIN, f64::MIN));
    for id in ids {
        for i in 0..8 {
            let c = |bit: i32| if i & bit == 0 { -0.5 } else { 0.5 };
            let p = world(r, id).transform_point3(Vec3::new(c(1), c(2), c(4)));
            let s = screen(r, p);
            lo = (lo.0.min(s.0), lo.1.min(s.1));
            hi = (hi.0.max(s.0), hi.1.max(s.1));
        }
    }
    ((lo.0 - 5.0, lo.1 - 5.0), (hi.0 + 5.0, hi.1 + 5.0))
}

#[test]
fn click_picks_the_outermost_group() {
    let mut r = rig("gr4-outermost");
    for p in [LEFT, NEARA, UPPER] {
        click_nothing(&mut r);
        click(&mut r, p, &[]);
        assert_eq!(r.selected(), ["ent_outer"], "{p:?}");
    }
    // The hierarchy shows the same selection, and the hover names the same entity.
    let row = r.row("ent_outer");
    let flags = r.tree().flags(row).unwrap();
    assert!(flags.contains(atlas_ui_style::component::StateFlags::SELECTED));
    assert_eq!(r.studio().shared().view.hovered(), Some("ent_outer"));
}

#[test]
fn click_in_a_folder_picks_the_part() {
    let mut r = rig("gr4-folder");
    click(&mut r, LOOSE, &[]);
    assert_eq!(r.selected(), ["ent_loose"]);
    double(&mut r, LOOSE);
    assert_eq!(r.selected(), ["ent_loose"], "nothing to enter");
}

#[test]
fn double_click_enters_the_group() {
    let mut r = rig("gr4-enter");
    double(&mut r, LEFT);
    assert_eq!(r.selected(), ["ent_lefta"]);
    let hovered = r.studio().shared().view.hovered();
    assert_eq!(hovered, Some("ent_lefta"), "what a click picks now");
    // Inside, a click picks the group in it whole, and a double-click enters that one in turn.
    click(&mut r, UPPER, &[]);
    assert_eq!(r.selected(), ["ent_inner"]);
    double(&mut r, NEARA);
    assert_eq!(r.selected(), ["ent_neara"]);
    click(&mut r, UPPER, &[]);
    assert_eq!(r.selected(), ["ent_upper"]);
    // A click on a part of the outer group is one level up; outside every group, all are left.
    click(&mut r, LEFT, &[]);
    assert_eq!(r.selected(), ["ent_lefta"]);
    click(&mut r, LOOSE, &[]);
    assert_eq!(r.selected(), ["ent_loose"]);
    click(&mut r, LEFT, &[]);
    assert_eq!(r.selected(), ["ent_outer"]);
    assert_eq!(r.scene_text(), GROUPS, "nothing is written");
}

#[test]
fn escape_leaves_one_level() {
    let mut r = rig("gr4-escape");
    double(&mut r, NEARA);
    double(&mut r, NEARA);
    assert_eq!(r.selected(), ["ent_neara"]);
    for want in ["ent_inner", "ent_outer", "ent_outer", "ent_outer"] {
        r.key(PKey::Escape, &[]);
        assert_eq!(r.selected(), [want]);
    }
    assert!(r.studio().shared().project.is_some());
    assert!(r.panel(super::panel::ID).is_some(), "nothing closes");
    click(&mut r, LEFT, &[]);
    assert_eq!(r.selected(), ["ent_outer"]);
}

#[test]
fn a_click_on_nothing_leaves_one_level() {
    let mut r = rig("gr4-empty");
    double(&mut r, NEARA);
    assert_eq!(r.selected(), ["ent_inner"]);
    click_nothing(&mut r);
    assert_eq!(r.selected(), ["ent_outer"]);
    click_nothing(&mut r);
    assert!(r.selected().is_empty());
    click(&mut r, LEFT, &[]);
    assert_eq!(r.selected(), ["ent_outer"]);
}

#[test]
fn hierarchy_selection_enters_the_groups_above() {
    let mut r = rig("gr4-rows");
    r.click_row("ent_neara", &[]);
    click(&mut r, UPPER, &[]);
    assert_eq!(r.selected(), ["ent_upper"]);
    r.click_row("ent_inner", &[]);
    click(&mut r, LEFT, &[]);
    assert_eq!(r.selected(), ["ent_lefta"]);
    r.click_row("ent_outer", &[]);
    click(&mut r, LEFT, &[]);
    assert_eq!(r.selected(), ["ent_outer"]);
    r.click_row("ent_folder", &[]);
    click(&mut r, NEARA, &[]);
    assert_eq!(r.selected(), ["ent_outer"], "a folder is not entered");
}

#[test]
fn alt_click_picks_the_exact_part() {
    let mut r = rig("gr4-alt");
    let before = camera(&r);
    click(&mut r, UPPER, &[PKey::Alt]);
    assert_eq!(r.selected(), ["ent_upper"]);
    click(&mut r, LEFT, &[PKey::Alt, SHIFT]);
    assert_eq!(r.selected(), ["ent_upper", "ent_lefta"]);
    click(&mut r, UPPER, &[PKey::Alt, CTRL]);
    assert_eq!(r.selected(), ["ent_lefta"]);
    assert_eq!(camera(&r), before, "a click orbits nothing");
}

#[test]
fn alt_drag_still_orbits() {
    let mut r = rig("gr4-alt-drag");
    let before = camera(&r);
    let from = screen(&r, UPPER);
    // Within the click distance the press is a pick and the camera stays.
    drag(&mut r, from, (from.0 + 1.5, from.1), &[PKey::Alt]);
    assert_eq!(camera(&r), before);
    assert_eq!(r.selected(), ["ent_upper"]);
    // Past it the whole drag is the orbit, its first pixels too, and it picks nothing.
    wait(&mut r);
    let from = screen(&r, LEFT);
    r.events(&[key(PKey::Alt, true), at(from.0, from.1), mouse(true)]);
    r.events(&[at(from.0 + 1.5, from.1)]);
    assert_eq!(camera(&r), before, "not yet a drag");
    r.events(&[at(from.0 + 60.0, from.1)]);
    let turned = before.yaw - 60.0 * super::camera::ORBIT_PER_PX;
    assert!((camera(&r).yaw - turned).abs() < 1e-9);
    r.events(&[mouse(false), key(PKey::Alt, false)]);
    assert_eq!(r.selected(), ["ent_upper"], "a drag picks nothing");
}

#[test]
fn locked_subtree_is_not_picked_by_click_or_box() {
    let mut r = rig("gr4-locked");
    let before = r.scene_text();
    toggle(&mut r, "ent_inner", LOCK);
    for held in [&[][..], &[PKey::Alt][..]] {
        click(&mut r, UPPER, held);
        assert!(r.selected().is_empty(), "{held:?}: {:?}", r.selected());
    }
    click(&mut r, LEFT, &[]);
    assert_eq!(r.selected(), ["ent_outer"], "the rest of the group is free");
    // A box over everything: the locked parts neither come with it nor hold their group back.
    let (lo, hi) = around(&r, &["ent_lefta", "ent_loose"]);
    drag(&mut r, lo, hi, &[]);
    assert_eq!(r.selected(), ["ent_loose", "ent_outer"]);
    // What goes under it is locked with it.
    let args = [("id", text("ent_loose")), ("parent", text("ent_inner"))];
    run(&mut r, "scene.entity.reparent", &args);
    r.click_row("ent_folder", &[]);
    click(&mut r, LOOSE, &[PKey::Alt]);
    assert!(r.selected().is_empty(), "{:?}", r.selected());
    r.key(PKey::Char('Z'), &[CTRL]);
    // The hierarchy still selects it; free again it is picked again.
    r.click_row("ent_inner", &[]);
    assert_eq!(r.selected(), ["ent_inner"]);
    toggle(&mut r, "ent_inner", LOCK);
    r.click_row("ent_folder", &[]);
    click(&mut r, UPPER, &[]);
    assert_eq!(r.selected(), ["ent_outer"]);
    assert_eq!(r.scene_text(), before, "the lock is not in the scene");
}

#[test]
fn a_click_goes_through_what_is_locked() {
    let mut r = rig("gr4-behind");
    // The upper box goes between the eye and the loose one.
    let front = LOOSE + (camera(&r).eye() - LOOSE) * 0.3;
    set(&mut r, "ent_outer", "transform.position", Vec3::ZERO);
    let at = front - Vec3::new(0.0, 2.5, 0.0);
    set(&mut r, "ent_inner", "transform.position", at);
    click(&mut r, LOOSE, &[]);
    assert_eq!(r.selected(), ["ent_outer"], "the box in front");
    toggle(&mut r, "ent_outer", LOCK);
    click(&mut r, LOOSE, &[]);
    assert_eq!(r.selected(), ["ent_loose"], "the box behind it");
}

#[test]
fn hidden_parts_are_not_picked() {
    let mut r = rig("gr4-hidden");
    toggle(&mut r, "ent_upper", EYE);
    click(&mut r, UPPER, &[PKey::Alt]);
    assert!(r.selected().is_empty());
    // A group is covered when every part of it that shows is.
    let (lo, hi) = around(&r, &["ent_lefta", "ent_loose"]);
    drag(&mut r, lo, hi, &[]);
    assert_eq!(r.selected(), ["ent_loose"], "only a part of the group");
    let (lo, hi) = around(&r, &["ent_lefta", "ent_neara"]);
    drag(&mut r, lo, hi, &[]);
    assert_eq!(r.selected(), ["ent_loose", "ent_outer"]);
}

#[test]
fn a_deleted_group_is_left() {
    let mut r = rig("gr4-delete");
    double(&mut r, NEARA);
    double(&mut r, NEARA);
    assert_eq!(r.selected(), ["ent_neara"]);
    // The entered group goes with its parts, and a click works on what is left.
    let inner = [("id", text("ent_inner"))];
    run(&mut r, "scene.entity.delete", &inner);
    assert!(r.selected().is_empty());
    click(&mut r, LEFT, &[]);
    assert_eq!(r.selected(), ["ent_outer"]);
    r.key(PKey::Char('Z'), &[CTRL]);
    double(&mut r, LEFT);
    assert_eq!(r.selected(), ["ent_lefta"]);
    // Taken apart while it is entered.
    let outer = [("id", text("ent_outer"))];
    run(&mut r, "scene.group.ungroup", &outer);
    click(&mut r, UPPER, &[]);
    assert_eq!(r.selected(), ["ent_inner"]);
}

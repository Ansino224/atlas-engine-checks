//! Groups moved, turned and given another pivot in the viewport (GR-4, scene-grouping 3.2),
//! under turned, stretched and mirrored parents too: a group moves as one, a folder never does,
//! and a pivot edit leaves every part where it is in the world, through undo and redo.

use atlas_math::{Mat4, Quat, Vec3};
use atlas_platform::Key as PKey;
use atlas_reflect::Value;

use super::gizmo::Axis;
use super::gizmo_panel_tests::{on, revision, screen, view_rect};
use super::grouping_tests::{
    click, drag, open, rig, run, set, world, GROUPS, LEFT, LOOSE, NEARA, UPPER,
};
use super::surface::SNAP_VERTEX;
use crate::project::text;
use crate::studio_support::{Rig, CTRL, SHIFT};

/// A moved, turned and scaled part keeps its world matrix to within rounding.
const NEAR: f64 = 1e-12; // fixed: a few roundings of numbers of size 10

/// A turned group of two boxes (one mirrored) under a parent that is turned, stretched and
/// mirrored, under another stretched one: the whole chain has a shear.
const BENT: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_above\", name: \"Above\", transform: { position: [1.0, 0.0, 0.0],
      scale: [1.0, 1.5, 1.0] } },
    { id: \"ent_bent1\", name: \"Bent\", transform: { position: [0.5, 1.0, 0.0],
      rotation: [0.0, 0.0, 0.25881904510252074, 0.9659258262890683], scale: [-1.5, 1.0, 0.7] } },
    { id: \"ent_group\", name: \"Group\", transform: { position: [0.4, 0.3, -0.2],
      rotation: [0.0, 0.3826834323650898, 0.0, 0.9238795325112867], scale: [1.3, -0.6, 1.1] },
      Group: { primary: \"ent_first\" } },
    { id: \"ent_first\", name: \"First\", transform: { position: [-1.0, 0.5, 0.0] },
      Look: { r: 0.6, g: 0.4, b: 0.2, sx: 1.0, sy: 1.0, sz: 1.0 } },
    { id: \"ent_other\", name: \"Other\", transform: { position: [1.0, 0.5, 0.3],
      scale: [1.0, -1.0, 2.0] }, Look: { r: 0.6, g: 0.4, b: 0.2, sx: 1.0, sy: 1.0, sz: 1.0 } },
  ],
  relations: [
    { kind: \"parent\", from: \"ent_bent1\", to: \"ent_above\" },
    { kind: \"parent\", from: \"ent_group\", to: \"ent_bent1\" },
    { kind: \"parent\", from: \"ent_first\", to: \"ent_group\" },
    { kind: \"parent\", from: \"ent_other\", to: \"ent_group\" },
  ],
}
";

#[track_caller]
fn close(a: Vec3, b: Vec3, within: f64) {
    assert!((a - b).abs().max_element() <= within, "{a:?} {b:?}");
}

fn pivot(r: &Rig) -> Option<Vec3> {
    r.studio().shared().view.gizmo().pivot
}

fn codes(r: &Rig) -> Vec<String> {
    let lines = r.studio().shared().diagnostics.iter();
    lines.map(|d| d.code.clone()).collect()
}

/// Moves the selection exactly, as an agent does.
fn grab(r: &mut Rig, axis: &str, value: f64) {
    let args = [("axis", text(axis)), ("value", Value::Float(value))];
    run(r, "viewport.grab", &args);
}

fn undo(r: &mut Rig) {
    r.key(PKey::Char('Z'), &[CTRL]);
    r.settle();
}

#[test]
fn a_selection_across_groups_moves_as_one() {
    let mut r = rig("gr4-across");
    click(&mut r, LOOSE, &[]);
    click(&mut r, UPPER, &[PKey::Alt, SHIFT]);
    click(&mut r, NEARA, &[PKey::Alt, SHIFT]);
    let moving = ["ent_loose", "ent_upper", "ent_neara"];
    assert_eq!(r.selected(), moving);
    let before = moving.map(|id| world(&r, id));
    let still = world(&r, "ent_lefta");
    grab(&mut r, "x", 2.0);
    for (id, was) in moving.iter().zip(before) {
        let moved = Mat4::from_translation(Vec3::X * 2.0) * was;
        assert!(world(&r, id).abs_diff_eq(moved, NEAR), "{id}");
    }
    assert_eq!(world(&r, "ent_lefta"), still);
    undo(&mut r);
    assert_eq!(r.scene_text(), GROUPS, "one undo step");
    // A group with a part of it: the part moves once, with its group.
    r.click_row("ent_outer", &[]);
    r.click_row("ent_neara", &[CTRL]);
    grab(&mut r, "x", 2.0);
    let moved = Mat4::from_translation(Vec3::X * 2.0) * before[2];
    assert!(world(&r, "ent_neara").abs_diff_eq(moved, NEAR));
}

#[test]
fn a_folder_has_no_gizmo_and_never_moves() {
    let mut r = rig("gr4-folder-gizmo");
    r.click_row("ent_folder", &[]);
    assert_eq!(pivot(&r), None);
    // With a box selected too the gizmo is the box's, and a move writes the box alone.
    for id in ["ent_loose", "ent_folder", "ent_folder"] {
        r.click_row(id, &[CTRL]);
    }
    assert_eq!(r.selected(), ["ent_loose", "ent_folder"]);
    assert_eq!(pivot(&r), Some(LOOSE));
    grab(&mut r, "y", 1.0);
    assert_eq!(codes(&r), Vec::<String>::new());
    close(pivot(&r).unwrap(), LOOSE + Vec3::Y, NEAR);
}

#[test]
fn group_gizmo_sits_at_the_pivot() {
    let mut r = rig("gr4-pivot");
    click(&mut r, LEFT, &[]);
    assert_eq!(pivot(&r), Some(Vec3::new(0.0, 0.0, 1.0)));
    run(&mut r, "viewport.pivot.toggle", &[]);
    // The middle of what it holds: x from -3.5 to 3.5, y from 0 to 3, z from -0.5 to 0.5.
    close(pivot(&r).unwrap(), Vec3::new(0.0, 1.5, 0.0), NEAR);
}

#[test]
fn group_drag_is_one_write_and_one_undo_step() {
    let mut r = rig("gr4-drag");
    click(&mut r, LEFT, &[]);
    r.key(PKey::Char('W'), &[]);
    let parts = ["ent_lefta", "ent_neara", "ent_upper"];
    let before = parts.map(|id| world(&r, id));
    let rev = revision(&r);
    let (from, to) = (on(&r, Axis::X, 0.6), on(&r, Axis::X, 1.6));
    drag(&mut r, from, to, &[]);
    assert_eq!(revision(&r), rev + 1);
    let moved = (world(&r, parts[0]).w_axis - before[0].w_axis).truncate();
    assert!(moved.x > 0.1, "{moved:?}");
    for (id, was) in parts.iter().zip(before) {
        let want = Mat4::from_translation(moved) * was;
        assert!(world(&r, id).abs_diff_eq(want, NEAR), "{id}");
    }
    // One value of the scene text changed: the group's position.
    let text = r.scene_text();
    let changed = text.lines().zip(GROUPS.lines()).filter(|(a, b)| a != b);
    assert_eq!(changed.count(), 1);
    undo(&mut r);
    assert_eq!(r.scene_text(), GROUPS);
    assert_eq!(r.selected(), ["ent_outer"]);
}

/// A move goes where the pointer says whatever the parents are: stretched, turned, mirrored.
#[test]
fn a_group_under_a_bent_parent_moves_as_seen() {
    let mut r = open("gr4-bent", BENT);
    r.click_row("ent_group", &[]);
    let place = pivot(&r).unwrap();
    for (axis, dir) in [("x", Vec3::X), ("y", Vec3::Y), ("z", Vec3::Z)] {
        let was = world(&r, "ent_first");
        grab(&mut r, axis, 0.7);
        let moved = Mat4::from_translation(dir * 0.7) * was;
        assert!(world(&r, "ent_first").abs_diff_eq(moved, NEAR), "{axis}");
    }
    close(pivot(&r).unwrap(), place + Vec3::splat(0.7), NEAR);
    for _ in 0..3 {
        undo(&mut r);
    }
    assert_eq!(r.scene_text(), BENT);
}

#[test]
fn a_turn_under_a_mirrored_parent_is_not_reversed() {
    let mut r = rig("gr4-mirror");
    let mirror = Vec3::new(-1.0, 1.0, 1.0);
    set(&mut r, "ent_outer", "transform.scale", mirror);
    r.click_row("ent_inner", &[]);
    let (at, was) = (pivot(&r).unwrap(), world(&r, "ent_upper"));
    let args = [("axis", text("y")), ("value", Value::Float(30.0))];
    run(&mut r, "viewport.turn", &args);
    let turn = Mat4::from_translation(at)
        * Mat4::from_quat(Quat::from_rotation_y(30.0_f64.to_radians()))
        * Mat4::from_translation(-at);
    let now = world(&r, "ent_upper");
    assert!(now.abs_diff_eq(turn * was, NEAR), "{now} {}", turn * was);
}

#[test]
fn edit_pivot_moves_the_pivot_only() {
    let parts = ["ent_lefta", "ent_neara", "ent_upper"];
    pivot_edit("gr4-edit-pivot", GROUPS, "ent_outer", &parts);
}

#[test]
fn edit_pivot_under_a_bent_parent_moves_the_pivot_only() {
    let parts = ["ent_first", "ent_other"];
    pivot_edit("gr4-edit-bent", BENT, "ent_group", &parts);
}

/// Drags the pivot of `group` along X: its `parts` stay, through undo and redo too.
fn pivot_edit(test: &str, scene: &str, group: &str, parts: &[&str]) {
    let mut r = open(test, scene);
    r.click_row(group, &[]);
    let start = pivot(&r).unwrap();
    let before: Vec<Mat4> = parts.iter().map(|id| world(&r, id)).collect();
    let stayed = |r: &Rig, when: &str| {
        for (id, was) in parts.iter().zip(&before) {
            let now = world(r, id);
            assert!(now.abs_diff_eq(*was, NEAR), "{when} {id}: {was} {now}");
        }
    };
    let rev = revision(&r);
    run(&mut r, "studio.scene.edit_pivot", &[]);
    r.key(PKey::Char('W'), &[]);
    let (from, to) = (on(&r, Axis::X, 0.6), on(&r, Axis::X, 1.6));
    drag(&mut r, from, to, &[]);
    assert_eq!(codes(&r), Vec::<String>::new());
    assert_eq!(revision(&r), rev + 1);
    let moved = pivot(&r).unwrap() - start;
    assert!(moved.x > 0.1, "{moved:?}");
    close(moved, Vec3::X * moved.x, 1e-9);
    stayed(&r, "after the edit");
    let edited = r.scene_text();
    undo(&mut r);
    assert_eq!(r.scene_text(), scene);
    stayed(&r, "after the undo");
    close(pivot(&r).unwrap(), start, NEAR);
    r.key(PKey::Char('Y'), &[CTRL]);
    r.settle();
    assert_eq!(r.scene_text(), edited);
    stayed(&r, "after the redo");
    // Escape ends it and keeps the selection: the next move is of the parts again.
    r.key(PKey::Escape, &[]);
    assert_eq!(r.selected(), [group]);
    grab(&mut r, "x", 1.0);
    let moved = Mat4::from_translation(Vec3::X) * before[0];
    assert!(world(&r, parts[0]).abs_diff_eq(moved, NEAR));
}

/// Whether a move of the selection moves the box `id`.
#[track_caller]
fn moves(r: &mut Rig, id: &str, want: bool) {
    let was = world(r, id);
    grab(r, "x", 1.0);
    let by = (world(r, id).w_axis - was.w_axis).x;
    assert!((by - f64::from(u8::from(want))).abs() < NEAR, "{id} {by}");
}

#[test]
fn edit_pivot_ends_with_its_group() {
    const EDIT: &str = "studio.scene.edit_pivot";
    let mut r = rig("gr4-edit-ends");
    r.click_row("ent_outer", &[]);
    run(&mut r, EDIT, &[]);
    moves(&mut r, "ent_lefta", false);
    // Another selection ends it: the next move is of the entity.
    r.click_row("ent_lefta", &[]);
    r.click_row("ent_outer", &[]);
    moves(&mut r, "ent_lefta", true);
    // The command again ends it too.
    run(&mut r, EDIT, &[]);
    run(&mut r, EDIT, &[]);
    moves(&mut r, "ent_lefta", true);
    // On what is no group it does nothing.
    r.click_row("ent_loose", &[]);
    run(&mut r, EDIT, &[]);
    moves(&mut r, "ent_loose", true);
    assert_eq!(codes(&r), Vec::<String>::new());
}

#[test]
fn pivot_to_centre_and_to_primary() {
    for (test, scene, group, first, other) in [
        ("gr4-to", GROUPS, "ent_outer", "ent_lefta", "ent_upper"),
        ("gr4-to-bent", BENT, "ent_group", "ent_first", "ent_other"),
    ] {
        let mut r = open(test, scene);
        r.click_row(group, &[]);
        let before = [world(&r, first), world(&r, other)];
        let stayed = |r: &Rig| {
            for (id, was) in [first, other].iter().zip(before) {
                assert!(world(r, id).abs_diff_eq(was, NEAR), "{test} {id}");
            }
        };
        // The gizmo at the centre says where that is.
        run(&mut r, "viewport.pivot.toggle", &[]);
        let centre = pivot(&r).unwrap();
        run(&mut r, "viewport.pivot.toggle", &[]);
        let rev = revision(&r);
        run(&mut r, "studio.scene.pivot_centre", &[]);
        assert_eq!(codes(&r), Vec::<String>::new(), "{test}");
        assert_eq!(revision(&r), rev + 1, "{test}: one step");
        close(pivot(&r).unwrap(), centre, 1e-9);
        stayed(&r);
        run(&mut r, "studio.scene.pivot_primary", &[]);
        assert_eq!(codes(&r), Vec::<String>::new(), "{test}");
        close(pivot(&r).unwrap(), before[0].w_axis.truncate(), 1e-9);
        stayed(&r);
        // The primary part is not turned in its group, so the group's turn keeps its text.
        let turn = "rotation: [0.0, 0.3826834323650898, 0.0, 0.9238795325112867]";
        assert_eq!(r.scene_text().contains(turn), scene.contains(turn));
        assert_eq!(
            r.scene_text().matches("rotation").count(),
            scene.matches("rotation").count()
        );
        undo(&mut r);
        undo(&mut r);
        assert_eq!(r.scene_text(), scene, "{test}");
    }
}

/// An edited pivot is shown where it is in centre mode too, and the vertex snap puts it on a
/// corner, of the group's own parts as well.
#[test]
fn an_edited_pivot_snaps_to_a_vertex_of_its_group() {
    let mut r = rig("gr4-vertex");
    r.click_row("ent_outer", &[]);
    run(&mut r, "viewport.pivot.toggle", &[]);
    close(pivot(&r).unwrap(), Vec3::new(0.0, 1.5, 0.0), NEAR);
    run(&mut r, "studio.scene.edit_pivot", &[]);
    assert_eq!(pivot(&r), Some(Vec3::new(0.0, 0.0, 1.0)));
    let before = world(&r, "ent_lefta");
    let corner = LEFT + Vec3::new(0.5, 0.5, 0.5);
    let view = view_rect(&r);
    let at = |p: Vec3| {
        let (x, y) = screen(&r, p);
        let local = [x - f64::from(view.x), y - f64::from(view.y)];
        Value::List(local.map(Value::Float).to_vec())
    };
    let args = [("from", at(corner)), ("to", at(corner))];
    run(&mut r, SNAP_VERTEX, &args);
    assert_eq!(codes(&r), Vec::<String>::new());
    close(pivot(&r).unwrap(), corner, 1e-9);
    assert!(world(&r, "ent_lefta").abs_diff_eq(before, NEAR));
}

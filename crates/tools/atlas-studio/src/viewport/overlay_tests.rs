//! The ground grid with its horizon, the selection outline and the first view of a small scene.

#![expect(
    clippy::float_cmp,
    reason = "the expected values are exact by construction"
)]

use atlas_math::Vec3;
use atlas_project::ComponentTypes;

use super::axes::{axis_balls, AXES_SIZE, BALL_SIZE};
use super::bridge_tests::SCENE;
use super::camera::{Projection, ShadingMode, ViewportCamera};
use super::gizmo::Axis;
use super::overlay::{
    drop_lines, grid_for, ground_lines, marks, LineKind, Mark, Marked, HOVER, OUTLINE, SELECTION,
};
use super::state::ViewState;
use crate::project::Project;
use crate::studio_support::Folder;

fn open(test: &str, scene: &str) -> (Folder, Project) {
    let dir = Folder::project(test, scene);
    let project = Project::open(dir.path(), ComponentTypes::default()).unwrap();
    (dir, project)
}

#[test]
fn viewport_draws_the_horizon_as_one_line_across_the_view() {
    // A lit view draws the sky, which has its own horizon, and a parallel view has none.
    assert!(ground_lines(&ViewportCamera::default()).is_empty());
    let mut camera = ViewportCamera {
        shading: ShadingMode::Unlit,
        ..ViewportCamera::default()
    };
    camera.set_projection(Projection::Orthographic);
    assert!(ground_lines(&camera).is_empty());
    camera.set_projection(Projection::Perspective);
    let lines = ground_lines(&camera);
    let horizon: Vec<_> = lines
        .iter()
        .filter(|l| l.kind == LineKind::Horizon)
        .collect();
    assert_eq!(horizon.len(), 1);
    let h = horizon[0];
    let eye = camera.eye();
    assert_eq!(h.from.y, eye.y);
    assert_eq!(h.to.y, eye.y);
    let (right, _, forward) = camera.axes();
    let mid = (h.from + h.to) * 0.5;
    assert!((mid - eye).dot(forward) > camera.clip().1 * 0.1);
    assert!((h.to - h.from).normalize().dot(right).abs() > 0.999);
}

#[test]
fn selection_is_outlined_by_the_pass_in_drawing_order_not_by_lines() {
    let (_dir, project) = open("overlay-outline", SCENE);
    let mut view = ViewState::default();
    view.sync(project.scene(), &[]);
    assert!(marks(&view).is_empty());
    view.sync(project.scene(), &["ent_crate".to_owned()]);
    let only = |entity: &str, mark| Marked {
        entity: entity.to_owned(),
        mark,
    };
    assert_eq!(marks(&view), [only("ent_crate", Mark::Primary)]);
    // No line of the selection: the horizon is the only line without a lifted pivot.
    let lines = ground_lines(view.camera());
    assert!(lines.iter().all(|l| l.kind == LineKind::Horizon));
    // Two selected: the last one is primary unless the selection says otherwise; the hovered
    // entity comes first (the primary is drawn over everything).
    let both = ["ent_crate".to_owned(), "ent_sphere".to_owned()];
    view.sync(project.scene(), &both);
    view.set_hovered(Some("ent_lever"));
    assert_eq!(
        marks(&view),
        [
            only("ent_lever", Mark::Hover),
            only("ent_crate", Mark::Secondary),
            only("ent_sphere", Mark::Primary)
        ]
    );
    view.set_primary(Some("ent_crate"));
    view.set_hovered(Some("ent_crate"));
    assert_eq!(
        marks(&view),
        [
            only("ent_sphere", Mark::Secondary),
            only("ent_crate", Mark::Primary)
        ],
        "a hovered selected entity keeps its selection mark"
    );
    // The tokens of studio-visual-language 5.5, in linear light.
    assert_eq!(Mark::Primary.color(), SELECTION);
    assert_eq!(Mark::Hover.color(), HOVER);
    assert_eq!(OUTLINE[..3], SELECTION);
}

#[test]
fn a_small_scene_is_framed_from_a_sensible_distance() {
    let scene = "//! atlas scene 1\n{\n  entities: [\n    { id: \"ent_small\", name: \"A\" },\n  ],\n  relations: [],\n}\n";
    let (_dir, project) = open("overlay-small", scene);
    let mut view = ViewState::default();
    view.sync(project.scene(), &[]);
    assert!(view.camera().distance >= 6.0, "{}", view.camera().distance);
}

#[test]
fn selected_off_ground_entity_gets_drop_line_and_ring() {
    let mut view = ViewState::default();
    // Nothing selected, or standing on the ground: no marker.
    assert!(drop_lines(&view).is_empty());
    view.gizmo_op(|g| g.pivot = Some(Vec3::new(1.0, 0.0, 2.0)));
    assert!(drop_lines(&view).is_empty());
    view.gizmo_op(|g| g.pivot = Some(Vec3::new(1.0, 3.0, 2.0)));
    let lines = drop_lines(&view);
    assert!(lines
        .iter()
        .all(|l| l.kind == LineKind::Drop && l.color == OUTLINE));
    // A dashed vertical from the pivot to the ground: several pieces, all on the vertical.
    let vertical: Vec<_> = lines
        .iter()
        .filter(|l| l.from.x == 1.0 && l.to.x == 1.0 && l.from.z == 2.0 && l.to.z == 2.0)
        .collect();
    assert!(vertical.len() >= 4, "{}", vertical.len());
    let top = vertical
        .iter()
        .fold(f64::MIN, |m, l| m.max(l.from.y).max(l.to.y));
    let bottom = vertical
        .iter()
        .fold(f64::MAX, |m, l| m.min(l.from.y).min(l.to.y));
    assert!(
        (top - 3.0).abs() < 1e-9 && bottom.abs() < 1e-9,
        "{top} {bottom}"
    );
    let gap = vertical[1].from.y.min(vertical[1].to.y) - vertical[0].from.y.max(vertical[0].to.y);
    assert!(gap.abs() > 1e-6, "dashes have gaps");
    // A ring of 0.25 m on the ground around the foot.
    let ring: Vec<_> = lines
        .iter()
        .filter(|l| l.from.y == 0.0 && l.to.y == 0.0)
        .collect();
    assert!(ring.len() >= 16);
    for l in &ring {
        for p in [l.from, l.to] {
            let r = (p.x - 1.0).hypot(p.z - 2.0);
            assert!((r - 0.25).abs() < 1e-9, "{r}");
        }
    }
}

#[test]
fn the_grid_is_a_pass_not_lines_and_the_ground_has_no_slab() {
    let lines = ground_lines(&ViewportCamera::default());
    assert!(lines.iter().all(|l| l.kind == LineKind::Horizon));
    // The levels follow the distance like the renderer's: ten times wider per ten times farther.
    let at = |camera: ViewportCamera| grid_for(&camera, None);
    let near = at(ViewportCamera {
        distance: 3.0,
        ..ViewportCamera::default()
    });
    let far = at(ViewportCamera {
        distance: 300.0,
        ..ViewportCamera::default()
    });
    assert!((far.step / near.step - 100.0).abs() < 1e-9);
    // The axis colours are the viewport tokens #e5534b and #4f8fe0.
    assert!(near.x_axis[0] > near.x_axis[2] && near.z_axis[2] > near.z_axis[0]);
    assert!(near.fade_distance > far.step);
    // Strongest round what the camera looks at, or round the selection.
    let camera = ViewportCamera {
        target: Vec3::new(1.0, 2.0, 3.0),
        ..ViewportCamera::default()
    };
    let focus = |pivot| grid_for(&camera, pivot).focus.unwrap();
    assert_eq!(focus(None).0, camera.target);
    assert_eq!(focus(Some(Vec3::X)).0, Vec3::X);
    assert!(focus(None).1 > 0.0 && focus(None).1 < camera.distance);
}

#[test]
fn an_orthographic_grid_follows_what_is_shown() {
    let lens = ViewportCamera::default();
    let mut flat = lens;
    flat.set_projection(Projection::Orthographic);
    let (a, b) = (grid_for(&lens, None), grid_for(&flat, None));
    assert_eq!((a.step, a.fade_distance), (b.step, b.fade_distance));
    // The fade reaches past the target.
    assert!(b.fade_distance > flat.distance, "{}", b.fade_distance);
}

#[test]
fn axis_balls_follow_the_camera_and_the_nearest_is_drawn_last() {
    let mut c = ViewportCamera::default();
    // The home view looks across x and z from above: y up, x to the right, z to the left (the
    // canvas's gizmo).
    let balls = axis_balls(&c);
    let at = |axis: Axis| balls.iter().find(|b| b.0 == axis).unwrap().1;
    let middle = (AXES_SIZE - BALL_SIZE) / 2.0;
    assert!(at(Axis::Y)[1] < middle - 20.0 && (at(Axis::Y)[0] - middle).abs() < 0.5);
    assert!(at(Axis::X)[0] > middle + 10.0 && at(Axis::Z)[0] < middle - 10.0);
    for b in &balls {
        assert!(b.1[0] >= 0.0 && b.1[1] >= 0.0 && b.1[0] + BALL_SIZE <= AXES_SIZE);
    }
    // Looking down x: the x ball sits in the middle, in front, so it is drawn last.
    c.align(Axis::X);
    let balls = axis_balls(&c);
    assert_eq!(balls[2].0, Axis::X);
    assert!((balls[2].1[0] - middle).abs() < 0.5 && (balls[2].1[1] - middle).abs() < 0.5);
}

#[test]
fn stats_counts_keep_at_most_four_figures() {
    use super::overlay::compact;
    let cases = [
        (0, "0"),
        (999, "999"),
        (1000, "1.0k"),
        (12_345, "12.3k"),
        (999_949, "999.9k"),
        (999_950, "1.0M"),
        (1_234_567, "1.2M"),
        (4_000_000_000, "4.0G"),
    ];
    for (n, want) in cases {
        assert_eq!(compact(n), want, "{n}");
    }
}

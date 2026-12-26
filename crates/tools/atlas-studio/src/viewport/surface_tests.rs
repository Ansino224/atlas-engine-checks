//! Placing the selection on what is around it (studio-ux-v2 TT-5): `Ctrl+Shift` during a move
//! drag rests the selection's bounds on the surface under the pointer (turned to its normal when
//! asked), `V` joins the nearest vertex of the selection to the nearest vertex under the pointer,
//! `PageDown` drops the selection onto the first surface below it, a group as one and in one
//! undo step; and a seeded property test of the resting law.

use atlas_math::{Pcg32, Quat, Vec3};
use atlas_platform::{Key as PKey, PlatformEvent};
use atlas_reflect::Value;

use super::gizmo_panel_tests::{at, local, mouse, pivot, screen};
use super::surface::{rest, PlaceMode, DROP_TO_FLOOR, SNAP_ALIGN, SNAP_VERTEX};
use crate::project::obj;
use crate::session::ThemeChoice;
use crate::strings::Lang;
use crate::studio_support::{key, Rig, CTRL, SHIFT};

/// A floor (top at y = 0), a slope turned 20 degrees about z, a shelf (top at y = 1.1), a cube
/// above the shelf and a block above the floor.
const PLACES: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_floor\", name: \"Floor\", transform: { position: [0.0, -0.1, 0.0] },
      Look: { r: 0.3, g: 0.35, b: 0.4, sx: 20.0, sy: 0.2, sz: 20.0 } },
    { id: \"ent_slope\", name: \"Slope\", transform: { position: [4.0, 1.0, 0.0],
        rotation: [0.0, 0.0, 0.17364817766693033, 0.984807753012208] },
      Look: { r: 0.5, g: 0.5, b: 0.5, sx: 4.0, sy: 0.4, sz: 3.0 } },
    { id: \"ent_shelf\", name: \"Shelf\", transform: { position: [-3.0, 1.0, 2.0] },
      Look: { r: 0.6, g: 0.4, b: 0.2, sx: 2.0, sy: 0.2, sz: 2.0 } },
    { id: \"ent_crate\", name: \"Cube\", transform: { position: [-3.0, 3.0, 2.2] },
      Look: { r: 0.2, g: 0.4, b: 0.6, sx: 1.0, sy: 1.0, sz: 1.0 } },
    { id: \"ent_block\", name: \"Block\", transform: { position: [-6.0, 2.0, -2.0] },
      Look: { r: 0.2, g: 0.6, b: 0.4, sx: 1.0, sy: 1.0, sz: 1.0 } },
  ],
}
";

/// The slope's turn: 20 degrees about z.
fn slope_turn() -> Quat {
    Quat::from_rotation_z(20f64.to_radians())
}

/// A point of the slope's top face, off the diagonal its two triangles share.
fn on_slope() -> Vec3 {
    Vec3::new(4.0, 1.0, 0.0) + slope_turn() * Vec3::new(0.7, 0.2, 0.4)
}

/// A rig on `PLACES` with `id` selected by a click in the view (which focuses it).
fn places(test: &str, id: &str) -> Rig {
    let mut r = Rig::with(test, PLACES, (1280, 720), Lang::En, ThemeChoice::Dark);
    click_in_view(&mut r, id, &[]);
    assert_eq!(r.selected(), [id]);
    r
}

fn click_in_view(r: &mut Rig, id: &str, held: &[PKey]) {
    let p = screen(r, local(r, id).translation);
    let mut ev: Vec<PlatformEvent> = held.iter().map(|k| key(*k, true)).collect();
    ev.extend([at(p.0, p.1), mouse(true), mouse(false)]);
    ev.extend(held.iter().map(|k| key(*k, false)));
    r.events(&ev);
}

/// Presses the move centre, moves to the picture of `to` in steps with `held` down; the button
/// stays held.
fn hold_centre(r: &mut Rig, to: Vec3, held: &[PKey]) {
    let to = screen(r, to);
    let from = screen(r, pivot(r));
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
}

fn release(r: &mut Rig, held: &[PKey]) {
    let mut ev = vec![mouse(false)];
    ev.extend(held.iter().map(|k| key(*k, false)));
    r.events(&ev);
}

/// The world corners of a unit cube entity with no parent.
fn cube_corners(r: &Rig, id: &str) -> Vec<Vec3> {
    let t = local(r, id);
    (0..8)
        .map(|i| {
            let s = |bit: usize| if i & bit == 0 { -0.5 } else { 0.5 };
            t.translation + t.rotation * (t.scale * Vec3::new(s(1), s(2), s(4)))
        })
        .collect()
}

fn lowest_along(corners: &[Vec3], n: Vec3) -> f64 {
    corners
        .iter()
        .map(|c| c.dot(n))
        .fold(f64::INFINITY, f64::min)
}

fn command(r: &mut Rig, id: &str, args: Value) {
    r.s.app_mut().shared_mut().run(id, args).expect("queued");
    // The shell takes queued commands while it handles input.
    r.events(&[at(1.0, 1.0)]);
}

#[test]
fn surface_snap_rests_bounds_on_the_hit() {
    let mut r = places("tt5-surface", "ent_crate");
    let p = on_slope();
    let n = slope_turn() * Vec3::Y;
    let held = [CTRL, SHIFT];
    hold_centre(&mut r, p, &held);
    let hud = r.studio().shared().view.hud().cloned().expect("a readout");
    assert_eq!(hud.place, Some(PlaceMode::Surface), "the readout names it");
    release(&mut r, &held);
    let t = local(&r, "ent_crate");
    assert_eq!(t.rotation, Quat::IDENTITY, "no turn unless asked");
    // The bounds touch the slope's plane, from above.
    let low = lowest_along(&cube_corners(&r, "ent_crate"), n);
    assert!((low - p.dot(n)).abs() < 1e-4, "{low} {}", p.dot(n));
    // The centre stands over the hit, along the normal.
    let over = t.translation - n * (t.translation - p).dot(n);
    assert!((over - p).length() < 1e-3, "{over:?} {p:?}");
    // On the floor the bottom rests on y = 0, centred on the hit.
    let floor = Vec3::new(1.0, 0.0, 3.0);
    hold_centre(&mut r, floor, &held);
    release(&mut r, &held);
    let t = local(&r, "ent_crate").translation;
    assert!((t - Vec3::new(1.0, 0.5, 3.0)).length() < 1e-3, "{t:?}");
    assert!((t.y - 0.5).abs() < 1e-9, "exactly on the floor: {t:?}");
}

#[test]
fn surface_snap_aligns_to_normal_when_asked() {
    let mut r = places("tt5-align", "ent_crate");
    command(&mut r, SNAP_ALIGN, obj(&[]));
    assert!(r.studio().shared().view.snap().align, "the option is on");
    let p = on_slope();
    let n = slope_turn() * Vec3::Y;
    let held = [CTRL, SHIFT];
    hold_centre(&mut r, p, &held);
    release(&mut r, &held);
    let t = local(&r, "ent_crate");
    let up = t.rotation * Vec3::Y;
    assert!((up - n).length() < 1e-9, "{up:?} {n:?}");
    let low = lowest_along(&cube_corners(&r, "ent_crate"), n);
    assert!((low - p.dot(n)).abs() < 1e-4, "{low} {}", p.dot(n));
    // Asked again: the option is off.
    command(&mut r, SNAP_ALIGN, obj(&[]));
    assert!(!r.studio().shared().view.snap().align);
}

#[test]
fn vertex_snap_joins_nearest_vertices() {
    let mut r = places("tt5-vertex", "ent_block");
    let shelf = r.studio().shared().view.draw.of("ent_shelf")[0].matrix;
    let corner = shelf.transform_point3(Vec3::new(0.5, 0.5, 0.5));
    let held = [PKey::Char('V')];
    hold_centre(&mut r, corner, &held);
    let hud = r.studio().shared().view.hud().cloned().expect("a readout");
    assert_eq!(hud.place, Some(PlaceMode::Vertex), "the readout names it");
    release(&mut r, &held);
    let joined = cube_corners(&r, "ent_block")
        .into_iter()
        .map(|c| (c - corner).length())
        .fold(f64::INFINITY, f64::min);
    assert!(
        joined < 1e-9,
        "a corner of the block is on the shelf's: {joined}"
    );
    // An agent joins the same way: from a point of the view to another.
    let t = local(&r, "ent_block").translation;
    let block_corner = t + Vec3::new(-0.5, -0.5, -0.5);
    let floor = r.studio().shared().view.draw.of("ent_floor")[0].matrix;
    let target = floor.transform_point3(Vec3::new(-0.5, 0.5, -0.5));
    let rect = super::gizmo_panel_tests::view_rect(&r);
    let local_px = |q: (f64, f64)| {
        Value::List(vec![
            Value::Float(q.0 - f64::from(rect.x)),
            Value::Float(q.1 - f64::from(rect.y)),
        ])
    };
    let args = obj(&[
        ("from", local_px(screen(&r, block_corner))),
        ("to", local_px(screen(&r, target))),
    ]);
    command(&mut r, SNAP_VERTEX, args);
    let joined = cube_corners(&r, "ent_block")
        .into_iter()
        .map(|c| (c - target).length())
        .fold(f64::INFINITY, f64::min);
    assert!(joined < 1e-9, "{joined}");
}

#[test]
fn drop_to_floor_finds_the_first_surface_below() {
    let mut r = places("tt5-drop", "ent_crate");
    r.key(PKey::PageDown, &[]);
    // The shelf is the first surface under the cube, not the floor.
    let t = local(&r, "ent_crate").translation;
    assert!((t - Vec3::new(-3.0, 1.6, 2.2)).length() < 1e-9, "{t:?}");
    // Again: it already rests there.
    r.key(PKey::PageDown, &[]);
    let again = local(&r, "ent_crate").translation;
    assert!((again - t).length() < 1e-9, "{again:?}");
    click_in_view(&mut r, "ent_block", &[]);
    r.key(PKey::PageDown, &[]);
    let t = local(&r, "ent_block").translation;
    assert!((t - Vec3::new(-6.0, 0.5, -2.0)).length() < 1e-9, "{t:?}");
}

#[test]
fn a_group_drops_as_one_and_is_one_undo_step() {
    let mut r = places("tt5-drop-group", "ent_crate");
    r.click_row("ent_block", &[CTRL]);
    assert_eq!(r.selected(), ["ent_crate", "ent_block"]);
    command(&mut r, DROP_TO_FLOOR, obj(&[]));
    // The cube meets the shelf after 1.4 m; the block falls the same 1.4 m, not to the floor.
    let cube = local(&r, "ent_crate").translation;
    let block = local(&r, "ent_block").translation;
    assert!(
        (cube - Vec3::new(-3.0, 1.6, 2.2)).length() < 1e-9,
        "{cube:?}"
    );
    assert!(
        (block - Vec3::new(-6.0, 0.6, -2.0)).length() < 1e-9,
        "{block:?}"
    );
    r.key(PKey::Char('Z'), &[CTRL]);
    assert_eq!(
        local(&r, "ent_crate").translation,
        Vec3::new(-3.0, 3.0, 2.2)
    );
    assert_eq!(
        local(&r, "ent_block").translation,
        Vec3::new(-6.0, 2.0, -2.0)
    );
}

/// A unit vector from the generator.
fn direction(rng: &mut Pcg32) -> Vec3 {
    loop {
        let v = Vec3::new(
            rng.next_f64() * 2.0 - 1.0,
            rng.next_f64() * 2.0 - 1.0,
            rng.next_f64() * 2.0 - 1.0,
        );
        if v.length() > 0.1 && v.length() <= 1.0 {
            return v.normalize();
        }
    }
}

#[test]
fn a_rested_box_touches_the_plane_and_stands_over_the_point() {
    let mut rng = Pcg32::new(0x7735, 5);
    for _ in 0..200 {
        let turn = Quat::from_axis_angle(direction(&mut rng), rng.next_f64() * 6.0);
        let half = Vec3::new(
            0.1 + rng.next_f64() * 3.0,
            0.1 + rng.next_f64() * 3.0,
            0.1 + rng.next_f64() * 3.0,
        );
        let centre = direction(&mut rng) * (rng.next_f64() * 20.0);
        let corners: Vec<Vec3> = (0..8)
            .map(|i| {
                let s = |bit: usize| if i & bit == 0 { -1.0 } else { 1.0 };
                centre + turn * (half * Vec3::new(s(1), s(2), s(4)))
            })
            .collect();
        let (point, normal) = (direction(&mut rng) * 10.0, direction(&mut rng));
        let up = (rng.next_f64() < 0.5).then(|| direction(&mut rng));
        let placed = rest(&corners, point, normal, up);
        let moved: Vec<Vec3> = corners.iter().map(|c| placed.apply(*c)).collect();
        let low = lowest_along(&moved, normal);
        assert!((low - point.dot(normal)).abs() < 1e-9, "{low}");
        let about = placed.apply(placed.about);
        let off = about - normal * (about - point).dot(normal);
        assert!((off - point).length() < 1e-9, "{off:?} {point:?}");
        if let Some(u) = up {
            assert!((placed.turn * u - normal).length() < 1e-9);
        }
    }
}

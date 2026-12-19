//! The select tool, box selection, handle hover and the gizmo size (studio-ux-v2 TT-6, section 4
//! items 12 to 14): `Q` shows no handles, a left drag that does not start on a handle draws a box
//! and selects what it covers (`Shift` adds, `Ctrl` removes), the handle under the pointer takes
//! the hover colour before a press, and the person's gizmo size scales the handles.

#![expect(
    clippy::float_cmp,
    reason = "the hover colour is the token copied, exact by construction"
)]
#![expect(clippy::many_single_char_names, reason = "screen and box maths")]

use atlas_math::Vec3;
use atlas_platform::{Key as PKey, PlatformEvent};
use atlas_ui::layout::{PhysRect, Rect};

use super::composite::fake_view;

use super::gizmo::{handle_size, project, solids, Axis, GizmoState, Handle, Tool};
use super::gizmo_panel_tests::{at, camera, local, mouse, on, revision, rig, view_rect};
use super::overlay::HOVER;
use super::panel::{view_node, ID, MARQUEE};
use super::pick::bounds_of;
use crate::history::settings;
use crate::studio_support::{key, Rig, CTRL};

fn gizmo(r: &Rig) -> GizmoState {
    *r.studio().shared().view.gizmo()
}

fn sorted(r: &Rig) -> Vec<String> {
    let mut ids = r.selected();
    ids.sort();
    ids
}

/// The window rectangle around the drawn boxes of `ids`, `pad` pixels larger on every side.
fn screen_box(r: &Rig, ids: &[&str], pad: f64) -> ((f64, f64), (f64, f64)) {
    let view = &r.studio().shared().view;
    let items = ids.iter().flat_map(|id| view.draw.of(id));
    let b = bounds_of(items, &view.meshes).expect("drawn");
    let rect = view_rect(r);
    let (w, h) = (f64::from(rect.w), f64::from(rect.h));
    let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
    for i in 0..8 {
        let pick = |bit: usize, a: f64, z: f64| if i & bit == 0 { a } else { z };
        let p = Vec3::new(
            pick(1, b.min.x, b.max.x),
            pick(2, b.min.y, b.max.y),
            pick(4, b.min.z, b.max.z),
        );
        let s = project(&camera(r), p, w, h).expect("in front");
        for k in 0..2 {
            lo[k] = lo[k].min(s[k]);
            hi[k] = hi[k].max(s[k]);
        }
    }
    let (x, y) = (f64::from(rect.x), f64::from(rect.y));
    (
        (x + lo[0] - pad, y + lo[1] - pad),
        (x + hi[0] + pad, y + hi[1] + pad),
    )
}

/// Presses at `from` and moves to `to` in three steps, with `held` keys down; no release.
fn hold(r: &mut Rig, from: (f64, f64), to: (f64, f64), held: &[PKey]) {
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

fn box_drag(r: &mut Rig, from: (f64, f64), to: (f64, f64), held: &[PKey]) {
    hold(r, from, to, held);
    release(r, held);
}

/// The box drawn over the picture, in window pixels.
fn marquee(r: &Rig) -> Option<Rect> {
    let content = r.panel(ID)?;
    let view = view_node(r.tree(), content)?;
    let node = r.under(view, &[MARQUEE])?;
    r.tree().layout_abs_rect(node)
}

fn rgb(c: [f32; 4]) -> [f32; 3] {
    [c[0], c[1], c[2]]
}

#[test]
fn select_tool_draws_no_handles() {
    let mut r = rig("tt6-select");
    let arrow = on(&r, Axis::Y, 0.6);
    let before = local(&r, "ent_sphere");
    let rev = revision(&r);
    r.key(PKey::Char('Q'), &[]);
    assert_eq!(gizmo(&r).tool, Tool::Select);
    assert!(solids(&camera(&r), &gizmo(&r), 720.0).is_empty());
    // The toolbar row shows the tool beside move, rotate and scale.
    assert!(r.toolbar_node("select").is_some(), "a select button");
    // `W` brings the handles back, `Q` takes them away again.
    r.key(PKey::Char('W'), &[]);
    assert_eq!(gizmo(&r).tool, Tool::Move);
    assert!(!solids(&camera(&r), &gizmo(&r), 720.0).is_empty());
    r.key(PKey::Char('Q'), &[]);
    // Where the Y arrow was there is no handle: no hover, and a drag moves nothing.
    r.events(&[at(arrow.0, arrow.1)]);
    assert_eq!(gizmo(&r).hover, None);
    box_drag(&mut r, arrow, (arrow.0 + 30.0, arrow.1 - 80.0), &[]);
    assert_eq!(local(&r, "ent_sphere"), before);
    assert_eq!(revision(&r), rev);
}

#[test]
fn box_selection_selects_covered_entities() {
    let mut r = rig("tt6-box");
    assert_eq!(r.selected(), ["ent_sphere"]);
    let (lo, hi) = screen_box(&r, &["ent_crate", "ent_lever"], 6.0);
    hold(&mut r, lo, hi, &[]);
    // While the button is held the box is drawn from the press to the pointer, and the
    // selection waits for the release.
    let mark = marquee(&r).expect("a box while dragging");
    assert!((f64::from(mark.x) - lo.0).abs() < 1.0, "{mark:?} {lo:?}");
    assert!((f64::from(mark.y) - lo.1).abs() < 1.0, "{mark:?} {lo:?}");
    assert!(
        (f64::from(mark.x + mark.w) - hi.0).abs() < 1.0,
        "{mark:?} {hi:?}"
    );
    assert!(
        (f64::from(mark.y + mark.h) - hi.1).abs() < 1.0,
        "{mark:?} {hi:?}"
    );
    assert_eq!(r.selected(), ["ent_sphere"]);
    release(&mut r, &[]);
    assert!(marquee(&r).is_none(), "the box goes with the release");
    // What the box covers wholly: the crate and its arm, not the ground under them.
    assert_eq!(sorted(&r), ["ent_crate", "ent_lever"]);
    // A plain box over empty sky (under the view bar) selects nothing.
    let v = view_rect(&r);
    let sky = (f64::from(v.x) + 10.0, f64::from(v.y) + 50.0);
    box_drag(&mut r, sky, (sky.0 + 50.0, sky.1 + 30.0), &[]);
    assert!(r.selected().is_empty());
    // Dragged the other way (bottom right to top left) it selects the same (nothing is
    // selected, so no gizmo stands where the drag starts).
    box_drag(&mut r, hi, lo, &[]);
    assert_eq!(sorted(&r), ["ent_crate", "ent_lever"]);
}

#[test]
fn box_selection_matches_its_golden() {
    let mut r = rig("tt6-golden");
    let (lo, hi) = screen_box(&r, &["ent_crate", "ent_lever"], 6.0);
    hold(&mut r, lo, hi, &[]);
    let png = crate::cli::picture(&r.s, Some(super::composite::fake_view)).unwrap();
    crate::tests::golden("studio_box_select_en_dark", &png);
}

#[test]
fn shift_box_adds_and_ctrl_box_removes() {
    let mut r = rig("tt6-modifiers");
    let (lo, hi) = screen_box(&r, &["ent_crate"], 4.0);
    box_drag(&mut r, lo, hi, &[PKey::Shift]);
    assert_eq!(sorted(&r), ["ent_crate", "ent_sphere"]);
    let (lo, hi) = screen_box(&r, &["ent_sphere"], 4.0);
    box_drag(&mut r, lo, hi, &[CTRL]);
    assert_eq!(r.selected(), ["ent_crate"]);
    // Ctrl over what is not selected changes nothing; a plain box replaces.
    box_drag(&mut r, lo, hi, &[CTRL]);
    assert_eq!(r.selected(), ["ent_crate"]);
    box_drag(&mut r, lo, hi, &[]);
    assert_eq!(r.selected(), ["ent_sphere"]);
}

#[test]
fn handle_hover_before_press() {
    let mut r = rig("tt6-hover");
    let p = on(&r, Axis::Y, 0.6);
    r.events(&[at(p.0, p.1)]);
    let g = gizmo(&r);
    assert_eq!(g.hover, Some(Handle::Axis(Axis::Y)));
    assert_eq!(g.active, None, "no button is down");
    let tris = solids(&camera(&r), &g, f64::from(view_rect(&r).h));
    let color = |h: Handle| tris.iter().find(|t| t.handle == h).expect("drawn").color;
    assert_eq!(rgb(color(Handle::Axis(Axis::Y))), HOVER, "the hover token");
    assert_ne!(rgb(color(Handle::Axis(Axis::X))), HOVER);
    // Off the gizmo nothing is lit.
    let v = view_rect(&r);
    r.events(&[at(f64::from(v.x) + 10.0, f64::from(v.y) + 10.0)]);
    assert_eq!(gizmo(&r).hover, None);
}

#[test]
fn gizmo_size_preference_scales_handles() {
    let mut r = rig("tt6-size");
    let frame = |r: &Rig| gizmo(r).frame().expect("a pivot");
    let base = handle_size(&camera(&r), frame(&r));
    // Beyond the tip of the Y arrow: nothing there at 100 percent (the pick's tolerance is in
    // pixels, so the margin is more than a tenth of a handle in the canvas's smaller view).
    let beyond = on(&r, Axis::Y, 1.15);
    let v = view_rect(&r);
    let away = (f64::from(v.x) + 10.0, f64::from(v.y) + 10.0);
    r.events(&[at(beyond.0, beyond.1)]);
    assert_eq!(gizmo(&r).hover, None);
    let plus = PKey::named("NumpadAdd");
    r.key(plus, &[]);
    r.key(plus, &[]);
    assert!((gizmo(&r).scale - 1.2).abs() < 1e-9, "{}", gizmo(&r).scale);
    let grown = handle_size(&camera(&r), frame(&r));
    assert!((grown / base - 1.2).abs() < 1e-9, "{grown} {base}");
    r.events(&[at(away.0, away.1), at(beyond.0, beyond.1)]);
    assert_eq!(
        gizmo(&r).hover,
        Some(Handle::Axis(Axis::Y)),
        "the arrow reaches"
    );
    // Drawn larger too: the Y arrow's far end is 1.2 handle lengths from the pivot.
    let tris = solids(&camera(&r), &gizmo(&r), f64::from(v.h));
    let reach = tris
        .iter()
        .filter(|t| t.handle == Handle::Axis(Axis::Y))
        .flat_map(|t| [t.a, t.b, t.c])
        .map(|p| (p - frame(&r).at).length())
        .fold(0.0, f64::max);
    assert!((reach / base - 1.2).abs() < 1e-6, "{reach} {base}");
    // The person's layer keeps it.
    assert_eq!(settings::load_gizmo_size(r.dir.path()), 120);
    // The keypad minus goes down to 60 percent and no further.
    let minus = PKey::named("NumpadSubtract");
    for _ in 0..10 {
        r.key(minus, &[]);
    }
    assert!((gizmo(&r).scale - 0.6).abs() < 1e-9, "{}", gizmo(&r).scale);
    assert_eq!(settings::load_gizmo_size(r.dir.path()), 60);
}

/// The `viewport.selection` token and the box's fill alpha (studio-visual-language 5.5).
const BOX_EDGE: [u8; 3] = [0xff, 0x9a, 0x3c];
const BOX_FILL: u8 = 0x2e;

fn px(v: i32) -> u32 {
    u32::try_from(v.max(0)).unwrap()
}

/// The stand-in picture's pixel at window pixel `(x, y)` of `view`.
fn picture(view: PhysRect, x: i32, y: i32) -> [u8; 4] {
    let fake = fake_view(px(view.w), px(view.h));
    let at = usize::try_from(((y - view.y) * view.w + (x - view.x)) * 4).unwrap();
    [fake[at], fake[at + 1], fake[at + 2], fake[at + 3]]
}

fn shown(r: &Rig) -> atlas_ui::paint::Surface {
    crate::cli::composed(&r.s, Some(fake_view)).unwrap()
}

/// The owner's report (2026-12-02): the box of a box selection was "a filled square, brown in
/// tone". It is the selection colour as a thin edge and a faint tint of it over the picture,
/// shown only while the button is held.
#[test]
fn marquee_is_a_translucent_outline_only_while_dragging() {
    let mut r = rig("bug-marquee");
    r.key(PKey::Char('Q'), &[]);
    let view = r.studio().viewport_rect(r.tree()).expect("a viewport");
    // Under the view bar of the top left corner.
    let from = (f64::from(view.x) + 10.0, f64::from(view.y) + 50.0);
    hold(&mut r, from, (from.0 + 80.0, from.1 + 60.0), &[]);
    let mark = marquee(&r).expect("a box while dragging");
    let image = shown(&r);
    let (cx, cy) = (
        (mark.x + mark.w / 2.0) as i32,
        (mark.y + mark.h / 2.0) as i32,
    );
    let inside = image.pixel(px(cx), px(cy));
    let under = picture(view, cx, cy);
    for k in 0..3 {
        let tint = (u32::from(BOX_EDGE[k]) * u32::from(BOX_FILL)
            + u32::from(255 - BOX_FILL) * u32::from(under[k])
            + 127)
            / 255;
        assert!(
            u32::from(inside[k]).abs_diff(tint) <= 2,
            "the inside is the picture tinted: {inside:?}, picture {under:?}"
        );
    }
    let edge = image.pixel(px(mark.x.round() as i32), px(cy));
    assert_eq!(&edge[..3], &BOX_EDGE, "the edge is the selection colour");
    release(&mut r, &[]);
    assert!(marquee(&r).is_none(), "the box goes with the release");
    assert_eq!(
        shown(&r).pixel(px(cx), px(cy)),
        under,
        "nothing stays drawn"
    );
}

/// A mark of the view (here the box dragged past the view's edge) is clipped to the view: it
/// never draws over the panels around it.
#[test]
fn viewport_overlays_never_leave_the_viewport_rect() {
    let mut r = rig("bug-marquee-clip");
    r.key(PKey::Char('Q'), &[]);
    let view = r.studio().viewport_rect(r.tree()).expect("a viewport");
    let left = view.x >= 40;
    let from = if left {
        (f64::from(view.x) + 30.0, f64::from(view.y) + 40.0)
    } else {
        (f64::from(view.x + view.w) - 30.0, f64::from(view.y) + 40.0)
    };
    let to = (
        if left { from.0 - 60.0 } else { from.0 + 60.0 },
        from.1 + 60.0,
    );
    // The box inside the view first: what the pointer was over is the same in both pictures.
    let edge = if left { -25.0 } else { 25.0 };
    hold(&mut r, from, (from.0 + edge, to.1), &[]);
    let before = shown(&r);
    r.events(&[at(to.0, to.1)]);
    let mark = marquee(&r).expect("a box while dragging");
    let image = shown(&r);
    let mut over = 0;
    for y in (mark.y as i32 + 1)..((mark.y + mark.h) as i32 - 1) {
        for x in (mark.x as i32)..((mark.x + mark.w) as i32) {
            let outside = x < view.x || x >= view.x + view.w;
            if outside && image.pixel(px(x), px(y)) != before.pixel(px(x), px(y)) {
                over += 1;
            }
        }
    }
    assert_eq!(over, 0, "{over} pixels of the box drawn outside the view");
    release(&mut r, &[]);
}

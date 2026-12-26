//! Snapping and the readout at the pointer, driven by platform events (studio-ux-v2 TT-2): the
//! strip edits the steps and they are saved in the person's layer, `Y` toggles snap, `Ctrl`
//! inverts it during a drag, and the label at the pointer shows the axis, the delta and the value
//! reached, marked when snapped.

#![expect(
    clippy::float_cmp,
    reason = "the expected values are exact by construction"
)]

use atlas_math::Vec3;
use atlas_platform::{ButtonState, Key as PKey, MouseButton, PlatformEvent};
use atlas_reflect::Value;
use atlas_ui::layout::Rect;

use super::bridge::local_transform;
use super::bridge_tests::SCENE;
use super::camera::ViewportCamera;
use super::gizmo::{handle_size, project, Axis};
use super::panel::{view_node, HUD, ID};
use super::snap::{Snap, StepKind, SNAP_STEP};
use crate::history::settings;
use crate::project::{obj, text};
use crate::session::ThemeChoice;
use crate::strings::Lang;
use crate::studio_support::{key, Rig, CTRL};

/// A rig with the sphere at (2, 1, 0) selected by a click in the view (which focuses it).
fn rig(test: &str) -> Rig {
    let mut r = Rig::with(test, SCENE, (1280, 720), Lang::En, ThemeChoice::Dark);
    let p = screen(&r, Vec3::new(2.0, 1.0, 0.0));
    r.events(&[at(p.0, p.1), mouse(true), mouse(false)]);
    assert_eq!(r.selected(), ["ent_sphere"]);
    r
}

fn view_rect(r: &Rig) -> Rect {
    let content = r.panel(ID).expect("viewport shown");
    let node = view_node(r.tree(), content).expect("view node");
    r.tree().layout_abs_rect(node).expect("laid out")
}

fn camera(r: &Rig) -> ViewportCamera {
    *r.studio().shared().view.camera()
}

fn screen(r: &Rig, p: Vec3) -> (f64, f64) {
    let rect = view_rect(r);
    let l = project(&camera(r), p, f64::from(rect.w), f64::from(rect.h)).unwrap();
    (f64::from(rect.x) + l[0], f64::from(rect.y) + l[1])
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

fn at(x: f64, y: f64) -> PlatformEvent {
    PlatformEvent::MouseMove { x, y }
}

fn pivot(r: &Rig) -> Vec3 {
    r.studio().shared().view.gizmo().pivot.expect("a pivot")
}

fn size(r: &Rig) -> f64 {
    handle_size(&camera(r), pivot(r))
}

/// The start of a drag on the x arrow and the point `metres` further along x.
fn x_span(r: &Rig, metres: f64) -> ((f64, f64), (f64, f64)) {
    let from = screen(r, pivot(r) + Vec3::X * (size(r) * 0.6));
    let to = screen(r, pivot(r) + Vec3::X * (size(r) * 0.6 + metres));
    (from, to)
}

/// Presses at `from` and moves to `to` in three steps with `held` down; the button stays down.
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

/// Releases the button and the `held` keys.
fn release(r: &mut Rig, held: &[PKey]) {
    let mut ev = vec![mouse(false)];
    ev.extend(held.iter().map(|k| key(*k, false)));
    r.events(&ev);
}

fn x_of(r: &Rig) -> f64 {
    let p = r.studio().shared().project.as_ref().unwrap();
    let row = p.scene().unwrap().entity("ent_sphere").unwrap();
    local_transform(
        row.fields
            .iter()
            .find(|(k, _)| k == "transform")
            .map(|(_, v)| v),
    )
    .translation
    .x
}

fn snap(r: &Rig) -> Snap {
    r.studio().shared().view.snap()
}

fn strip(r: &mut Rig, name: &str) {
    let node = r.toolbar_node(name).expect("toolbar button");
    r.click_node(node, &[]);
}

/// The text of the node at `path` under the view node, if it is there.
fn view_text(r: &Rig, path: &[&str]) -> Option<String> {
    let content = r.panel(ID)?;
    let view = view_node(r.tree(), content)?;
    let node = r.under(view, path)?;
    r.tree().text(node).map(str::to_owned)
}

fn has_view_node(r: &Rig, path: &[&str]) -> bool {
    r.panel(ID)
        .and_then(|c| view_node(r.tree(), c))
        .and_then(|v| r.under(v, path))
        .is_some()
}

fn set_step(r: &mut Rig, kind: &str, value: f64) {
    let args = obj(&[("kind", text(kind)), ("value", Value::Float(value))]);
    r.s.app_mut()
        .shared_mut()
        .run(SNAP_STEP, args)
        .expect("queued");
    // The shell takes queued Studio commands while it handles input.
    r.events(&[at(1.0, 1.0)]);
}

#[test]
fn snap_steps_are_editable_and_saved() {
    let mut r = rig("snap-steps");
    assert_eq!(snap(&r), Snap::default());
    assert_eq!(snap(&r).step(StepKind::Move), 0.5);
    // A click on a step takes the next preset.
    strip(&mut r, "snap_move");
    assert_eq!(snap(&r).step(StepKind::Move), 1.0);
    strip(&mut r, "snap_rotate");
    assert_eq!(snap(&r).step(StepKind::Rotate), 45.0);
    // The command sets an exact value.
    set_step(&mut r, "scale", 0.25);
    assert_eq!(snap(&r).step(StepKind::Scale), 0.25);
    // A value outside the range is refused with a diagnostic and changes nothing.
    let before = r.studio().shared().diagnostics.len();
    set_step(&mut r, "move", 0.0);
    assert_eq!(snap(&r).step(StepKind::Move), 1.0);
    assert!(r.studio().shared().diagnostics.len() > before);
    // The steps are in the person's layer of the project, and come back when it opens again.
    let file = r.dir.path().join(settings::USER_FILE);
    let saved = std::fs::read_to_string(&file).expect("the person's layer written");
    assert!(saved.contains("snap"), "{saved}");
    assert_eq!(settings::load_snap(r.dir.path()), snap(&r));
    let dir = r.dir.path().to_path_buf();
    r.s.app_mut().open(&dir).unwrap();
    r.settle();
    assert_eq!(snap(&r).step(StepKind::Move), 1.0);
    assert_eq!(snap(&r).step(StepKind::Rotate), 45.0);
    assert_eq!(snap(&r).step(StepKind::Scale), 0.25);
    // The autosave settings in the same file still read.
    assert!(settings::load(r.dir.path()).1.is_none());
    // A snapped drag uses the step: 1.3 m rounds to 1 m.
    let mut r = rig("snap-steps-drag");
    set_step(&mut r, "move", 1.0);
    let (from, to) = x_span(&r, 1.3);
    hold(&mut r, from, to, &[CTRL]);
    release(&mut r, &[CTRL]);
    assert!((x_of(&r) - 3.0).abs() < 1e-9, "{}", x_of(&r));
}

#[test]
fn ctrl_inverts_snap() {
    let mut r = rig("snap-ctrl");
    assert!(!snap(&r).on);
    r.key(PKey::Char('Y'), &[]);
    assert!(snap(&r).on, "Y turns snap on");
    // Snap on: a plain drag rounds to the half metre.
    let (from, to) = x_span(&r, 1.3);
    hold(&mut r, from, to, &[]);
    release(&mut r, &[]);
    assert_eq!(x_of(&r), 3.5);
    r.key(PKey::Char('Z'), &[CTRL]);
    assert_eq!(x_of(&r), 2.0);
    // Ctrl inverts it: the same drag is free.
    let (from, to) = x_span(&r, 1.3);
    hold(&mut r, from, to, &[CTRL]);
    release(&mut r, &[CTRL]);
    let x = x_of(&r);
    assert!((x - 3.3).abs() < 1e-3, "{x}");
    r.key(PKey::Char('Y'), &[]);
    assert!(!snap(&r).on, "Y again turns it off");
    // The strip's button runs the same command.
    strip(&mut r, "snap");
    assert!(snap(&r).on);
    // The key is a viewport key: pressed in the hierarchy it changes nothing.
    r.click_row("ent_crate", &[]);
    r.key(PKey::Char('Y'), &[]);
    assert!(snap(&r).on);
}

#[test]
fn readout_shows_axis_delta_and_value() {
    let mut r = rig("snap-readout");
    let (from, to) = x_span(&r, 1.0);
    hold(&mut r, from, to, &[]);
    let hud = r.studio().shared().view.hud().cloned().expect("a readout");
    assert_eq!(hud.axis, Some(Axis::X));
    assert_eq!(hud.text, "+1.00 m \u{2192} 3.00");
    assert!(!hud.snapped);
    assert_eq!(view_text(&r, &[HUD, "axis"]).as_deref(), Some("X"));
    assert_eq!(
        view_text(&r, &[HUD, "value"]).as_deref(),
        Some("+1.00 m \u{2192} 3.00")
    );
    assert!(!has_view_node(&r, &[HUD, "snapped"]));
    release(&mut r, &[]);
    assert!(r.studio().shared().view.hud().is_none());
    assert!(!has_view_node(&r, &[HUD]));
}

#[test]
fn readout_marks_a_snapped_value() {
    let mut r = rig("snap-marked");
    let (from, to) = x_span(&r, 1.3);
    hold(&mut r, from, to, &[CTRL]);
    let hud = r.studio().shared().view.hud().cloned().expect("a readout");
    assert!(hud.snapped);
    assert_eq!(hud.text, "+1.50 m \u{2192} 3.50");
    assert!(has_view_node(&r, &[HUD, "snapped"]));
    release(&mut r, &[CTRL]);
}

/// The view node is see-through and every mark declared under it is in the view's layer: a
/// plain node over the picture, never an overlay node (which paints over the menus and outside
/// the view, 2026-12-02).
#[test]
fn every_mark_under_the_view_is_in_its_layer() {
    let mut r = rig("snap-covered");
    let (from, to) = x_span(&r, 1.3);
    hold(&mut r, from, to, &[CTRL]);
    assert!(has_view_node(&r, &[HUD, "snapped"]), "the readout is up");
    let content = r.panel(ID).expect("viewport shown");
    let view = view_node(r.tree(), content).expect("view node");
    let covered = super::composite::out_of_view_layer(r.tree(), view);
    let names: Vec<_> = covered.iter().map(|n| r.tree().key(*n)).collect();
    assert!(covered.is_empty(), "{names:?}");
    release(&mut r, &[CTRL]);
}

#[test]
fn the_readout_matches_its_golden() {
    let mut r = rig("snap-golden");
    let (from, to) = x_span(&r, 1.3);
    hold(&mut r, from, to, &[CTRL]);
    let png = crate::cli::picture(&r.s, Some(super::composite::fake_view)).unwrap();
    crate::tests::golden("viewport_readout_en_dark", &png);
    release(&mut r, &[CTRL]);
}

#[test]
fn snap_settings_round_trip_through_the_persons_layer() {
    let dir = crate::studio_support::Folder::project("snap-file", SCENE);
    assert_eq!(settings::load_snap(dir.path()), Snap::default());
    let s = Snap {
        on: true,
        step_move: 0.25,
        step_rotate: 5.0,
        step_scale: 0.01,
        align: true,
    };
    assert!(settings::save_snap(dir.path(), &s).unwrap());
    assert_eq!(settings::load_snap(dir.path()), s);
    assert!(
        !settings::save_snap(dir.path(), &s).unwrap(),
        "the same settings write nothing"
    );
    // Out of range: refused, the file kept.
    let bad = Snap {
        step_rotate: 0.0,
        ..s
    };
    let e = settings::save_snap(dir.path(), &bad).unwrap_err();
    assert!(e.code().to_string().starts_with("ATL-CFG-"), "{e}");
    assert_eq!(settings::load_snap(dir.path()), s);
    // A person's file that does not read is not overwritten.
    let file = dir.path().join(settings::USER_FILE);
    std::fs::write(&file, "not a config").unwrap();
    assert!(settings::save_snap(dir.path(), &s).is_err());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "not a config");
}

/// L-studio-35: a click on a step of the strip runs the one panel command `viewport.snap.step`
/// with the button's `{ kind }`; the shell dropped a button's arguments before a panel command.
#[test]
fn a_step_button_passes_its_kind_to_the_step_command() {
    use crate::panel::Panel;
    let mut r = rig("snap-button-args");
    strip(&mut r, "snap_scale");
    assert_eq!(snap(&r).step(StepKind::Scale), 0.25);
    assert_eq!(snap(&r).step(StepKind::Move), 0.5, "only the clicked kind");
    strip(&mut r, "snap_rotate");
    assert_eq!(snap(&r).step(StepKind::Rotate), 45.0);
    assert_eq!(snap(&r).step(StepKind::Scale), 0.25);
    // One command for the three steps.
    let ids: Vec<String> = super::panel::Viewport::default()
        .commands()
        .into_iter()
        .map(|s| s.id)
        .collect();
    assert!(ids.iter().any(|i| i == SNAP_STEP), "{ids:?}");
    assert!(!ids.iter().any(|i| i.contains("next")), "{ids:?}");
}

#[test]
fn a_step_click_walks_the_presets_and_wraps() {
    let mut s = Snap::default();
    for want in [1.0, 0.01, 0.1, 0.25, 0.5] {
        s = s.with_step(StepKind::Move, s.next_step(StepKind::Move));
        assert_eq!(s.step(StepKind::Move), want);
    }
    // A value between presets goes to the next one above it.
    let s = Snap::default().with_step(StepKind::Rotate, 20.0);
    assert_eq!(s.next_step(StepKind::Rotate), 45.0);
    assert_eq!(Snap::default().label(StepKind::Move), "0.50 m");
    assert_eq!(Snap::default().label(StepKind::Rotate), "15\u{b0}");
    assert_eq!(Snap::default().label(StepKind::Scale), "0.1");
    assert!(Snap::default().active(true) && !Snap::default().active(false));
    let on = Snap {
        on: true,
        ..Snap::default()
    };
    assert!(!on.active(true) && on.active(false));
}

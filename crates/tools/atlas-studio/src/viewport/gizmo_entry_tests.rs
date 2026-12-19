//! Typed values, axis keys and the keyboard transform of a gizmo drag (studio-ux-v2 TT-3): the
//! value typed is exact, both decimal marks read, `X` `Y` `Z` lock an axis (again: the local
//! one), `Shift` and an axis lock the plane without it, *Grab* follows the pointer without a
//! handle, `Escape` and a right click put the start back, and a drag is one undo step.

#![expect(
    clippy::float_cmp,
    reason = "the expected values are exact by construction"
)]

use atlas_math::Vec3;
use atlas_platform::{Key as PKey, MouseButton};
use atlas_reflect::Value;

use super::gizmo::Axis;
use super::gizmo_panel_tests::{
    at, button, local, mouse, on, revision, rig, screen, trio, TURNED_X,
};
use crate::project::{obj, text};
use crate::studio_support::{Rig, CTRL, SHIFT};

/// The sphere of the rig before any edit.
const START: Vec3 = Vec3::new(2.0, 1.0, 0.0);

/// Takes the X arrow and moves the pointer a little along it, the button still held.
fn hold_x(r: &mut Rig) {
    let (from, away) = (on(r, Axis::X, 0.6), on(r, Axis::X, 0.8));
    r.events(&[at(from.0, from.1), mouse(true)]);
    r.events(&[at(away.0, away.1)]);
    assert!(r.studio().shared().view.hud().is_some(), "a drag is held");
}

/// Presses the keys one after the other.
fn press(r: &mut Rig, keys: &[PKey]) {
    for k in keys {
        r.key(*k, &[]);
    }
}

fn digit(c: char) -> PKey {
    PKey::Char(c)
}

fn hud(r: &Rig) -> Option<String> {
    r.studio().shared().view.hud().map(|h| h.text.clone())
}

fn hud_axis(r: &Rig) -> Option<Axis> {
    r.studio().shared().view.hud().and_then(|h| h.axis)
}

fn at_of(r: &Rig, id: &str) -> Vec3 {
    local(r, id).translation
}

/// Runs a Studio command as an agent would and lets the shell take it, with the pointer staying
/// at `p` (the shell takes queued commands while it handles input).
fn command(r: &mut Rig, id: &str, args: Value, p: (f64, f64)) {
    r.s.app_mut().shared_mut().run(id, args).expect("queued");
    r.events(&[at(p.0, p.1)]);
}

#[test]
fn typed_value_during_drag_is_exact() {
    let mut r = rig("tt3-typed");
    let before = revision(&r);
    hold_x(&mut r);
    press(&mut r, &[digit('2'), PKey::named("Period"), digit('5')]);
    let shown = hud(&r).expect("a readout");
    assert!(
        shown.contains("2.5"),
        "the readout shows the typed text: {shown}"
    );
    // The pointer moving on does not replace the typed value.
    let far = on(&r, Axis::X, 1.5);
    r.events(&[at(far.0, far.1)]);
    press(&mut r, &[PKey::Enter]);
    assert_eq!(at_of(&r, "ent_sphere"), Vec3::new(4.5, 1.0, 0.0));
    assert!(hud(&r).is_none(), "Enter ends the drag");
    // The release after Enter writes nothing more: one undo step.
    r.events(&[mouse(false)]);
    assert_eq!(revision(&r), before + 1);
    r.key(PKey::Char('Z'), &[CTRL]);
    assert_eq!(at_of(&r, "ent_sphere"), START);
}

#[test]
fn comma_and_point_are_the_decimal_mark() {
    let mut r = rig("tt3-comma");
    hold_x(&mut r);
    press(&mut r, &[digit('2'), PKey::named("Comma"), digit('5')]);
    let shown = hud(&r).expect("a readout");
    assert!(
        shown.contains("2,5"),
        "the readout shows the typed text: {shown}"
    );
    // The release confirms like Enter.
    r.events(&[mouse(false)]);
    assert_eq!(at_of(&r, "ent_sphere"), Vec3::new(4.5, 1.0, 0.0));
    // The keypad: its digits and its decimal key (the moved sphere framed again).
    r.key(PKey::Char('F'), &[]);
    r.s.frame(&[], super::navigate::EASE);
    hold_x(&mut r);
    press(
        &mut r,
        &[
            PKey::named("Numpad1"),
            PKey::named("NumpadDecimal"),
            PKey::named("Numpad2"),
            PKey::named("Numpad5"),
            PKey::Enter,
        ],
    );
    r.events(&[mouse(false)]);
    assert_eq!(at_of(&r, "ent_sphere"), Vec3::new(5.75, 1.0, 0.0));
    // A minus from the main block, the keypad or the key right of the full stop (the minus of
    // a Spanish keyboard) turns the sign; Backspace takes the last character back.
    for minus in ["Minus", "NumpadSubtract", "Slash"] {
        let x = at_of(&r, "ent_sphere").x;
        hold_x(&mut r);
        press(
            &mut r,
            &[PKey::named(minus), digit('1'), digit('7'), PKey::Backspace],
        );
        assert!(hud(&r).expect("a readout").contains("-1"), "{minus}");
        press(&mut r, &[PKey::Enter]);
        r.events(&[mouse(false)]);
        assert_eq!(at_of(&r, "ent_sphere").x, x - 1.0, "{minus}");
    }
}

#[test]
fn axis_key_twice_is_local() {
    let mut r = trio("tt3-local");
    let start = at_of(&r, "ent_turned");
    // Once: the world axis (the box's own x points along world -z).
    hold_x(&mut r);
    press(&mut r, &[PKey::Char('X'), digit('1'), PKey::Enter]);
    r.events(&[mouse(false)]);
    assert_eq!(at_of(&r, "ent_turned"), start + Vec3::X);
    // Twice: the entity's own axis.
    let start = at_of(&r, "ent_turned");
    hold_x(&mut r);
    press(
        &mut r,
        &[PKey::Char('X'), PKey::Char('X'), digit('1'), PKey::Enter],
    );
    r.events(&[mouse(false)]);
    let moved = at_of(&r, "ent_turned") - start;
    assert!((moved - TURNED_X).length() < 1e-9, "{moved:?}");
    // A drag on the X arrow locked to Z by its key moves along z, and `Y` during a drag is the
    // Y axis, not the snap switch.
    let start = at_of(&r, "ent_turned");
    let snap = r.studio().shared().view.snap().on;
    hold_x(&mut r);
    press(&mut r, &[PKey::Char('Z')]);
    assert_eq!(hud_axis(&r), Some(Axis::Z));
    press(&mut r, &[PKey::Char('Y')]);
    assert_eq!(hud_axis(&r), Some(Axis::Y));
    assert_eq!(
        r.studio().shared().view.snap().on,
        snap,
        "Y did not toggle snap"
    );
    press(&mut r, &[digit('2'), PKey::Enter]);
    r.events(&[mouse(false)]);
    assert_eq!(at_of(&r, "ent_turned"), start + Vec3::new(0.0, 2.0, 0.0));
    // Three times: free again, back to the arrow taken.
    let start = at_of(&r, "ent_turned");
    hold_x(&mut r);
    // (X: the box's own x is world -z, so a lock kept in local space would show.)
    let x = PKey::Char('X');
    press(&mut r, &[x, x, x, digit('1'), PKey::Enter]);
    r.events(&[mouse(false)]);
    assert_eq!(at_of(&r, "ent_turned"), start + Vec3::X);
}

#[test]
fn shift_axis_locks_the_plane() {
    let mut r = rig("tt3-plane");
    // Shift and Z: the pointer moves the sphere in the plane of x and y only.
    hold_x(&mut r);
    r.key(PKey::Char('Z'), &[SHIFT]);
    assert_eq!(hud_axis(&r), None, "a plane shows no axis letter");
    let p = screen(&r, START);
    r.events(&[at(p.0 + 40.0, p.1 - 60.0)]);
    r.events(&[mouse(false)]);
    let t = at_of(&r, "ent_sphere");
    assert!(t.z.abs() < 1e-9, "{t:?}");
    assert!(
        (t.x - START.x).abs() > 0.05 && (t.y - START.y).abs() > 0.05,
        "{t:?}"
    );
    // Typed: the first value is along x, Tab moves to y.
    let start = at_of(&r, "ent_sphere");
    hold_x(&mut r);
    r.key(PKey::Char('Z'), &[SHIFT]);
    press(&mut r, &[digit('1'), PKey::Tab, digit('2'), PKey::Enter]);
    r.events(&[mouse(false)]);
    assert_eq!(at_of(&r, "ent_sphere"), start + Vec3::new(1.0, 2.0, 0.0));
}

#[test]
fn grab_command_moves_with_the_pointer() {
    let mut r = rig("tt3-grab");
    let before = revision(&r);
    // The pointer over the sphere's origin, no button held.
    let p = screen(&r, START);
    r.events(&[at(p.0, p.1)]);
    command(&mut r, "viewport.grab", Value::Struct(Vec::new()), p);
    r.events(&[at(p.0 + 60.0, p.1 - 30.0)]);
    assert!(hud(&r).is_some(), "the grab shows its readout");
    // A left click confirms; it does not select what is under it.
    r.events(&[mouse(true), mouse(false)]);
    assert_eq!(revision(&r), before + 1);
    assert_eq!(r.selected(), ["ent_sphere"]);
    let s = screen(&r, at_of(&r, "ent_sphere"));
    assert!(
        (s.0 - (p.0 + 60.0)).abs() < 0.5 && (s.1 - (p.1 - 30.0)).abs() < 0.5,
        "{s:?} {p:?}"
    );
    // `G` with the viewport focused starts the same grab; typed with an axis it is exact.
    let start = at_of(&r, "ent_sphere");
    press(
        &mut r,
        &[PKey::Char('G'), PKey::Char('Y'), digit('3'), PKey::Enter],
    );
    assert_eq!(at_of(&r, "ent_sphere"), start + Vec3::new(0.0, 3.0, 0.0));
    // An agent gives the axis and the value with the command: one exact move.
    let start = at_of(&r, "ent_sphere");
    let args = obj(&[("axis", text("z")), ("value", Value::Float(-1.5))]);
    let rest = (p.0 + 60.0, p.1 - 30.0);
    command(&mut r, "viewport.grab", args, rest);
    assert_eq!(at_of(&r, "ent_sphere"), start + Vec3::new(0.0, 0.0, -1.5));
    // Turn and Resize: typed degrees about an axis, and a factor.
    command(
        &mut r,
        "viewport.turn",
        obj(&[("axis", text("y")), ("value", Value::Float(90.0))]),
        rest,
    );
    let q = local(&r, "ent_sphere").rotation;
    assert!(
        (q.y - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-12,
        "{q:?}"
    );
    command(
        &mut r,
        "viewport.resize",
        obj(&[("value", Value::Float(2.0))]),
        rest,
    );
    assert_eq!(local(&r, "ent_sphere").scale, Vec3::splat(2.0));
}

#[test]
fn escape_restores_the_start() {
    let mut r = rig("tt3-escape");
    let before = revision(&r);
    hold_x(&mut r);
    press(&mut r, &[digit('3'), PKey::Escape]);
    assert!(hud(&r).is_none());
    assert_eq!(r.studio().shared().view.gizmo().active, None);
    r.events(&[mouse(false)]);
    assert_eq!(at_of(&r, "ent_sphere"), START);
    assert_eq!(revision(&r), before);
    // The picture is back at the start too.
    let item = &r.studio().shared().view.draw.of("ent_sphere")[0];
    assert!((item.matrix.w_axis.truncate() - START).abs().max_element() < 1e-12);
    // A right click during a held drag cancels it too, and does not orbit.
    let yaw = r.studio().shared().view.camera().yaw;
    hold_x(&mut r);
    r.events(&[button(MouseButton::Right, true)]);
    let p = screen(&r, START);
    r.events(&[at(p.0 + 80.0, p.1)]);
    r.events(&[button(MouseButton::Right, false), mouse(false)]);
    assert_eq!(at_of(&r, "ent_sphere"), START);
    assert_eq!(r.studio().shared().view.camera().yaw, yaw);
    // A keyboard grab: Escape and a right click put the start back.
    for cancel in [None, Some(MouseButton::Right)] {
        r.events(&[at(p.0, p.1)]);
        press(&mut r, &[PKey::Char('G')]);
        r.events(&[at(p.0 + 50.0, p.1 + 20.0)]);
        assert!(hud(&r).is_some());
        match cancel {
            None => press(&mut r, &[PKey::Escape]),
            Some(b) => r.events(&[button(b, true), button(b, false)]),
        }
        assert!(hud(&r).is_none());
        assert_eq!(at_of(&r, "ent_sphere"), START);
    }
    assert_eq!(revision(&r), before);
}

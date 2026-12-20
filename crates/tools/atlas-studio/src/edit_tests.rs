//! The editing package of 2026-11-29 (L-studio-06): drag to reparent in the hierarchy and the
//! "Reparent to..." menu, ranges and units on inspector numbers, the colour picker and the
//! viewport preview of a dragged number. Every edit is one command, one undo step.

use atlas_platform::{ButtonState, Key as PKey, MouseButton, PlatformEvent};
use atlas_reflect::Value;
use atlas_ui::UiNode;

use crate::panels::{hierarchy, inspector};
use crate::session::ThemeChoice;
use crate::strings::Lang;
use crate::studio_support::{Rig, CTRL, SCENE};
use crate::tests::golden;

/// An entity with a transform, a look, a camera and a light.
const PROPS: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_first\", name: \"One\", transform: { position: [1.0, 2.0, 3.0], rotation: [0.0, 0.0, 0.0, 1.0], scale: [1.0, 1.0, 1.0] }, Look: { r: 0.8, g: 0.8, b: 0.8, sx: 1.0, sy: 1.0, sz: 1.0, shape: \"cuboid\" }, Camera: { priority: 1, fov_y: 60.0, near: 0.1, far: 1000.0, ortho_height: 0.0 }, Light: { kind: \"point\", color: [1.0, 1.0, 1.0], intensity: 1000.0, range: 10.0, inner_angle: 30.0, outer_angle: 45.0 } },
    { id: \"ent_second\", name: \"Two\" },
  ],
}
";

fn props(test: &str) -> Rig {
    // Tall enough for every row of the entity at the 28 px rows of the canvas, under the 92 px
    // of the title bar and the toolbar row (CG-1).
    let mut r = Rig::with(test, PROPS, (1280, 1200), Lang::En, ThemeChoice::Dark);
    r.click_row("ent_first", &[]);
    r
}

fn mouse(x: f32, y: f32) -> PlatformEvent {
    PlatformEvent::MouseMove {
        x: f64::from(x),
        y: f64::from(y),
    }
}

fn press(button: MouseButton, pressed: bool) -> PlatformEvent {
    PlatformEvent::MouseButton {
        button,
        state: if pressed {
            ButtonState::Pressed
        } else {
            ButtonState::Released
        },
    }
}

/// Presses at `from`, moves to `to` in `steps` moves and leaves the button down.
fn hold(r: &mut Rig, from: (f32, f32), to: (f32, f32), steps: u32) {
    r.events(&[mouse(from.0, from.1), press(MouseButton::Left, true)]);
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        r.events(&[mouse(
            from.0 + (to.0 - from.0) * t,
            from.1 + (to.1 - from.1) * t,
        )]);
    }
}

fn release(r: &mut Rig) {
    r.events(&[press(MouseButton::Left, false)]);
}

fn parent(r: &Rig, id: &str) -> Option<String> {
    let p = r.studio().shared().project.as_ref().unwrap();
    p.scene().unwrap().entity(id).unwrap().parent.clone()
}

fn name_centre(r: &Rig, id: &str) -> (f32, f32) {
    let row = r.row(id);
    let name = r.under(row, &[hierarchy::NAME]).unwrap_or(row);
    r.centre(name)
}

/// The top edge of a row, a pixel inside it.
fn row_top(r: &Rig, id: &str) -> (f32, f32) {
    let rect = r.tree().layout_abs_rect(r.row(id)).unwrap();
    (rect.x + rect.w / 2.0, rect.y + 1.0)
}

fn drop_marker(r: &Rig, id: &str) -> Option<UiNode> {
    let h = r.panel(hierarchy::ID)?;
    r.under(h, &[hierarchy::LIST, id, hierarchy::DROP])
}

fn undo(r: &mut Rig) {
    r.key(PKey::Char('Z'), &[CTRL]);
}

#[test]
fn drag_reparent_is_one_undo_step() {
    let mut r = Rig::new("drag_reparent");
    let from = name_centre(&r, "ent_gamma");
    let onto = name_centre(&r, "ent_alpha");
    hold(&mut r, from, onto, 6);
    assert!(
        drop_marker(&r, "ent_alpha").is_some(),
        "a marker shows the drop onto the row"
    );
    assert_eq!(
        parent(&r, "ent_gamma"),
        None,
        "nothing is written before the drop"
    );
    release(&mut r);
    assert_eq!(parent(&r, "ent_gamma").as_deref(), Some("ent_alpha"));
    assert!(drop_marker(&r, "ent_alpha").is_none());
    undo(&mut r);
    assert_eq!(parent(&r, "ent_gamma"), None);
    assert_eq!(r.scene_text(), SCENE, "one undo puts the drop back");

    // A drop between two rows makes a sibling of the row below the line.
    let from = name_centre(&r, "ent_gamma");
    let between = row_top(&r, "ent_bravo");
    hold(&mut r, from, between, 6);
    assert!(drop_marker(&r, "ent_bravo").is_some());
    release(&mut r);
    assert_eq!(parent(&r, "ent_gamma").as_deref(), Some("ent_world"));
    undo(&mut r);
    assert_eq!(r.scene_text(), SCENE);
}

#[test]
fn drop_onto_a_descendant_is_refused() {
    let mut r = Rig::new("drop_refused");
    let from = name_centre(&r, "ent_world");
    let onto = name_centre(&r, "ent_alpha");
    hold(&mut r, from, onto, 6);
    assert!(
        drop_marker(&r, "ent_alpha").is_none(),
        "no marker over a descendant"
    );
    release(&mut r);
    // Onto itself is no drop either.
    let from = name_centre(&r, "ent_gamma");
    hold(&mut r, from, (from.0 + 30.0, from.1), 4);
    assert!(drop_marker(&r, "ent_gamma").is_none());
    release(&mut r);
    assert_eq!(r.scene_text(), SCENE, "nothing was written");
    assert!(r.studio().fault().is_none());
}

#[test]
fn reparent_menu_command_picks_a_target() {
    let mut r = Rig::new("reparent_menu");
    r.click_row("ent_gamma", &[]);
    let (x, y) = name_centre(&r, "ent_gamma");
    r.events(&[
        mouse(x, y),
        press(MouseButton::Right, true),
        press(MouseButton::Right, false),
    ]);
    let h = r.panel(hierarchy::ID).unwrap();
    let item = r
        .under(h, &[hierarchy::MENU, "reparent"])
        .expect("Reparent to... in the context menu");
    r.click_node(item, &[]);
    r.settle();
    let h = r.panel(hierarchy::ID).unwrap();
    assert!(
        r.under(h, &[hierarchy::TARGETS, "box", "picks", "ent_gamma"])
            .is_none(),
        "the entity is not its own target"
    );
    let target = r
        .under(h, &[hierarchy::TARGETS, "box", "picks", "ent_bravo"])
        .expect("the other entities are targets");
    r.click_node(target, &[]);
    assert_eq!(parent(&r, "ent_gamma").as_deref(), Some("ent_bravo"));
    undo(&mut r);
    assert_eq!(r.scene_text(), SCENE, "one undo step");

    // The targets of a parent leave out what is under it; the root is a target.
    r.click_row("ent_world", &[]);
    let (x, y) = name_centre(&r, "ent_world");
    r.events(&[
        mouse(x, y),
        press(MouseButton::Right, true),
        press(MouseButton::Right, false),
    ]);
    let h = r.panel(hierarchy::ID).unwrap();
    let item = r.under(h, &[hierarchy::MENU, "reparent"]).unwrap();
    r.click_node(item, &[]);
    let h = r.panel(hierarchy::ID).unwrap();
    assert!(r
        .under(h, &[hierarchy::TARGETS, "box", "picks", "ent_alpha"])
        .is_none());
    assert!(r
        .under(h, &[hierarchy::TARGETS, "box", "picks", "ent_gamma"])
        .is_some());
    assert!(r
        .under(h, &[hierarchy::TARGETS, "box", "picks", hierarchy::ROOT])
        .is_some());
}

fn number(v: &Value) -> f64 {
    match v {
        Value::Float(f) => *f,
        Value::Int(i) => *i as f64,
        Value::UInt(u) => *u as f64,
        other => panic!("not a number: {other:?}"),
    }
}

fn field(r: &Rig, component: &str, name: &str) -> Value {
    let p = r.studio().shared().project.as_ref().unwrap();
    let e = p.scene().unwrap().entity("ent_first").unwrap();
    let c = e.fields.iter().find(|(k, _)| k == component).unwrap();
    c.1.field(name).cloned().unwrap()
}

fn node(r: &Rig, row: &str, part: &str) -> UiNode {
    let i = r.panel(inspector::ID).expect("inspector");
    r.under(i, &[inspector::GRID, row, part])
        .unwrap_or_else(|| panic!("no {row}/{part}"))
}

fn type_into(r: &mut Rig, row: &str, typed: &str) {
    let n = node(r, row, row);
    r.click_node(n, &[]);
    let n = node(r, row, row);
    r.click_node(n, &[]);
    r.key(PKey::Char('A'), &[CTRL]);
    r.type_text(typed);
    r.key(PKey::Enter, &[]);
}

#[test]
fn range_clamps_drag_and_typed_values() {
    let mut r = props("range_clamp");
    let rows = r.inspector_rows();
    let fov = rows.iter().find(|x| x.key == "f:Camera.fov_y").unwrap();
    assert!(fov.range.is_some(), "the field declares its range");
    // A long drag stops at the top of the range.
    let label = node(&r, "f:Camera.fov_y", "label");
    let (x, y) = r.centre(label);
    hold(&mut r, (x, y), (x + 900.0, y), 6);
    release(&mut r);
    let top = fov.range.unwrap().max;
    assert!((number(&field(&r, "Camera", "fov_y")) - top).abs() < 1e-9);
    // A typed value below the range is the bottom of the range.
    type_into(&mut r, "f:Camera.fov_y", "-50");
    let bottom = fov.range.unwrap().min;
    assert!((number(&field(&r, "Camera", "fov_y")) - bottom).abs() < 1e-9);
    // A value inside the range is kept.
    type_into(&mut r, "f:Camera.fov_y", "75");
    assert!((number(&field(&r, "Camera", "fov_y")) - 75.0).abs() < 1e-9);
    // The size of a look is never below zero.
    type_into(&mut r, "f:Look.sx", "-4");
    assert!(number(&field(&r, "Look", "sx")).abs() < 1e-9);
}

#[test]
fn unit_label_shown_next_to_the_number() {
    let r = props("units");
    let i = r.panel(inspector::ID).unwrap();
    let unit = |row: &str| {
        r.under(i, &[inspector::GRID, row, inspector::UNIT])
            .and_then(|n| r.tree().text(n).map(str::to_owned))
    };
    assert_eq!(unit("f:transform.position").as_deref(), Some("m"));
    assert_eq!(unit("f:transform.rotation").as_deref(), Some("deg"));
    assert_eq!(unit("f:Camera.fov_y").as_deref(), Some("deg"));
    assert_eq!(unit("f:Light.intensity").as_deref(), Some("cd"));
    assert_eq!(unit("f:Camera.priority"), None, "no unit, no label");
    assert_eq!(unit("f:transform.scale"), None);
}

#[test]
fn colour_picker_writes_one_undo_step() {
    let mut r = props("picker");
    let before = r.scene_text();
    let swatch = node(&r, "f:Light.color", inspector::SWATCH);
    r.click_node(swatch, &[]);
    let i = r.panel(inspector::ID).unwrap();
    let sv = r
        .under(i, &[inspector::PICKER, inspector::PICKER_SV])
        .expect("the swatch opens the picker");
    assert!(r
        .under(i, &[inspector::PICKER, inspector::PICKER_HUE])
        .is_some());
    let rect = r.tree().layout_abs_rect(sv).unwrap();
    // From the middle to the top right corner: full saturation and value, hue 0 (red).
    let from = (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
    let to = (rect.x + rect.w - 0.5, rect.y + 0.5);
    hold(&mut r, from, to, 5);
    assert_eq!(r.scene_text(), before, "nothing is written while dragging");
    golden("studio_picker_en_dark", &r.s.png());
    release(&mut r);
    let c: Vec<f64> = match field(&r, "Light", "color") {
        Value::List(items) => items.iter().map(number).collect(),
        other => panic!("{other:?}"),
    };
    assert_eq!(c.len(), 3);
    assert!(c[0] > 0.99 && c[1] < 0.01 && c[2] < 0.01, "{c:?}");
    undo(&mut r);
    assert_eq!(r.scene_text(), before, "the whole pick is one undo step");
}

#[test]
fn viewport_redraws_while_a_number_is_dragged() {
    let mut r = props("preview");
    let x_of = |r: &Rig| {
        let items = r.studio().shared().view.draw.of("ent_first");
        items.first().map(|i| i.matrix.w_axis.x).unwrap()
    };
    assert!((x_of(&r) - 1.0).abs() < 1e-9);
    let generation = r.studio().shared().view.generation();
    let handle = node(&r, "f:transform.position", "axis0");
    let (x, y) = r.centre(handle);
    hold(&mut r, (x, y), (x + 100.0, y), 4);
    assert!(
        r.studio().shared().view.generation() > generation,
        "redrawn"
    );
    assert!(
        (x_of(&r) - 2.0).abs() < 1e-9,
        "the picture follows the drag"
    );
    let p = field(&r, "transform", "position");
    assert_eq!(
        p,
        Value::List(vec![
            Value::Float(1.0),
            Value::Float(2.0),
            Value::Float(3.0)
        ]),
        "the scene is written on release only"
    );
    release(&mut r);
    assert!((x_of(&r) - 2.0).abs() < 1e-9);
    undo(&mut r);
    assert_eq!(r.scene_text(), PROPS);
    assert!(
        (x_of(&r) - 1.0).abs() < 1e-9,
        "the picture follows the undo"
    );
}

#[test]
fn the_drop_marker_matches_its_golden() {
    let mut r = Rig::new("drop_golden");
    let from = name_centre(&r, "ent_gamma");
    let between = row_top(&r, "ent_bravo");
    hold(&mut r, from, between, 6);
    golden("studio_drop_between_en_dark", &r.s.png());
    let onto = name_centre(&r, "ent_alpha");
    hold_move(&mut r, onto);
    golden("studio_drop_onto_en_dark", &r.s.png());
    release(&mut r);
}

/// Moves the held pointer to `to`.
fn hold_move(r: &mut Rig, to: (f32, f32)) {
    r.events(&[mouse(to.0, to.1)]);
}

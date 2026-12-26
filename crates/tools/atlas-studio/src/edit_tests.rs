//! The editing package of 2026-11-29 (L-studio-06): drag to reparent in the hierarchy and the
//! "Reparent to..." menu, ranges and units on inspector numbers, the colour picker and the
//! viewport preview of a dragged number. Every edit is one command, one undo step.

use atlas_platform::{ButtonState, Key as PKey, MouseButton, PlatformEvent};
use atlas_reflect::Value;
use atlas_ui::UiNode;

use crate::panels::{hierarchy, inspector};
use crate::session::ThemeChoice;
use crate::strings::Lang;
use crate::studio_support::{Rig, CTRL, FRAME, SCENE};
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
    assert_eq!(unit("f:transform.rotation").as_deref(), Some("\u{b0}"));
    assert_eq!(unit("f:Camera.fov_y").as_deref(), Some("\u{b0}"));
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

/// Siblings with places in the world, a turned and scaled group (folded at first) with two
/// parts, loose entities after it.
const YARD: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_ramp40\", name: \"Ramp 40\", transform: { position: [4.0, 0.0, 0.0], rotation: [0.0, 0.0, 0.0, 1.0], scale: [1.0, 1.0, 1.0] } },
    { id: \"ent_ramp25\", name: \"Ramp 25\", transform: { position: [2.5, 0.0, 0.0], rotation: [0.0, 0.0, 0.0, 1.0], scale: [1.0, 1.0, 1.0] } },
    { id: \"ent_cart1\", name: \"Cart\", Group: {}, transform: { position: [10.0, 0.0, 0.0], rotation: [0.0, 1.0, 0.0, 0.0], scale: [2.0, 2.0, 2.0] } },
    { id: \"ent_wheel1\", name: \"Wheel 1\", transform: { position: [1.0, 0.0, 0.0] } },
    { id: \"ent_wheel2\", name: \"Wheel 2\", transform: { position: [2.0, 0.0, 0.0] } },
    { id: \"ent_post1\", name: \"Post\", transform: { position: [0.0, 1.0, 0.0] } },
    { id: \"ent_sign1\", name: \"Sign\", transform: { position: [0.0, 2.0, 0.0] } },
  ],
  relations: [
    { kind: \"parent\", from: \"ent_wheel1\", to: \"ent_cart1\" },
    { kind: \"parent\", from: \"ent_wheel2\", to: \"ent_cart1\" },
  ],
}
";

fn yard(test: &str, lang: Lang) -> Rig {
    Rig::with(test, YARD, (1280, 720), lang, ThemeChoice::Dark)
}

fn command(r: &mut Rig, id: &str) {
    let sent = r.s.app_mut().shared_mut().run(id, crate::project::obj(&[]));
    sent.expect("a Studio command");
    r.settle();
}

/// The bottom edge of a row, a pixel inside it.
fn row_bottom(r: &Rig, id: &str) -> (f32, f32) {
    let rect = r.tree().scrolled_rect(r.row(id)).unwrap();
    (rect.x + rect.w / 2.0, rect.y + rect.h - 1.0)
}

/// Where the entity stands in the world.
fn world(r: &Rig, id: &str) -> atlas_math::Transform {
    let p = r.studio().shared().project.as_ref().unwrap();
    let (parent, local) = crate::viewport::bridge::frames(p.scene().unwrap(), id).expect("placed");
    crate::viewport::bridge::compose(&parent, &local)
}

fn same_place(a: &atlas_math::Transform, b: &atlas_math::Transform) -> bool {
    (a.translation - b.translation).length() < 1e-9
        && a.rotation.dot(b.rotation).abs() > 1.0 - 1e-9
        && (a.scale - b.scale).length() < 1e-9
}

/// Frames with no input for `ms` milliseconds.
fn wait(r: &mut Rig, ms: u64) {
    for _ in 0..ms.div_ceil(FRAME.as_millis() as u64) {
        r.s.frame(&[], FRAME);
    }
}

#[test]
fn drop_between_rows_reorders_siblings() {
    let mut r = yard("drop_index", Lang::En);
    let from = name_centre(&r, "ent_ramp25");
    let above = row_top(&r, "ent_ramp40");
    hold(&mut r, from, above, 6);
    assert!(drop_marker(&r, "ent_ramp40").is_some());
    release(&mut r);
    assert_eq!(r.names(), ["Ramp 25", "Ramp 40", "Cart", "Post", "Sign"]);
    let moved = r.scene_text();
    for line in YARD.lines().filter(|l| l.contains("transform")) {
        let same = moved.lines().any(|l| l.trim() == line.trim());
        assert!(same, "an order writes no transform: {line}\n{moved}");
    }
    assert_eq!(r.selected(), ["ent_ramp25"], "what was dropped is selected");
    undo(&mut r);
    assert_eq!(r.scene_text(), YARD, "one undo step");

    // Its own place, from above and from below, writes nothing.
    for edge in [row_bottom(&r, "ent_ramp40"), row_top(&r, "ent_cart1")] {
        let from = name_centre(&r, "ent_ramp25");
        hold(&mut r, from, edge, 6);
        release(&mut r);
        assert_eq!(r.scene_text(), YARD, "already there");
    }

    // Between two children of a turned and scaled parent: that place, and the same world place.
    command(&mut r, "studio.hierarchy.expand_all");
    let before = world(&r, "ent_sign1");
    let from = name_centre(&r, "ent_sign1");
    let between = row_top(&r, "ent_wheel2");
    hold(&mut r, from, between, 6);
    release(&mut r);
    assert_eq!(parent(&r, "ent_sign1").as_deref(), Some("ent_cart1"));
    let want = [
        "Ramp 40", "Ramp 25", "Cart", "Wheel 1", "Sign", "Wheel 2", "Post",
    ];
    assert_eq!(r.names(), want);
    let after = world(&r, "ent_sign1");
    assert!(same_place(&before, &after), "{before:?} {after:?}");
    undo(&mut r);
    assert_eq!(r.scene_text(), YARD, "one undo step");

    // The line under a row that shows its children is the first place among them.
    let from = name_centre(&r, "ent_post1");
    let first = row_bottom(&r, "ent_cart1");
    hold(&mut r, from, first, 6);
    release(&mut r);
    assert_eq!(r.names()[2..5], ["Cart", "Post", "Wheel 1"]);
    undo(&mut r);

    // Onto a row: its last child.
    let from = name_centre(&r, "ent_ramp40");
    let onto = name_centre(&r, "ent_cart1");
    hold(&mut r, from, onto, 6);
    release(&mut r);
    let want = [
        "Ramp 25", "Cart", "Wheel 1", "Wheel 2", "Ramp 40", "Post", "Sign",
    ];
    assert_eq!(r.names(), want);
    undo(&mut r);
    assert_eq!(r.scene_text(), YARD);
}

#[test]
fn drop_of_several_rows_keeps_their_order() {
    let mut r = yard("drop_several", Lang::En);
    command(&mut r, "studio.hierarchy.expand_all");
    // Picked against their order, one of them from inside the group.
    r.click_row("ent_post1", &[]);
    r.click_row("ent_wheel1", &[CTRL]);
    r.click_row("ent_ramp40", &[CTRL]);
    let before = world(&r, "ent_wheel1");
    let from = name_centre(&r, "ent_post1");
    let below = row_bottom(&r, "ent_sign1");
    hold(&mut r, from, below, 6);
    release(&mut r);
    let want = [
        "Ramp 25", "Cart", "Wheel 2", "Sign", "Ramp 40", "Wheel 1", "Post",
    ];
    assert_eq!(r.names(), want, "in their scene order, together");
    assert!(same_place(&before, &world(&r, "ent_wheel1")));
    assert_eq!(r.selected().len(), 3, "they stay selected");
    undo(&mut r);
    assert_eq!(r.scene_text(), YARD, "one undo step");
    // Between rows above them too, and beside one of their own.
    let from = name_centre(&r, "ent_post1");
    let above = row_top(&r, "ent_ramp25");
    hold(&mut r, from, above, 6);
    release(&mut r);
    let want = [
        "Ramp 40", "Wheel 1", "Post", "Ramp 25", "Cart", "Wheel 2", "Sign",
    ];
    assert_eq!(r.names(), want);
    undo(&mut r);
    assert_eq!(r.scene_text(), YARD);

    // Onto the parent of one of them: that one stays where it is, the others come last.
    let from = name_centre(&r, "ent_post1");
    r.click_row("ent_wheel1", &[]);
    r.click_row("ent_post1", &[CTRL]);
    let onto = name_centre(&r, "ent_cart1");
    hold(&mut r, from, onto, 6);
    release(&mut r);
    let want = [
        "Ramp 40", "Ramp 25", "Cart", "Wheel 1", "Wheel 2", "Post", "Sign",
    ];
    assert_eq!(r.names(), want);
    undo(&mut r);

    // Two that stand together, dropped where they are: not even an undo step.
    let revision = |r: &Rig| {
        let p = r.studio().shared().project.as_ref().unwrap();
        p.scene().unwrap().revision()
    };
    r.click_row("ent_ramp40", &[]);
    r.click_row("ent_ramp25", &[CTRL]);
    let before = revision(&r);
    let from = name_centre(&r, "ent_ramp25");
    let above = row_top(&r, "ent_cart1");
    hold(&mut r, from, above, 6);
    release(&mut r);
    assert_eq!(revision(&r), before);
    assert_eq!(r.scene_text(), YARD);
}

#[test]
fn hover_on_a_folded_row_unfolds_it() {
    let mut r = yard("drop_unfold", Lang::En);
    let shows = |r: &Rig| r.names().iter().any(|n| n == "Wheel 1");
    assert!(!shows(&r), "a group is folded at first");
    let from = name_centre(&r, "ent_sign1");
    let onto = name_centre(&r, "ent_cart1");
    hold(&mut r, from, onto, 3);
    wait(&mut r, 560);
    assert!(!shows(&r), "not yet");
    wait(&mut r, 240);
    assert!(shows(&r), "unfolded after 700 ms with a still pointer");
    // Leaving it does not fold it back, and nothing was written.
    let away = name_centre(&r, "ent_ramp40");
    hold_move(&mut r, away);
    wait(&mut r, 800);
    assert!(shows(&r));
    assert_eq!(r.scene_text(), YARD);
    release(&mut r);
    undo(&mut r);
    assert_eq!(r.scene_text(), YARD);
    // With no drag a resting Studio declares nothing: no timer stays alive.
    r.settle();
    let declared = r.studio().panels().declared();
    wait(&mut r, 1000);
    assert_eq!(r.studio().panels().declared(), declared);
    assert!(!r.studio().unsettled());

    // Passing over it does not unfold it.
    let mut r = yard("drop_pass", Lang::En);
    let from = name_centre(&r, "ent_sign1");
    let onto = name_centre(&r, "ent_cart1");
    hold(&mut r, from, onto, 3);
    wait(&mut r, 400);
    let away = name_centre(&r, "ent_ramp40");
    hold_move(&mut r, away);
    wait(&mut r, 400);
    hold_move(&mut r, onto);
    wait(&mut r, 400);
    assert!(!shows(&r), "the wait starts again at every row");
    release(&mut r);
}

/// The scroll offset of the list and its rectangle.
fn list(r: &Rig) -> (f32, atlas_ui::layout::Rect) {
    let h = r.panel(hierarchy::ID).unwrap();
    let list = r.under(h, &[hierarchy::LIST]).unwrap();
    let y = r.tree().scroll_offset(list).map_or(0.0, |o| o[1]);
    (y, r.tree().layout_abs_rect(list).unwrap())
}

#[test]
fn drag_near_an_edge_scrolls() {
    let row = |i: u32| format!("    {{ id: \"ent_row{i}\", name: \"Row {i}\" }},\n");
    let rows = (10..90).map(row).collect::<Vec<_>>().concat();
    let scene = format!("//! atlas scene 1\n{{\n  entities: [\n{rows}  ],\n}}\n");
    let size = (1280, 720);
    let mut r = Rig::with("drop_edge", &scene, size, Lang::En, ThemeChoice::Dark);
    let from = name_centre(&r, "ent_row10");
    let (start, area) = list(&r);
    assert!(start.abs() < 0.01);
    // In the middle nothing moves.
    hold(&mut r, from, (from.0, area.y + area.h / 2.0), 3);
    wait(&mut r, 320);
    assert!(list(&r).0.abs() < 0.01);
    // Near the bottom with a still pointer the list scrolls, faster nearer the edge.
    let bottom = area.y + area.h;
    let moved = |r: &mut Rig, y: f32| {
        hold_move(r, (from.0, y));
        let before = list(r).0;
        wait(r, 320);
        list(r).0 - before
    };
    let slow = moved(&mut r, bottom - 20.0);
    let fast = moved(&mut r, bottom - 2.0);
    assert!(slow > 1.0, "{slow}");
    assert!(fast > slow * 1.5, "{fast} {slow}");
    // The row it began on is far out of the list; the drag goes on and the marker is on the
    // row under the pointer.
    wait(&mut r, 3000);
    let end = list(&r).0;
    assert!(end > area.h, "{end}");
    let at = (from.0, area.y + area.h / 2.0);
    hold_move(&mut r, at);
    let held = list(&r).0;
    wait(&mut r, 160);
    assert!(
        (list(&r).0 - held).abs() < 0.01,
        "away from the edge it rests"
    );
    let under = (10..90).find(|i| {
        let h = r.panel(hierarchy::ID).unwrap();
        let row = r.under(h, &[hierarchy::LIST, &format!("ent_row{i}")]);
        let rect = row.and_then(|n| r.tree().scrolled_rect(n));
        rect.is_some_and(|w| at.1 >= w.y && at.1 < w.y + w.h)
    });
    let under = format!("ent_row{}", under.expect("a row under the pointer"));
    assert!(drop_marker(&r, &under).is_some(), "{under}");
    // Back to the top, then dropped outside every row: nothing is written.
    let back = moved(&mut r, area.y + 2.0);
    assert!(back < -1.0, "{back}");
    r.key(PKey::Escape, &[]);
    release(&mut r);
    assert_eq!(r.scene_text(), scene);
    // The end of the drag ends the scroll.
    let rest = list(&r).0;
    wait(&mut r, 320);
    assert!((list(&r).0 - rest).abs() < 0.01);
}

fn status(r: &Rig, name: &str) -> Option<String> {
    let n = r.s.node(&["studio", crate::chrome::STATUS, name])?;
    r.tree().text(n).map(str::to_owned)
}

#[test]
fn drop_between_rows_is_refused_under_name_sort() {
    let spanish = "nombre"; // lang-ignore
    for (lang, word) in [(Lang::En, "name"), (Lang::Es, spanish)] {
        let mut r = yard("drop_sorted", lang);
        command(&mut r, "studio.hierarchy.sort_name");
        let shown = r.names();
        let (from, top) = (name_centre(&r, "ent_sign1"), row_top(&r, "ent_post1"));
        hold(&mut r, from, top, 4);
        assert!(drop_marker(&r, "ent_post1").is_none(), "no marker");
        assert_eq!(
            r.studio().cursor(),
            atlas_platform::CursorShape::NotAllowed,
            "the pointer says it"
        );
        release(&mut r);
        assert_ne!(r.studio().cursor(), atlas_platform::CursorShape::NotAllowed);
        assert_eq!(r.scene_text(), YARD, "nothing was written");
        let project = r.studio().shared().project.as_ref().unwrap();
        assert!(!project.is_dirty());
        assert_eq!(r.names(), shown, "the sort is a view");
        let line = status(&r, "notice").expect("the status bar says why");
        assert!(line.starts_with("ATL-STUDIO-0019"), "{line}");
        assert!(line.to_lowercase().contains(word), "{line}");

        // A drop onto a row still goes under it, and the line is gone.
        let onto = name_centre(&r, "ent_post1");
        hold(&mut r, from, onto, 4);
        assert!(drop_marker(&r, "ent_post1").is_some());
        assert_eq!(status(&r, "notice"), None, "a new drag clears the line");
        release(&mut r);
        assert_eq!(parent(&r, "ent_sign1").as_deref(), Some("ent_post1"));
    }
    // By kind too.
    let mut r = yard("drop_by_kind", Lang::En);
    command(&mut r, "studio.hierarchy.sort_kind");
    let (from, top) = (name_centre(&r, "ent_sign1"), row_top(&r, "ent_post1"));
    hold(&mut r, from, top, 4);
    release(&mut r);
    assert_eq!(r.scene_text(), YARD);
    // The line goes by itself.
    assert!(status(&r, "notice").is_some());
    wait(&mut r, 8000);
    assert_eq!(status(&r, "notice"), None);
}

#[test]
fn escape_cancels_a_drag() {
    let mut r = yard("drop_escape", Lang::En);
    let from = name_centre(&r, "ent_sign1");
    let onto = name_centre(&r, "ent_cart1");
    hold(&mut r, from, onto, 4);
    assert!(drop_marker(&r, "ent_cart1").is_some());
    r.key(PKey::Escape, &[]);
    assert!(drop_marker(&r, "ent_cart1").is_none(), "the marker is gone");
    wait(&mut r, 800);
    assert!(!r.names().iter().any(|n| n == "Wheel 1"), "no unfold after");
    release(&mut r);
    assert_eq!(r.scene_text(), YARD);
    assert_eq!(r.selected(), Vec::<String>::new());
}

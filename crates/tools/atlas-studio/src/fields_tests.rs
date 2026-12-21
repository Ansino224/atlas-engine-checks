//! Number and boolean fields of the inspector (package SA-3, findings 4, 9 and 40 of the Studio
//! audit of 2026-12-02): a click and typing edit a number, a digit starts editing, a typed
//! expression is its value, typed text is never lost without a word, a boolean is a check box.

use atlas_platform::{ButtonState, Key as PKey, MouseButton, PlatformEvent};
use atlas_reflect::Value;
use atlas_ui::{NodeKind, UiNode};
use atlas_ui_style::component::StateFlags;
use atlas_ui_style::Component;

use crate::panels::inspector;
use crate::session::ThemeChoice;
use crate::strings::Lang;
use crate::studio_support::{Rig, CTRL};

const FIELDS: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_first\", name: \"One\", transform: { position: [1.0, 2.0, 3.0], rotation: [0.0, 0.0, 0.0, 1.0], scale: [1.0, 1.0, 1.0] }, Health: { hp: 5, regen: 0.5 }, on: true },
    { id: \"ent_second\", name: \"Two\", on: false },
  ],
}
";

const POSITION: &str = "f:transform.position";
const X: &str = "f:transform.position#0";
const Y: &str = "f:transform.position#1";
const HP: &str = "f:Health.hp";
const REGEN: &str = "f:Health.regen";
const ON: &str = "f:on";

fn rig(test: &str) -> Rig {
    let mut r = Rig::with(test, FIELDS, (1280, 900), Lang::En, ThemeChoice::Dark);
    r.click_row("ent_first", &[]);
    r
}

fn node(r: &Rig, row: &str, part: &str) -> UiNode {
    let i = r.panel(inspector::ID).expect("inspector");
    r.under(i, &[inspector::GRID, row, part])
        .unwrap_or_else(|| panic!("no {row}/{part}"))
}

/// Whether the number is a text field now (being typed into).
fn editing(r: &Rig, row: &str, field: &str) -> bool {
    r.tree().kind(node(r, row, field)) == Some(NodeKind::TextInput)
}

/// The text in the number's text field.
fn typed(r: &Rig, row: &str, field: &str) -> String {
    assert!(editing(r, row, field), "{field} is not being edited");
    r.studio()
        .fields_text_for_tests(r.tree(), node(r, row, field))
        .unwrap()
}

fn click(r: &mut Rig, row: &str, field: &str) {
    let n = node(r, row, field);
    r.click_node(n, &[]);
}

fn value(r: &Rig, component: &str, name: &str) -> Value {
    let p = r.studio().shared().project.as_ref().unwrap();
    let e = p.scene().unwrap().entity("ent_first").unwrap();
    let c = e.fields.iter().find(|(k, _)| k == component).unwrap();
    c.1.field(name).cloned().unwrap()
}

fn number(v: &Value) -> f64 {
    match v {
        Value::Float(f) => *f,
        Value::Int(i) => *i as f64,
        Value::UInt(u) => *u as f64,
        other => panic!("not a number: {other:?}"),
    }
}

fn position(r: &Rig) -> Vec<f64> {
    match value(r, "transform", "position") {
        Value::List(items) => items.iter().map(number).collect(),
        other => panic!("no list: {other:?}"),
    }
}

fn regen(r: &Rig) -> f64 {
    number(&value(r, "Health", "regen"))
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-12
}

fn undo(r: &mut Rig) {
    r.key(PKey::Char('Z'), &[CTRL]);
}

#[test]
fn a_click_and_typing_edits_a_number() {
    let mut r = rig("fields_click");
    // One click with no drag: the number is a text field with its text selected, so typing
    // replaces it; Enter writes it as one undo step.
    click(&mut r, POSITION, X);
    assert!(editing(&r, POSITION, X), "a click edits");
    assert_eq!(typed(&r, POSITION, X), "1");
    r.type_text("4");
    r.type_text("2.5");
    assert_eq!(
        typed(&r, POSITION, X),
        "42.5",
        "the selected text is replaced"
    );
    r.key(PKey::Enter, &[]);
    assert!(!editing(&r, POSITION, X), "Enter ends the edit");
    assert!(close(position(&r)[0], 42.5), "{:?}", position(&r));
    undo(&mut r);
    assert_eq!(r.scene_text(), FIELDS, "one undo step");

    // A double click keeps the whole number selected too.
    click(&mut r, POSITION, X);
    click(&mut r, POSITION, X);
    r.type_text("7");
    assert_eq!(typed(&r, POSITION, X), "7");
    // Escape puts the number back and writes nothing.
    r.key(PKey::Escape, &[]);
    assert!(!editing(&r, POSITION, X));
    assert_eq!(r.scene_text(), FIELDS);

    // Tab writes it and goes to the next number.
    click(&mut r, POSITION, X);
    r.type_text("9");
    r.key(PKey::Tab, &[]);
    assert!(close(position(&r)[0], 9.0), "{:?}", position(&r));
    assert!(!editing(&r, POSITION, X));
    r.type_text("8");
    r.key(PKey::Enter, &[]);
    assert!(close(position(&r)[1], 8.0), "{:?}", position(&r));

    // Every digit typed is kept, and an edit with no change writes nothing.
    click(&mut r, REGEN, REGEN);
    r.type_text("0.123456");
    r.key(PKey::Enter, &[]);
    assert!(close(regen(&r), 0.123_456), "{}", regen(&r));
    let before = r.scene_text();
    click(&mut r, REGEN, REGEN);
    r.key(PKey::Enter, &[]);
    click(&mut r, REGEN, REGEN);
    click(&mut r, POSITION, Y);
    assert!(!editing(&r, REGEN, REGEN), "leaving it ends the edit");
    r.key(PKey::Escape, &[]);
    assert_eq!(r.scene_text(), before, "0.1235 was only shown");
}

#[test]
fn a_drag_still_scrubs_and_never_starts_editing() {
    let mut r = rig("fields_drag");
    let (x, y) = r.centre(node(&r, POSITION, X));
    let at = |x: f32| PlatformEvent::MouseMove {
        x: f64::from(x),
        y: f64::from(y),
    };
    let button = |state| PlatformEvent::MouseButton {
        button: MouseButton::Left,
        state,
    };
    r.events(&[at(x), button(ButtonState::Pressed)]);
    r.events(&[at(x + 50.0)]);
    r.events(&[button(ButtonState::Released)]);
    assert!(!editing(&r, POSITION, X));
    assert!(close(position(&r)[0], 1.5), "{:?}", position(&r));
    // A click on the axis letter (a handle) is no edit.
    let axis = node(&r, POSITION, "axis0");
    r.click_node(axis, &[]);
    assert!(!editing(&r, POSITION, X));
}

#[test]
fn a_digit_on_a_focused_number_starts_editing() {
    let mut r = rig("fields_digit");
    click(&mut r, HP, HP);
    r.key(PKey::Enter, &[]);
    assert!(!editing(&r, HP, HP));
    for (first, rest, want) in [("3", "1", "31"), ("-", "4", "-4"), (".", "25", ".25")] {
        // Enter left the focus on the number: the next character starts the edit.
        r.type_text(first);
        assert!(editing(&r, HP, HP), "{first} starts editing");
        r.type_text(rest);
        assert_eq!(typed(&r, HP, HP), want);
        r.key(PKey::Escape, &[]);
        assert!(!editing(&r, HP, HP));
    }
    assert_eq!(r.scene_text(), FIELDS, "Escape restored each");
    // A letter does not.
    r.type_text("a");
    assert!(!editing(&r, HP, HP));
    // Two characters of one frame are both kept, and one character alone is written when the
    // focus leaves.
    r.events(&[
        PlatformEvent::Text("1".to_owned()),
        PlatformEvent::Text("2".to_owned()),
    ]);
    assert_eq!(typed(&r, HP, HP), "12");
    r.key(PKey::Enter, &[]);
    assert!(close(number(&value(&r, "Health", "hp")), 12.0));
    r.type_text("6");
    click(&mut r, REGEN, REGEN);
    assert!(close(number(&value(&r, "Health", "hp")), 6.0));
}

#[test]
fn a_number_field_takes_an_expression() {
    let mut r = rig("fields_expression");
    for (text, want) in [
        ("2*3", 6.0),
        ("(1+2)/4", 0.75),
        ("1 - -2", 3.0),
        ("1,5*2", 3.0),
        ("-(2+3)*2", -10.0),
    ] {
        click(&mut r, REGEN, REGEN);
        r.type_text(text);
        r.key(PKey::Enter, &[]);
        assert!(close(regen(&r), want), "{text}: {}", regen(&r));
    }
    // An expression that does not read: the text stays, the field shows the error and why.
    for (text, key) in [
        ("2*", "inspector.expression.unfinished"),
        ("2*(3", "inspector.expression.unclosed"),
        ("2)", "inspector.expression.unopened"),
        ("2x", "inspector.expression.character"),
        ("1/0", "inspector.expression.zero"),
    ] {
        click(&mut r, REGEN, REGEN);
        r.type_text(text);
        let before = r.scene_text();
        r.key(PKey::Enter, &[]);
        assert_eq!(r.scene_text(), before, "{text} writes nothing");
        assert_eq!(typed(&r, REGEN, REGEN), text, "the text stays");
        let error = {
            let i = r.panel(inspector::ID).unwrap();
            let line = format!("h:{REGEN}");
            r.under(i, &[inspector::GRID, &line, "reason"])
                .and_then(|n| r.tree().text(n).map(str::to_owned))
                .unwrap_or_else(|| panic!("no reason under the field for {text}"))
        };
        assert_eq!(error, r.studio().shared().text(key, &[("n", "x")]));
        let flags = r.tree().flags(node(&r, REGEN, REGEN)).unwrap();
        assert!(
            flags.contains(StateFlags::ERROR),
            "{text}: the field shows the error"
        );
        r.key(PKey::Escape, &[]);
        assert!(!editing(&r, REGEN, REGEN), "{text}");
    }
    // Leaving a field that does not read keeps its text too; it can be finished later.
    click(&mut r, REGEN, REGEN);
    r.type_text("2*");
    click(&mut r, HP, HP);
    assert_eq!(typed(&r, REGEN, REGEN), "2*", "nothing typed is lost");
    click(&mut r, REGEN, REGEN);
    r.key(PKey::End, &[]);
    r.type_text("8");
    r.key(PKey::Enter, &[]);
    assert!(close(regen(&r), 16.0), "{}", regen(&r));
}

#[test]
fn a_boolean_is_a_check_box() {
    for theme in [ThemeChoice::Dark, ThemeChoice::Light] {
        let mut r = Rig::with("fields_check", FIELDS, (1280, 900), Lang::En, theme);
        r.click_row("ent_first", &[]);
        let on = |r: &Rig| r.scene_text().contains("regen: 0.5 }, on: true");
        let check = node(&r, ON, "check");
        assert_eq!(r.tree().component(check), Some(Component::Checkbox));
        // A square box with a mark, no words in it: the label is the row's, once.
        let rect = r.tree().layout_abs_rect(check).unwrap();
        assert!(
            (rect.w - rect.h).abs() < 0.5 && rect.w <= 20.0,
            "a box, not a bar: {rect:?}"
        );
        let mut texts = Vec::new();
        let mut stack = vec![check];
        while let Some(n) = stack.pop() {
            if r.tree().kind(n) == Some(NodeKind::Label) {
                texts.push(r.tree().text(n).unwrap_or_default().to_owned());
            }
            stack.extend(r.tree().children(n));
        }
        assert!(texts.is_empty(), "{texts:?}");
        let mark = |r: &Rig| {
            r.under(node(r, ON, "check"), &["mark"])
                .and_then(|n| r.tree().text(n).map(str::to_owned))
                .filter(|t| !t.is_empty())
        };
        assert_eq!(mark(&r).as_deref(), Some("check"), "on shows the mark");
        r.click_node(check, &[]);
        assert!(!on(&r), "{}", r.scene_text());
        assert_eq!(mark(&r), None, "off shows none");
        // It has the focus now: Space switches it.
        r.key(PKey::Space, &[]);
        assert!(on(&r), "Space switches it: {}", r.scene_text());
        undo(&mut r);
        assert!(!on(&r), "one undo step each");
        undo(&mut r);
        assert_eq!(r.scene_text(), FIELDS);
        // Two values: the dash of a mixed box.
        r.click_row("ent_second", &[CTRL]);
        assert_eq!(mark(&r).as_deref(), Some("minus"), "mixed");
    }
}

//! The text field as data: its parts, its accessibility data and the field inputs the driver
//! reports (the editing itself is tested in `atlas-ui-text`).

use super::test_support::{metrics, surface};
use super::{text_field, FieldKind, Role, FIELD_CARET, FIELD_SELECTION, FIELD_TEXT};
use crate::layout::{LayoutStyle, Len};
use crate::LocalKey;

fn field(kind: FieldKind, read_only: bool, disabled: bool) -> super::Widget {
    text_field(
        "f",
        &metrics(),
        "f.name",
        "f.hint",
        kind,
        read_only,
        disabled,
    )
}

#[test]
fn a_field_has_its_parts_and_its_accessibility_data() {
    let w = field(FieldKind::Text, false, false);
    let names: Vec<LocalKey> = w.decl.children.iter().map(|c| c.local).collect();
    let mut want: Vec<LocalKey> = FIELD_SELECTION.iter().map(|n| LocalKey::named(n)).collect();
    want.extend([LocalKey::named(FIELD_TEXT), LocalKey::named(FIELD_CARET)]);
    assert_eq!(names, want);
    let s = surface(&w, &["f", "f/caret", "f/sel0"]);
    let key = s.run.names.key("f").unwrap();
    let a = s.run.widgets.access(key).unwrap();
    assert_eq!(a.role, Role::TextField);
    assert_eq!(
        (a.text.as_deref(), a.text_selection),
        (Some(""), Some([0, 0]))
    );
    assert!(!a.read_only && !a.protected && !a.disabled);
    assert!(s.run.widgets.is_field(key));
    assert_eq!(s.tree.is_visible(s.node("caret")), Some(false));
    assert_eq!(s.tree.is_visible(s.node("sel0")), Some(false));
    // A password field hides its text from assistive technology.
    let s = surface(&field(FieldKind::Password, true, false), &["f"]);
    let key = s.run.names.key("f").unwrap();
    let a = s.run.widgets.access(key).unwrap();
    assert!(a.protected && a.read_only && a.text.is_none());
}

#[test]
fn focus_keys_text_and_presses_reach_the_field_as_inputs() {
    let mut s = surface(&field(FieldKind::Text, false, false), &["f"]);
    let at = s.at("f");
    s.run(&format!("{at}; down left; up left; expect focus f"));
    assert!(
        s.log().contains(&"widget field f focus on"),
        "{:?}",
        s.log()
    );
    assert!(s.log().contains(&"widget field f press 1"));
    s.clear();
    s.run("text ab; key ctrl+a; key Left; key Enter; key Escape");
    let field: Vec<&str> = s
        .log()
        .into_iter()
        .filter(|l| l.starts_with("widget field"))
        .collect();
    assert_eq!(
        field,
        vec![
            "widget field f text ab",
            "widget field f key a",
            "widget field f key Left",
            "widget field f key Enter",
            "widget field f key Escape",
        ]
    );
    assert!(
        s.log().iter().all(|l| !l.starts_with("activate")),
        "Enter types, it does not activate"
    );
}

#[test]
fn quick_presses_count_double_and_triple_clicks() {
    let mut s = surface(&field(FieldKind::Text, false, false), &["f"]);
    let at = s.at("f");
    s.run(&format!(
        "{at}; down left; up left; wait 100; down left; up left; wait 100; down left; up left; wait 100; down left; up left"
    ));
    s.run(&format!("wait 600; {at}; down left; up left"));
    let presses: Vec<&str> = s
        .log()
        .into_iter()
        .filter(|l| l.contains("press"))
        .collect();
    assert_eq!(
        presses,
        vec![
            "widget field f press 1",
            "widget field f press 2",
            "widget field f press 3",
            "widget field f press 1",
            "widget field f press 1",
        ]
    );
}

#[test]
fn a_disabled_field_takes_no_focus_and_no_input() {
    let mut s = surface(&field(FieldKind::Number, false, true), &["f"]);
    let at = s.at("f");
    s.run(&format!(
        "expect disabled f; {at}; down left; up left; key Tab"
    ));
    assert!(s.run.router.focused().is_none());
    assert!(s.log().iter().all(|l| !l.starts_with("widget field")));
}

#[test]
fn the_state_written_back_is_the_accessibility_data() {
    let mut s = surface(&field(FieldKind::Text, false, false), &["f"]);
    let key = s.run.names.key("f").unwrap();
    s.run
        .widgets
        .set_text_state(&mut s.tree, key, "abc", [1, 3], true);
    s.run("expect text f abc; expect selection f 1 3");
    assert!(s
        .tree
        .flags(s.node("f"))
        .unwrap()
        .contains(atlas_ui_style::component::StateFlags::ERROR));
    assert!(s.run.widgets.access(key).unwrap().invalid);
    let mut p = surface(&field(FieldKind::Password, false, false), &["f"]);
    let key = p.run.names.key("f").unwrap();
    p.run
        .widgets
        .set_text_state(&mut p.tree, key, "secret", [0, 6], false);
    assert!(p.run.widgets.access(key).unwrap().text.is_none());
    p.run("expect selection f 0 6");
}

#[test]
fn the_text_of_a_field_is_as_large_as_the_field_its_host_made() {
    for (w, h) in [(252.0, 30.0), (90.0, 20.0)] {
        let field = text_field("f", &metrics(), "f", "", FieldKind::Text, false, false)
            .with_layout(LayoutStyle::row().sized(Len::Px(w), Len::Px(h)));
        let s = surface(&field, &["f", "f/text"]);
        let (f, text) = (s.rect("f"), s.rect("text"));
        assert!(
            (text.y - f.y - (f.y + f.h - text.y - text.h)).abs() < 0.01,
            "{text:?}"
        );
        assert!(text.h >= h - 2.0, "{text:?}");
        assert!(
            (text.x - f.x - (f.x + f.w - text.x - text.w)).abs() < 0.01,
            "{text:?}"
        );
        assert!(text.w > w - 12.0 && text.w < w, "{text:?}");
    }
}

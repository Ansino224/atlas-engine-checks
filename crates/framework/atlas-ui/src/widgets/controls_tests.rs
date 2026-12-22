//! Scenarios for the button family, check box, switch, radio group, tabs and the panel header.

use atlas_reflect::Value;

use super::test_support::{metrics, surface};
use super::{
    button, checkbox, icon_button, panel_chrome, radio_group, switch, tabs, toggle_button,
    ButtonStyle, Choice, Role, Widget,
};
use crate::input::HitMode;
use crate::input::NodeProps;
use crate::{Decl, NodeKind};

fn args() -> Value {
    Value::Struct(Vec::new())
}

#[test]
fn a_button_press_is_reported_and_requests_its_command() {
    let w = button(
        "save",
        &metrics(),
        ButtonStyle::Primary,
        "file.save",
        Some("save"),
        Some(("file.save", args())),
    );
    let mut s = surface(&w, &["save"]);
    let at = s.at("save");
    s.run(&format!("{at}; down left; up left"));
    assert!(s.log().contains(&"command file.save"), "{:?}", s.log());
    assert!(s.log().contains(&"widget pressed save"), "{:?}", s.log());
    s.clear();
    s.run("focus save; key Enter");
    assert_eq!(
        s.log(),
        vec![
            "key Enter root/save",
            "activate root/save",
            "command file.save",
            "widget pressed save"
        ]
    );
}

#[test]
fn the_access_fields_describe_the_button() {
    let w = icon_button("close", &metrics(), "close", "panel.close", None);
    let s = surface(&w, &["close"]);
    let key = s.run.names.key("close").unwrap();
    let a = s.run.widgets.access(key).unwrap();
    assert_eq!(a.role, Role::Button);
    assert_eq!(a.name_key, "panel.close");
    assert_eq!(a.checked, None);
}

#[test]
fn a_toggle_button_flips_on_click_and_keeps_its_state_in_the_flags() {
    let w = toggle_button("snap", &metrics(), "tool.snap", false);
    let mut s = surface(&w, &["snap"]);
    let at = s.at("snap");
    s.run(&format!(
        "{at}; down left; up left; expect checked snap; expect selected snap"
    ));
    assert!(s.log().contains(&"widget toggled snap on"));
    s.run("down left; up left");
    assert!(s.log().contains(&"widget toggled snap off"));
    assert_eq!(
        s.run
            .widgets
            .access(s.run.names.key("snap").unwrap())
            .unwrap()
            .checked,
        Some(false)
    );
}

#[test]
fn a_checkbox_and_a_switch_toggle_with_space() {
    for w in [
        checkbox("opt", &metrics(), "opt.name", false),
        switch("opt", &metrics(), "opt.name", false),
    ] {
        let mut s = surface(&w, &["opt"]);
        s.run("focus opt; key Space; expect checked opt; key Space");
        assert_eq!(
            s.log()
                .iter()
                .filter(|l| l.starts_with("widget toggled"))
                .count(),
            2
        );
    }
}

#[test]
fn a_disabled_button_does_nothing() {
    let mut w = button(
        "go",
        &metrics(),
        ButtonStyle::Secondary,
        "go",
        None,
        Some(("a.b", args())),
    );
    w.root().access.as_mut().unwrap().disabled = true;
    let mut s = surface(&w, &["go"]);
    s.run("expect disabled go");
    let at = s.at("go");
    s.run(&format!("{at}; down left; up left"));
    assert!(s
        .log()
        .iter()
        .all(|l| !l.starts_with("command") && !l.starts_with("widget")));
}

fn choices() -> [Choice<'static>; 3] {
    [
        Choice {
            id: "a",
            name_key: "choice.a",
        },
        Choice {
            id: "b",
            name_key: "choice.b",
        },
        Choice {
            id: "c",
            name_key: "choice.c",
        },
    ]
}

#[test]
fn radio_choices_move_with_arrows_and_wrap() {
    let w = radio_group("group", &metrics(), "group.name", &choices(), 0);
    let mut s = surface(&w, &["group", "group/a", "group/b", "group/c"]);
    s.run("expect checked a; focus a; key Down; expect checked b; expect focus b; key Right; expect checked c; key Down; expect checked a; key Up; expect checked c");
    let chose: Vec<&str> = s
        .log()
        .into_iter()
        .filter(|l| l.starts_with("widget chose"))
        .collect();
    assert_eq!(
        chose,
        vec![
            "widget chose group 1",
            "widget chose group 2",
            "widget chose group 0",
            "widget chose group 2"
        ]
    );
    // Only the checked choice is a tab stop.
    let tabs: Vec<Option<i32>> = ["a", "b", "c"]
        .iter()
        .map(|n| {
            s.run
                .router
                .props(s.run.names.key(n).unwrap())
                .and_then(NodeProps::tab_index_value)
        })
        .collect();
    assert_eq!(tabs, vec![Some(-1), Some(-1), Some(0)]);
}

#[test]
fn a_click_checks_a_radio_choice() {
    let w = radio_group("group", &metrics(), "group.name", &choices(), 0);
    let mut s = surface(&w, &["group", "group/a", "group/b", "group/c"]);
    let at = s.at("c");
    s.run(&format!("{at}; down left; up left"));
    s.run("expect checked c");
}

#[test]
fn tabs_move_with_arrows_home_and_end_and_the_selection_is_view_state() {
    let w = tabs("strip", &metrics(), "strip.name", &choices(), 1);
    let mut s = surface(&w, &["strip", "strip/a", "strip/b", "strip/c"]);
    let strip = s.run.names.key("strip").unwrap();
    assert_eq!(s.run.widgets.selected_tab(&s.tree, strip), Some(1));
    s.run("expect selected b; focus b; key Right; expect selected c; expect focus c; key Right; expect selected a; key End; expect selected c; key Home; expect selected a; key Left; expect selected c");
    assert_eq!(s.run.widgets.selected_tab(&s.tree, strip), Some(2));
    // Binding again (a new frame) does not reset what the person selected.
    let (mut tree, mut run) = (s.tree, s.run);
    let at = tree.root().and_then(|r| tree.children(r).next()).unwrap();
    run.widgets
        .bind(&mut tree, &mut run.router, at, &w, None)
        .unwrap();
    assert_eq!(run.widgets.selected_tab(&tree, strip), Some(2));
}

#[test]
fn a_strip_that_comes_back_shows_the_tab_the_person_chose() {
    let w = tabs("strip", &metrics(), "strip.name", &choices(), 1);
    let s = surface(&w, &["strip", "strip/a", "strip/b", "strip/c"]);
    let strip = s.run.names.key("strip").unwrap();
    let (mut tree, mut run) = (s.tree, s.run);
    run.run(&mut tree, "focus b; key Right; expect selected c")
        .unwrap();
    // Another widget takes its place for a frame, and what the strip bound is forgotten.
    let other = Widget::new(Decl::named("other", NodeKind::Panel));
    for widget in [&other, &w] {
        let root = Decl::named("root", NodeKind::Panel).child(widget.decl.clone());
        tree.reconcile(&root).unwrap();
        let at = tree.root().and_then(|r| tree.children(r).next()).unwrap();
        run.widgets
            .bind(&mut tree, &mut run.router, at, widget, None)
            .unwrap();
    }
    assert_eq!(run.widgets.selected_tab(&tree, strip), Some(2));
}

#[test]
fn clicking_a_tab_selects_it() {
    let w = tabs("strip", &metrics(), "strip.name", &choices(), 0);
    let mut s = surface(&w, &["strip", "strip/a", "strip/b", "strip/c"]);
    let at = s.at("c");
    s.run(&format!("{at}; down left; up left; expect selected c"));
    assert!(s.log().contains(&"widget tab strip 2"));
}

#[test]
fn the_panel_header_shows_a_title_or_tabs_and_a_close_button() {
    let one = panel_chrome(
        "head",
        &metrics(),
        "panel.hierarchy",
        &[Choice {
            id: "h",
            name_key: "panel.hierarchy",
        }],
        0,
        Some("panel.close"),
    );
    let mut s = surface(&one, &["head", "head/title", "head/close"]);
    let at = s.at("close");
    s.run(&format!("{at}; down left; up left"));
    assert!(s.log().contains(&"command panel.close"));
    let many = panel_chrome("head", &metrics(), "panel.stack", &choices(), 0, None);
    let s2 = surface(&many, &["head", "head/tabs", "head/tabs/b"]);
    let tabs_key = s2.run.names.key("tabs").unwrap();
    assert_eq!(s2.run.widgets.selected_tab(&s2.tree, tabs_key), Some(0));
    let h = s2
        .run
        .router
        .props(s2.run.names.key("b").unwrap())
        .and_then(NodeProps::hit_mode);
    assert_ne!(h, Some(HitMode::Pass));
}

#[test]
fn a_composed_widget_gets_its_layout_props_and_command() {
    use crate::layout::{LayoutStyle, Len};
    use crate::{Decl, NodeKind};
    let row = super::Widget::new(Decl::named("row", NodeKind::Panel).text("r"))
        .with_layout(LayoutStyle::row().sized(Len::Px(70.0), Len::Px(30.0)))
        .with_props(NodeProps::new().focusable(true))
        .with_command("row.open", args())
        .with_access(super::Access {
            selected: Some(true),
            ..super::Access::new(Role::Label, "row")
        });
    let mut s = surface(&row, &["row"]);
    let flags = s.tree.flags(s.node("row")).unwrap();
    assert!(flags.contains(atlas_ui_style::component::StateFlags::SELECTED));
    let r = s.rect("row");
    assert!(
        (r.w - 70.0).abs() < 0.5 && (r.h - 30.0).abs() < 0.5,
        "{r:?}"
    );
    let at = s.at("row");
    s.run(&format!("{at}; down left; up left"));
    assert!(s.log().contains(&"command row.open"), "{:?}", s.log());
}

//! Scenarios for menus, popups and tooltips, driven through the interaction-script harness.

use atlas_reflect::Value;

use super::test_support::{metrics, surface, Surface};
use super::{
    button, menu, menu_bar, menu_button, tooltip_host, with_tooltip, ButtonStyle, MenuEntry,
    MenuItemSpec, Output, Side, Widget,
};
use crate::input::NodeProps;
use crate::layout::{NoMeasure, Rect};
use crate::{Decl, NodeKind};

fn item(id: &str, command: &str, mnemonic: Option<char>) -> MenuEntry {
    let mut i = MenuItemSpec::new(id, &format!("menu.{id}"));
    i.command = Some((command.to_owned(), Value::Struct(Vec::new())));
    i.mnemonic = mnemonic;
    MenuEntry::Item(i)
}

fn bar(disable_open: bool) -> Widget {
    let mut open = MenuItemSpec::new("open", "menu.open");
    open.command = Some(("file.open".into(), Value::Struct(Vec::new())));
    open.mnemonic = Some('o');
    open.enabled = !disable_open;
    let file = vec![
        item("new", "file.new", Some('n')),
        MenuEntry::Item(open),
        MenuEntry::Separator,
        MenuEntry::Submenu {
            id: "recent".into(),
            title_key: "menu.recent".into(),
            entries: vec![
                item("r1", "file.recent1", None),
                item("r2", "file.recent2", None),
            ],
        },
        item("quit", "file.quit", Some('q')),
    ];
    let edit = vec![item("undo", "edit.undo", Some('u'))];
    menu_bar(
        "bar",
        &metrics(),
        "menu.bar",
        &[("file", "menu.file", file), ("edit", "menu.edit", edit)],
    )
}

const PATHS: [&str; 17] = [
    "bar",
    "bar/file",
    "bar/edit",
    "bar/file_menu",
    "bar/file_menu/new",
    "bar/file_menu/open",
    "bar/file_menu/recent",
    "bar/file_menu/quit",
    "bar/file_menu/recent_menu",
    "bar/file_menu/recent_menu/r1",
    "bar/file_menu/recent_menu/r2",
    "bar/edit_menu",
    "bar/edit_menu/undo",
    "bar/file_menu/sep2",
    "bar/file_menu/new/title",
    "bar/file_menu/new/shortcut",
    "bar/file_menu/new/icon",
]; // fixed: the nodes the scenarios name

fn open_surface(disable_open: bool) -> Surface {
    surface(&bar(disable_open), &PATHS)
}

#[test]
fn a_menu_opens_with_the_keyboard_runs_an_item_and_returns_focus() {
    let mut s = open_surface(false);
    s.run("expect closed file_menu; focus file; key Down");
    s.run("expect open file_menu; expect focus new; key Down; expect focus open; key Enter");
    s.run("expect command file.open; expect closed file_menu; expect focus file");
    assert_eq!(
        s.log(),
        vec![
            "focus - -> file program visible",
            "key Down root/bar/file",
            "focus file -> new scope visible",
            "widget opened file_menu",
            "key Down root/bar/file_menu/new",
            "focus new -> open keyboard visible",
            "key Enter root/bar/file_menu/open",
            "activate root/bar/file_menu/open",
            "command file.open",
            "focus open -> file scope visible",
            "widget closed file_menu",
            "widget pressed open",
        ]
    );
}

fn focus_order(s: &Surface) -> Vec<String> {
    s.log()
        .iter()
        .filter(|l| l.starts_with("focus ") && l.ends_with("keyboard visible"))
        .map(|l| {
            l.split(" -> ")
                .nth(1)
                .unwrap_or("")
                .split(' ')
                .next()
                .unwrap_or("")
                .to_owned()
        })
        .collect()
}

#[test]
fn keyboard_navigation_visits_every_enabled_item_once() {
    let mut s = open_surface(true);
    s.run("focus file; key Down");
    for _ in 0..8 {
        s.run("key Down");
    }
    // `open` is disabled and the separator takes no focus; the end of the list stops.
    assert_eq!(focus_order(&s), vec!["recent", "quit"]);
    s.run("expect focus quit");
    for _ in 0..8 {
        s.run("key Up");
    }
    assert_eq!(focus_order(&s)[2..], ["recent", "new"]);
}

#[test]
fn submenus_open_with_right_and_close_with_left_and_escape_closes_one_level() {
    let mut s = open_surface(false);
    s.run("focus file; key Down; focus recent; key Right");
    s.run("expect open recent_menu; expect open file_menu; expect focus r1; key Left");
    s.run("expect closed recent_menu; expect open file_menu; expect focus recent");
    s.run("key Right; key Escape; expect closed recent_menu; expect open file_menu; key Escape; expect closed file_menu; expect focus file");
}

#[test]
fn right_and_left_move_between_menus_of_the_bar() {
    let mut s = open_surface(false);
    s.run("focus file; key Down; focus new; key Left");
    s.run("expect open edit_menu; expect closed file_menu; key Right; expect open file_menu; expect closed edit_menu");
}

#[test]
fn typeahead_jumps_to_the_item_with_the_mnemonic() {
    let mut s = open_surface(false);
    s.run("focus file; key Down; key q; expect focus quit; key n; expect focus new; key o; expect focus open");
}

#[test]
fn a_press_outside_closes_the_menu_and_the_pointer_opens_and_switches_menus() {
    let mut s = open_surface(false);
    let file = s.at("file");
    let edit = s.at("edit");
    s.run(&format!("{file}; down left; up left"));
    s.run("expect open file_menu");
    s.run(&format!(
        "{edit}; expect open edit_menu; expect closed file_menu"
    ));
    s.run("move 700 500; down left; up left; expect closed edit_menu");
    s.run(&format!(
        "{file}; down left; up left; expect open file_menu"
    ));
    let item = s.at("new");
    s.run(&format!(
        "{item}; down left; up left; expect command file.new; expect closed file_menu"
    ));
}

#[test]
fn a_menu_traps_tab_and_restores_focus() {
    let mut s = open_surface(false);
    s.run("focus file; key Down");
    for _ in 0..6 {
        s.run("key Tab");
    }
    let order = focus_order(&s);
    assert!(
        order
            .iter()
            .all(|n| ["new", "open", "recent", "quit"].contains(&n.as_str())),
        "{order:?}"
    );
    s.run("key Escape; expect focus file");
}

#[test]
fn menu_items_carry_their_roles_and_the_open_state() {
    let s = open_surface(false);
    let key = |n: &str| s.run.names.key(n).unwrap();
    let a = s.run.widgets.access(key("file")).unwrap();
    assert_eq!(a.expanded, Some(false));
    let a = s.run.widgets.access(key("open")).unwrap();
    assert_eq!(a.role, super::Role::MenuItem);
    assert!(!a.disabled);
    let r = s
        .run
        .router
        .props(key("new"))
        .and_then(NodeProps::command_id);
    assert_eq!(r, Some("file.new"));
}

#[test]
fn a_popup_flips_above_the_anchor_at_the_bottom_edge_and_stays_inside() {
    let entries = vec![
        item("new", "file.new", None),
        item("open", "file.open", None),
    ];
    let w = menu("ctx", &metrics(), &entries);
    let mut s = surface(&w, &["ctx", "ctx/new"]);
    let key = s.run.names.key("ctx").unwrap();
    let anchor = Rect {
        x: 10.0,
        y: 590.0,
        w: 40.0,
        h: 10.0,
    };
    let mut out = Output::default();
    let opened = s.run.widgets.open_popup(
        &mut s.tree,
        &mut s.run.router,
        key,
        anchor,
        Side::Below,
        None,
        &mut out,
    );
    assert!(opened);
    s.tree.layout_pass(&mut NoMeasure).unwrap();
    let r = s.rect("ctx");
    assert!(r.y + r.h <= anchor.y + 0.01, "above the anchor: {r:?}");
    assert!(
        r.x >= 0.0 && r.y >= 0.0 && r.x + r.w <= 800.0 && r.y + r.h <= 600.0,
        "{r:?}"
    );
    // Near the right edge it shifts left; near the top it opens below.
    s.run
        .widgets
        .close_all(&mut s.tree, &mut s.run.router, &mut out);
    let anchor = Rect {
        x: 790.0,
        y: 10.0,
        w: 8.0,
        h: 10.0,
    };
    s.run.widgets.open_popup(
        &mut s.tree,
        &mut s.run.router,
        key,
        anchor,
        Side::Below,
        None,
        &mut out,
    );
    s.tree.layout_pass(&mut NoMeasure).unwrap();
    let r = s.rect("ctx");
    assert!(
        r.x + r.w <= 800.0 && r.y >= anchor.y + anchor.h - 0.01,
        "{r:?}"
    );
}

fn tip_surface() -> Surface {
    let m = metrics();
    let holder = Widget::new(Decl::named("holder", NodeKind::Panel))
        .child(with_tooltip(
            button("one", &m, ButtonStyle::Secondary, "one", None, None),
            "tip.one",
        ))
        .child(with_tooltip(
            button("two", &m, ButtonStyle::Secondary, "two", None, None),
            "tip.two",
        ))
        .child(tooltip_host("tip", &m));
    surface(
        &holder,
        &["holder", "holder/one", "holder/two", "holder/tip"],
    )
}

#[test]
fn a_tooltip_shows_after_the_delay_and_goes_with_the_pointer() {
    let mut s = tip_surface();
    let (one, two) = (s.at("one"), s.at("two"));
    s.run(&format!(
        "{one}; wait 499; expect no_tooltip; wait 1; expect tooltip one"
    ));
    assert!(s.log().contains(&"widget tooltip one"));
    assert_eq!(s.run.widgets.tooltip().map(|(_, k)| k), Some("tip.one"));
    // The host node is shown, and only one tooltip is ever up.
    assert_eq!(s.tree.is_visible(s.node("tip")), Some(true));
    s.run(&format!(
        "{two}; expect no_tooltip; wait 500; expect tooltip two"
    ));
    s.run("move 700 500; expect no_tooltip");
    assert_eq!(s.tree.is_visible(s.node("tip")), Some(false));
}

#[test]
fn a_press_hides_the_tooltip_and_a_quick_pass_never_shows_one() {
    let mut s = tip_surface();
    let (one, two) = (s.at("one"), s.at("two"));
    s.run(&format!(
        "{one}; wait 300; {two}; wait 300; expect no_tooltip; wait 200; expect tooltip two"
    ));
    s.run("down left; expect no_tooltip; up left");
}

#[test]
fn keyboard_focus_shows_the_tooltip_and_takes_it_away() {
    let mut s = tip_surface();
    s.run("key Tab; expect focus one; wait 499; expect no_tooltip; wait 1; expect tooltip one");
    s.run("key Tab; expect no_tooltip; wait 500; expect tooltip two");
    // The host moving the focus shows none.
    s.run("focus one; wait 600; expect no_tooltip");
    // A press moves the focus with no ring: no tooltip for it.
    s.run("move 700 500; down left; up left; wait 600; expect no_tooltip");
}

#[test]
fn a_shown_tooltip_takes_no_room_and_binding_again_keeps_its_place() {
    let m = metrics();
    let mut holder = Widget::new(Decl::named("holder", NodeKind::Panel));
    for name in ["one", "two"] {
        holder = holder.child(with_tooltip(
            button(name, &m, ButtonStyle::Secondary, name, None, None),
            "tip",
        ));
    }
    let holder = holder.child(tooltip_host("tip", &m));
    let mut s = surface(
        &holder,
        &["holder", "holder/one", "holder/two", "holder/tip"],
    );
    let before = [s.rect("holder"), s.rect("one"), s.rect("two")];
    let one = s.at("one");
    s.run(&format!("{one}; wait 500; expect tooltip one"));
    let placed = s.tree.layout_style(s.node("tip")).unwrap().position;
    let at = s.tree.parent(s.node("one")).unwrap();
    let mut router = crate::InputRouter::new();
    s.run
        .widgets
        .bind(&mut s.tree, &mut router, at, &holder, None)
        .unwrap();
    s.tree.layout_pass(&mut NoMeasure).unwrap();
    assert_eq!(s.tree.layout_style(s.node("tip")).unwrap().position, placed);
    assert_eq!(s.tree.is_visible(s.node("tip")), Some(true));
    assert_eq!(before, [s.rect("holder"), s.rect("one"), s.rect("two")]);
}

#[test]
fn binding_again_keeps_an_open_popup_where_it_was_placed() {
    let entries = vec![item("new", "file.new", None)];
    let w = menu("ctx", &metrics(), &entries);
    let mut s = surface(&w, &["ctx", "ctx/new"]);
    let key = s.run.names.key("ctx").unwrap();
    let anchor = Rect {
        x: 300.0,
        y: 200.0,
        w: 0.0,
        h: 0.0,
    };
    let mut out = Output::default();
    assert!(s.run.widgets.open_popup(
        &mut s.tree,
        &mut s.run.router,
        key,
        anchor,
        Side::Below,
        None,
        &mut out,
    ));
    s.tree.layout_pass(&mut NoMeasure).unwrap();
    let placed = s.rect("ctx");
    // A host binds its widgets after every reconcile.
    let at = s
        .tree
        .root()
        .and_then(|r| s.tree.children(r).next())
        .unwrap();
    s.run
        .widgets
        .bind(&mut s.tree, &mut s.run.router, at, &w, None)
        .unwrap();
    s.tree.layout_pass(&mut NoMeasure).unwrap();
    assert_eq!(s.rect("ctx"), placed);
    assert!(
        (placed.x - 300.0).abs() < 0.5 && (placed.y - 200.0).abs() < 0.5,
        "{placed:?}"
    );
}

#[test]
fn menu_titles_and_text_buttons_are_measured_by_their_text() {
    let s = open_surface(false);
    let title = s.node("file");
    assert!(s.tree.layout_style(title).unwrap().measured);
    let b = button("go", &metrics(), ButtonStyle::Primary, "go", None, None);
    let s = surface(&b, &["go"]);
    assert!(s.tree.layout_style(s.node("go")).unwrap().measured);
    let i = button(
        "ic",
        &metrics(),
        ButtonStyle::Primary,
        "go",
        Some("save"),
        None,
    );
    let s = surface(&i, &["ic"]);
    assert!(!s.tree.layout_style(s.node("ic")).unwrap().measured);
}

#[test]
fn an_open_menu_and_its_submenu_take_the_press_outside_the_stack_they_are_in() {
    let entries = vec![
        item("new", "file.new", None),
        MenuEntry::Submenu {
            id: "more".into(),
            title_key: "menu.more".into(),
            entries: vec![item("deep", "file.deep", None)],
        },
    ];
    // A panel of the dock: 100 by 60, with its menu, in a stack that clips its panels; another
    // panel beside it.
    let mut stack_style = crate::layout::LayoutStyle::column();
    stack_style.width = crate::layout::Len::Px(100.0);
    stack_style.height = crate::layout::Len::Px(60.0);
    let mut panel_style = crate::layout::LayoutStyle::column();
    panel_style.grow = 1.0;
    let panel = Widget::new(Decl::named("panel", NodeKind::Panel))
        .with_layout(panel_style)
        .child(menu("ctx", &metrics(), &entries));
    let stack = Widget::new(Decl::named("stack", NodeKind::TabGroup))
        .with_layout(stack_style)
        .child(panel);
    let holder = Widget::new(Decl::named("holder", NodeKind::Panel)).child(stack);
    let mut s = surface(
        &holder,
        &[
            "holder",
            "holder/stack/panel",
            "holder/stack/panel/ctx",
            "holder/stack/panel/ctx/new",
            "holder/stack/panel/ctx/more",
            "holder/stack/panel/ctx/more_menu",
            "holder/stack/panel/ctx/more_menu/deep",
        ],
    );
    let key = s.run.names.key("ctx").unwrap();
    let anchor = Rect {
        x: 90.0,
        y: 50.0,
        w: 0.0,
        h: 0.0,
    };
    let mut out = Output::default();
    let mut open = |s: &mut Surface| {
        assert!(s.run.widgets.open_popup(
            &mut s.tree,
            &mut s.run.router,
            key,
            anchor,
            Side::Below,
            None,
            &mut out,
        ));
        s.tree.layout_pass(&mut NoMeasure).unwrap();
    };
    open(&mut s);
    let at = s.at("more");
    s.run(&format!("{at}; down left; up left; expect open more_menu"));
    let at = s.at("deep");
    s.run(&format!(
        "{at}; down left; up left; expect command file.deep; expect closed ctx"
    ));
    open(&mut s);
    let at = s.at("new");
    s.run(&format!(
        "{at}; down left; up left; expect command file.new; expect closed ctx"
    ));
    // Closed, its place is the node behind it.
    let r = s.rect("ctx");
    let hit = s.run.router.hit_test(&s.tree, [r.x + 1.0, r.y + 1.0]);
    let hit = hit.and_then(|h| s.tree.local_key(h.node));
    assert_ne!(hit, Some(crate::LocalKey::named("ctx")));
}

#[test]
fn a_menu_button_opens_its_menu_and_runs_the_item() {
    let m = metrics();
    let icon = Widget::new(Decl::named("icon", NodeKind::Image));
    let entries = [item("one", "file.one", None), item("two", "file.two", None)];
    let more = menu_button("more", &m, icon, [28.0, 28.0], "More", "tip.more", &entries);
    let path = [crate::LocalKey::named("open")];
    let style = more.layout_at(&path).expect("the button's own size");
    assert_eq!(style.width, crate::layout::Len::Px(28.0));
    assert!(more.layout_at(&[crate::LocalKey::named("none")]).is_none());
    let holder = Widget::new(Decl::named("holder", NodeKind::Panel)).child(more);
    let mut s = surface(
        &holder,
        &[
            "holder",
            "holder/more/open",
            "holder/more/open_menu",
            "holder/more/open_menu/two",
        ],
    );
    let at = s.at("open");
    s.run(&format!("{at}; down left; up left; expect open open_menu"));
    let at = s.at("two");
    s.run(&format!(
        "{at}; down left; up left; expect command file.two; expect closed open_menu"
    ));
}

#[test]
fn a_pressed_menu_title_leaves_the_focus_where_it_was() {
    let m = metrics();
    let holder = Widget::new(Decl::named("holder", NodeKind::Panel))
        .child(button("one", &m, ButtonStyle::Secondary, "one", None, None))
        .child(bar(false));
    let s = surface(
        &holder,
        &[
            "holder",
            "holder/one",
            "holder/bar/file",
            "holder/bar/edit",
            "holder/bar/file_menu",
            "holder/bar/edit_menu",
            "holder/bar/file_menu/new",
        ],
    );
    let mut s = s;
    let (file, edit) = (s.at("file"), s.at("edit"));
    s.run(&format!(
        "focus one; {file}; down left; up left; expect open file_menu; expect focus new"
    ));
    s.run("key Escape; expect closed file_menu; expect focus one");
    // To the next menu with the pointer, and away.
    s.run(&format!("{file}; down left; up left; {edit}"));
    s.run("expect open edit_menu; move 700 500; down left; up left; expect closed edit_menu");
    // The titles are still reached with the keyboard.
    s.run("focus file; key Down; expect open file_menu; key Escape; expect focus file");
}

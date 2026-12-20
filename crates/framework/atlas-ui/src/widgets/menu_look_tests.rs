//! How a menu looks and what a menu taller than its surface does: the tick, the disabled tone, the
//! room of the shortcuts, the wheel and the keyboard, and the tooltip of a disabled control.

use atlas_ui_style::component::StateFlags;
use atlas_ui_style::ColorRole;

use super::test_support::{metrics, surface, Surface};
use super::{
    button, menu_bar, tooltip_host, with_tooltip, ButtonStyle, MenuEntry, MenuItemSpec, Widget,
};
use crate::layout::{LayoutStyle, NoMeasure};
use crate::{Decl, InputRouter, LocalKey, NodeKind, UiNode};

fn named(id: &str) -> MenuItemSpec {
    MenuItemSpec::new(id, id)
}

/// The part `part` of the item `item`.
fn part(s: &Surface, item: &str, part: &str) -> Option<UiNode> {
    let node = s.node(item);
    s.tree
        .children(node)
        .find(|c| s.tree.local_key(*c) == Some(LocalKey::named(part)))
}

fn opened(entries: Vec<MenuEntry>, paths: &[&str]) -> Surface {
    let bar = menu_bar("bar", &metrics(), "bar", &[("m", "m", entries)]);
    let mut all = vec!["bar", "bar/m", "bar/m_menu"];
    all.extend_from_slice(paths);
    let mut s = surface(&bar, &all);
    s.run("focus m; key Down");
    s.tree.layout_pass(&mut NoMeasure).expect("layout");
    s
}

#[test]
fn a_checked_item_has_a_tick_and_the_others_keep_its_room() {
    let mut on = named("on");
    on.checked = Some(true);
    let mut off = named("off");
    off.checked = Some(false);
    let items = [on, off, named("plain")];
    let s = opened(
        items.into_iter().map(MenuEntry::Item).collect(),
        &["bar/m_menu/on", "bar/m_menu/off", "bar/m_menu/plain"],
    );
    let tick = |item: &str| part(&s, item, "check").expect("room for a tick");
    let text = |item: &str| s.tree.text(tick(item)).unwrap_or_default().to_owned();
    assert_eq!(text("on"), "check");
    assert_eq!(text("off"), "");
    assert_eq!(text("plain"), "");
    let width = |item: &str| s.tree.layout_rect(tick(item)).expect("laid out").w;
    assert!(width("on") > 0.0);
    assert!((width("plain") - width("on")).abs() < f32::EPSILON);

    let none = opened(vec![MenuEntry::Item(named("plain"))], &["bar/m_menu/plain"]);
    assert!(
        part(&none, "plain", "check").is_none(),
        "a menu with nothing to tick has no room for one"
    );
}

#[test]
fn a_disabled_item_and_what_it_holds_take_the_disabled_tone() {
    let mut off = named("off");
    off.enabled = false;
    off.shortcut = Some("F5".into());
    let mut s = opened(
        vec![MenuEntry::Item(off), MenuEntry::Item(named("on"))],
        &["bar/m_menu/off", "bar/m_menu/on"],
    );
    s.tree.style_pass();
    let off_tone = s
        .tree
        .style_context()
        .theme()
        .color(ColorRole::TextDisabled);
    let fg = |s: &Surface, n: &str| {
        let (item, of) = n.split_once('/').expect("a part");
        let node = part(s, item, of).expect("the part");
        s.tree.style(node).expect("a style").fg
    };
    assert_eq!(fg(&s, "off/title"), off_tone);
    assert_eq!(fg(&s, "off/shortcut"), off_tone);
    assert_ne!(fg(&s, "on/title"), off_tone);
    // The command's state changes while the menu is there.
    for (disabled, name) in [(true, "on"), (false, "off")] {
        let key = s.run.names.key(name).expect("a name");
        InputRouter::set_flag(&mut s.tree, key, StateFlags::DISABLED, disabled);
    }
    s.tree.style_pass();
    assert_eq!(fg(&s, "on/title"), off_tone);
    assert_ne!(fg(&s, "off/title"), off_tone);
}

#[test]
fn a_menu_is_as_wide_as_its_longest_title_and_shortcut_need() {
    let mut long = named("a title that is a good deal longer than a menu");
    long.id = "long".into();
    long.shortcut = Some("Ctrl+Shift+F5".into());
    let s = opened(vec![MenuEntry::Item(long)], &[]);
    let short = opened(vec![MenuEntry::Item(named("short"))], &[]);
    assert!(s.rect("m_menu").w > short.rect("m_menu").w + 100.0);
}

fn tall() -> Surface {
    let ids: Vec<String> = (0..40).map(|i| format!("i{i}")).collect();
    let entries = ids.iter().map(|i| MenuEntry::Item(named(i))).collect();
    opened(entries, &["bar/m_menu/i0", "bar/m_menu/i39"])
}

fn inside(s: &Surface, name: &str) -> bool {
    let r = s.rect(name);
    r.y >= 0.0 && r.y + r.h <= 600.0
}

fn lay(s: &mut Surface) {
    s.tree.layout_pass(&mut NoMeasure).expect("layout");
}

#[test]
fn the_wheel_moves_a_menu_taller_than_its_surface_to_both_ends() {
    let mut s = tall();
    assert!(inside(&s, "i0") && !inside(&s, "i39"));
    s.run("move 40 200; wheel 0 200");
    lay(&mut s);
    assert!(!inside(&s, "i0"), "{:?}", s.rect("i0"));
    s.run("wheel 0 4000");
    lay(&mut s);
    assert!(inside(&s, "i39"), "{:?}", s.rect("i39"));
    s.run("wheel 0 -9000");
    lay(&mut s);
    assert!(s.rect("m_menu").y.abs() < f32::EPSILON);
}

#[test]
fn the_keyboard_shows_the_item_it_goes_to() {
    let mut s = tall();
    for (key, end) in [("key Down", "i39"), ("key Up", "i0")] {
        for _ in 0..39 {
            s.run(key);
            lay(&mut s);
        }
        s.run(&format!("expect focus {end}"));
        assert!(inside(&s, end), "{end}: {:?}", s.rect(end));
    }
}

#[test]
fn the_wheel_leaves_a_menu_that_fits_where_it_is() {
    let mut s = opened(vec![MenuEntry::Item(named("one"))], &["bar/m_menu/one"]);
    let before = s.rect("m_menu");
    s.run("move 40 30; wheel 0 200");
    lay(&mut s);
    assert_eq!(s.rect("m_menu"), before);
}

#[test]
fn a_disabled_control_shows_its_tooltip() {
    let m = metrics();
    let mut off = button("off", &m, ButtonStyle::Secondary, "off", None, None);
    if let Some(a) = off.root().access.as_mut() {
        a.disabled = true;
    }
    let holder = Widget::new(Decl::named("holder", NodeKind::Panel))
        .with_layout(LayoutStyle::row())
        .child(with_tooltip(off, "tip.off"))
        .child(button("on", &m, ButtonStyle::Secondary, "on", None, None))
        .child(tooltip_host("tip", &m));
    let mut s = surface(&holder, &["holder", "holder/off", "holder/on"]);
    let (off, on) = (s.at("off"), s.at("on"));
    s.run(&format!("{off}; wait 600"));
    assert_eq!(s.run.widgets.tooltip().map(|t| t.1), Some("tip.off"));
    s.run(&format!("{on}; wait 600"));
    assert_eq!(s.run.widgets.tooltip(), None);
}

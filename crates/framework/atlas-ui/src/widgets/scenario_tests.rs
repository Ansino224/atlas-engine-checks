//! Scenarios that join the parts: a shortcut runs its command, a disabled command's button does
//! nothing, a menu shows the shortcut the binding table reports, and a random menu is walked by
//! the keyboard.

use atlas_reflect::Value;
use atlas_ui_style::component::StateFlags;

use super::test_support::{metrics, surface};
use super::{button, menu, ButtonStyle, MenuEntry, MenuItemSpec, Output, Side, Widget};
use crate::commands::{
    BindingTable, CommandBridge, CommandInfo, CommandTable, Context, Layer, Sequence, Shortcuts,
    When,
};
use crate::layout::Rect;
use crate::test_support::Rng;
use crate::{Decl, NodeKind};

fn table() -> CommandTable {
    let mut t = CommandTable::new();
    let mut save = CommandInfo::new("file.save", "cmd.file.save");
    save.when = Some(When::parse("!play").unwrap());
    t.add(save);
    t
}

fn save_button() -> super::Widget {
    button(
        "save",
        &metrics(),
        ButtonStyle::Primary,
        "cmd.file.save",
        None,
        Some(("file.save", Value::Struct(Vec::new()))),
    )
}

#[test]
fn a_shortcut_runs_the_same_command_as_the_button() {
    let mut s = surface(&save_button(), &["save"]);
    let mut shortcuts = Shortcuts::new();
    shortcuts.table.bind(
        Layer::Default,
        Sequence::parse("Ctrl+S").unwrap(),
        "file.save",
        None,
        None,
    );
    s.run.shortcuts = Some(shortcuts);
    s.run("key ctrl+s; expect command file.save");
    assert_eq!(s.log(), vec!["command file.save"]);
    let at = s.at("save");
    s.clear();
    s.run(&format!(
        "{at}; down left; up left; expect command file.save"
    ));
}

#[test]
fn a_disabled_command_disables_its_button_and_the_shortcut_context_decides() {
    let w = save_button();
    let mut s = surface(&w, &["save"]);
    let t = table();
    let mut bridge = CommandBridge::new();
    let key = s.run.names.key("save").unwrap();
    bridge.bind(
        &mut s.run.router,
        key,
        "file.save",
        Value::Struct(Vec::new()),
    );
    let mut ctx = Context::new();
    ctx.set_bool("play", true);
    bridge.sync(&mut s.tree, &t, &ctx);
    s.run("expect disabled save");
    let at = s.at("save");
    s.run(&format!("{at}; down left; up left; focus save"));
    assert!(
        s.log()
            .iter()
            .all(|l| !l.starts_with("command") && !l.starts_with("widget")),
        "{:?}",
        s.log()
    );
    // The same `when` gates the shortcut.
    let mut shortcuts = Shortcuts::new();
    shortcuts.table.bind(
        Layer::Default,
        Sequence::parse("Ctrl+S").unwrap(),
        "file.save",
        None,
        When::parse("!play").ok(),
    );
    s.run.shortcuts = Some(shortcuts);
    s.run.context = ctx.clone();
    s.run("key ctrl+s");
    assert!(s.log().iter().all(|l| !l.starts_with("command")));
    s.run.context.set_bool("play", false);
    bridge.sync(&mut s.tree, &t, &s.run.context);
    s.run("key ctrl+s; expect command file.save");
}

#[test]
fn a_dropped_command_is_unbound() {
    // The declaration is the model: a node declared with a command and then without one
    // requests nothing, and its old command no longer disables it (L-ui-34).
    let w = save_button();
    let mut s = surface(&w, &["save"]);
    let t = table();
    let mut bridge = CommandBridge::new();
    let at = s.node("save");
    s.run
        .widgets
        .bind(&mut s.tree, &mut s.run.router, at, &w, Some(&mut bridge))
        .unwrap();
    let mut ctx = Context::new();
    ctx.set_bool("play", true);
    bridge.sync(&mut s.tree, &t, &ctx);
    s.run("expect disabled save");

    let plain = button(
        "save",
        &metrics(),
        ButtonStyle::Primary,
        "cmd.file.save",
        None,
        None,
    );
    s.run
        .widgets
        .bind(
            &mut s.tree,
            &mut s.run.router,
            at,
            &plain,
            Some(&mut bridge),
        )
        .unwrap();
    bridge.sync(&mut s.tree, &t, &ctx);
    let key = s.run.names.key("save").unwrap();
    assert_eq!(
        s.run.router.props(key).and_then(|p| p.command_id()),
        None,
        "the router still holds the dropped command"
    );
    assert!(
        !s.tree.flags(at).unwrap().contains(StateFlags::DISABLED),
        "the dropped command still disables the button"
    );
    let pointer = s.at("save");
    s.clear();
    s.run(&format!("{pointer}; down left; up left"));
    assert!(
        s.log().iter().all(|l| !l.starts_with("command")),
        "{:?}",
        s.log()
    );
}

#[test]
fn a_dropped_command_of_a_bare_node_is_unbound() {
    // A node that declares neither props nor access: the bridge alone clears the router's
    // command and the DISABLED flag its last sync set.
    let bound = Widget::new(Decl::named("go", NodeKind::Button))
        .with_command("file.save", Value::Struct(Vec::new()));
    let mut s = surface(&bound, &["go"]);
    let t = table();
    let mut bridge = CommandBridge::new();
    let at = s.node("go");
    s.run
        .widgets
        .bind(
            &mut s.tree,
            &mut s.run.router,
            at,
            &bound,
            Some(&mut bridge),
        )
        .unwrap();
    let mut ctx = Context::new();
    ctx.set_bool("play", true);
    bridge.sync(&mut s.tree, &t, &ctx);
    s.run("expect disabled go");

    let bare = Widget::new(Decl::named("go", NodeKind::Button));
    s.run
        .widgets
        .bind(&mut s.tree, &mut s.run.router, at, &bare, Some(&mut bridge))
        .unwrap();
    bridge.sync(&mut s.tree, &t, &ctx);
    let key = s.run.names.key("go").unwrap();
    assert_eq!(s.run.router.props(key).and_then(|p| p.command_id()), None);
    assert!(!s.tree.flags(at).unwrap().contains(StateFlags::DISABLED));
}

#[test]
fn a_widget_bound_around_another_keeps_the_inner_command() {
    // A host binds its own widget at a node that holds another widget's nodes: what the outer
    // declaration does not name is not its to unbind.
    let w = save_button();
    let mut s = surface(&w, &["save"]);
    let mut bridge = CommandBridge::new();
    let at = s.node("save");
    s.run
        .widgets
        .bind(&mut s.tree, &mut s.run.router, at, &w, Some(&mut bridge))
        .unwrap();
    let root = s.tree.root().unwrap();
    let outer = Widget::new(Decl::named("root", NodeKind::Panel));
    s.run
        .widgets
        .bind(
            &mut s.tree,
            &mut s.run.router,
            root,
            &outer,
            Some(&mut bridge),
        )
        .unwrap();
    let key = s.run.names.key("save").unwrap();
    assert_eq!(
        s.run.router.props(key).and_then(|p| p.command_id()),
        Some("file.save")
    );
    assert_eq!(bridge.bound_keys().collect::<Vec<_>>(), vec![key]);
}

#[test]
fn a_menu_item_shows_the_shortcut_the_binding_table_reports() {
    let mut bindings = BindingTable::new();
    bindings.bind(
        Layer::Default,
        Sequence::parse("Ctrl+S").unwrap(),
        "file.save",
        None,
        None,
    );
    let ctx = Context::new();
    let mut spec = MenuItemSpec::new("save", "cmd.file.save");
    spec.shortcut = bindings.chord_for("file.save", &ctx).map(|c| c.to_string());
    let w = menu("ctx", &metrics(), &[MenuEntry::Item(spec)]);
    let shortcut_text = w.decl.children[0]
        .children
        .iter()
        .find(|c| c.text == "Ctrl+S")
        .map(|c| c.text.clone());
    assert_eq!(shortcut_text.as_deref(), Some("Ctrl+S"));
    // A rebind changes what the next declaration shows.
    bindings.rebind(Layer::User, "file.save", Sequence::parse("F2").unwrap());
    assert_eq!(
        bindings
            .chord_for("file.save", &ctx)
            .map(|c| c.to_string())
            .as_deref(),
        Some("F2")
    );
}

#[test]
fn the_keyboard_visits_every_enabled_item_of_a_random_menu_once_in_order() {
    for seed in 0..60 {
        let mut rng = Rng(seed);
        let count = 2 + rng.below(9) as usize;
        let mut entries = Vec::new();
        let mut enabled = Vec::new();
        let mut paths = vec!["ctx".to_owned()];
        for i in 0..count {
            if rng.below(5) == 0 {
                entries.push(MenuEntry::Separator);
                continue;
            }
            let id = format!("i{i}");
            let mut item = MenuItemSpec::new(&id, "menu.item");
            item.enabled = rng.below(4) != 0;
            if item.enabled {
                enabled.push(id.clone());
            }
            paths.push(format!("ctx/{id}"));
            entries.push(MenuEntry::Item(item));
        }
        if enabled.is_empty() {
            continue;
        }
        let w = menu("ctx", &metrics(), &entries);
        let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
        let mut s = surface(&w, &refs);
        let key = s.run.names.key("ctx").unwrap();
        let mut out = Output::default();
        let anchor = Rect {
            x: 10.0,
            y: 10.0,
            w: 40.0,
            h: 10.0,
        };
        assert!(s.run.widgets.open_popup(
            &mut s.tree,
            &mut s.run.router,
            key,
            anchor,
            Side::Below,
            None,
            &mut out
        ));
        s.tree.layout_pass(&mut crate::layout::NoMeasure).unwrap();
        let mut seen = Vec::new();
        let name_of = |s: &super::test_support::Surface| {
            enabled
                .iter()
                .find(|n| s.run.names.key(n) == s.run.router.focused())
                .cloned()
        };
        seen.extend(name_of(&s));
        for _ in 0..count + 2 {
            s.run("key Down");
            if let Some(n) = name_of(&s) {
                if seen.last() != Some(&n) {
                    seen.push(n);
                }
            }
        }
        assert_eq!(seen, enabled, "seed {seed}");
    }
}

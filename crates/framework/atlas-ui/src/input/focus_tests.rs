//! Focus: tab order, scopes, directional navigation, programmatic focus, reconcile, keys.

use atlas_ui_style::component::StateFlags;

use crate::errors::FOCUS_TARGET_MISSING;
use crate::input::test_support::{boxed, button, feed, key, lay, names, node, put, scene};
use crate::input::{Action, InputEvent, Key, KeyEvent, Modifiers, NavDir, NodeProps};
use crate::{Decl, InputRouter, NodeKind, UiTree, WidgetKey};

const PATHS: [&str; 7] = [
    "root",
    "root/a",
    "root/b",
    "root/c",
    "root/dialog",
    "root/dialog/d1",
    "root/dialog/d2",
]; // fixed: the nodes of the scene

/// root with buttons a, b, c in a row, and a dialog panel holding d1 and d2.
fn row() -> UiTree {
    let dialog = boxed("dialog").child(button("d1")).child(button("d2"));
    let decl = boxed("root")
        .child(button("a"))
        .child(button("b"))
        .child(button("c"))
        .child(dialog);
    let mut tree = scene(&decl);
    for (i, n) in ["a", "b", "c"].iter().enumerate() {
        put(
            &mut tree,
            &format!("root/{n}"),
            [100.0 * i as f32, 0.0, 80.0, 30.0],
        );
    }
    put(&mut tree, "root/dialog", [0.0, 200.0, 300.0, 100.0]);
    put(&mut tree, "root/dialog/d1", [0.0, 0.0, 80.0, 30.0]);
    put(&mut tree, "root/dialog/d2", [100.0, 0.0, 80.0, 30.0]);
    lay(&mut tree);
    tree
}

fn focus_at(
    router: &mut InputRouter,
    tree: &mut UiTree,
    path: &str,
    out: &mut Vec<Action>,
) -> atlas_core::Result<bool> {
    let k = key(tree, path);
    router.focus(tree, k, out)
}

fn push_at(
    router: &mut InputRouter,
    tree: &mut UiTree,
    path: &str,
    fallback: Option<WidgetKey>,
    out: &mut Vec<Action>,
) -> atlas_core::Result<()> {
    let k = key(tree, path);
    router.push_scope(tree, k, fallback, out)
}

fn keys(tree: &UiTree, paths: &[&str]) -> Vec<WidgetKey> {
    paths.iter().map(|p| key(tree, p)).collect()
}

fn press(k: Key) -> InputEvent {
    InputEvent::Key(KeyEvent::press(k))
}

fn shift(k: Key) -> InputEvent {
    InputEvent::Key(KeyEvent::press(k).modifiers(Modifiers::SHIFT))
}

fn focus_lines(log: Vec<String>) -> Vec<String> {
    log.into_iter().filter(|l| l.starts_with("focus")).collect()
}

#[test]
fn tab_order_is_document_order_of_the_focusable_visible_enabled_nodes() {
    let mut tree = row();
    let router = InputRouter::new();
    assert_eq!(
        router.tab_order(&tree),
        keys(
            &tree,
            &[
                "root/a",
                "root/b",
                "root/c",
                "root/dialog/d1",
                "root/dialog/d2"
            ]
        )
    );
    tree.set_visible(node(&tree, "root/b"), false).unwrap();
    tree.set_flags(node(&tree, "root/c"), StateFlags::DISABLED)
        .unwrap();
    tree.set_visible(node(&tree, "root/dialog"), false).unwrap();
    assert_eq!(router.tab_order(&tree), keys(&tree, &["root/a"]));
}

#[test]
fn tab_index_overrides_the_document_order() {
    let tree = row();
    let mut router = InputRouter::new();
    router.set_props(key(&tree, "root/a"), NodeProps::new().tab_index(2));
    router.set_props(key(&tree, "root/c"), NodeProps::new().tab_index(1));
    router.set_props(key(&tree, "root/dialog/d1"), NodeProps::new().tab_index(-1));
    assert_eq!(
        router.tab_order(&tree),
        keys(&tree, &["root/c", "root/a", "root/b", "root/dialog/d2"])
    );
}

#[test]
fn tab_moves_forward_and_wraps_and_shift_tab_goes_back() {
    let mut tree = row();
    let n = names(&tree, &PATHS);
    let mut router = InputRouter::new();
    focus_at(&mut router, &mut tree, "root/dialog/d2", &mut Vec::new()).unwrap();
    let log = feed(&mut router, &mut tree, &n, &[press(Key::Tab)]);
    assert_eq!(focus_lines(log), ["focus d2 -> a keyboard visible"]);
    let log = feed(&mut router, &mut tree, &n, &[shift(Key::Tab)]);
    assert_eq!(focus_lines(log), ["focus a -> d2 keyboard visible"]);
    let order = router.tab_order(&tree);
    let mut seen = Vec::new();
    for _ in 0..order.len() {
        feed(&mut router, &mut tree, &n, &[press(Key::Tab)]);
        seen.push(router.focused().unwrap());
    }
    let mut sorted = seen.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), order.len(), "every focusable exactly once");
    assert_eq!(router.focused(), Some(key(&tree, "root/dialog/d2")));
}

#[test]
fn focus_ring_shows_after_keyboard_and_not_after_a_press() {
    let mut tree = row();
    let n = names(&tree, &PATHS);
    let mut router = InputRouter::new();
    let a = node(&tree, "root/a");
    let down = crate::input::test_support::ptr(crate::input::PointerKind::Down, 10.0, 10.0, 0);
    feed(&mut router, &mut tree, &n, &[down]);
    assert_eq!(router.focused(), Some(key(&tree, "root/a")));
    assert!(!router.focus_visible());
    assert!(!tree.flags(a).unwrap().contains(StateFlags::FOCUSED));
    feed(&mut router, &mut tree, &n, &[press(Key::Tab)]);
    assert!(router.focus_visible());
    assert!(tree
        .flags(node(&tree, "root/b"))
        .unwrap()
        .contains(StateFlags::FOCUSED));
    assert!(!tree.flags(a).unwrap().contains(StateFlags::FOCUSED));
}

#[test]
fn a_scope_traps_tab_and_closing_it_restores_the_previous_focus() {
    let mut tree = row();
    let n = names(&tree, &PATHS);
    let mut router = InputRouter::new();
    let mut out = Vec::new();
    focus_at(&mut router, &mut tree, "root/b", &mut out).unwrap();
    push_at(&mut router, &mut tree, "root/dialog", None, &mut out).unwrap();
    assert_eq!(router.focused(), Some(key(&tree, "root/dialog/d1")));
    assert_eq!(router.active_scope(), Some(key(&tree, "root/dialog")));
    for _ in 0..5 {
        feed(&mut router, &mut tree, &n, &[press(Key::Tab)]);
        let f = router.focused().unwrap();
        assert!(f == key(&tree, "root/dialog/d1") || f == key(&tree, "root/dialog/d2"));
    }
    assert_eq!(
        router.tab_order(&tree),
        keys(&tree, &["root/dialog/d1", "root/dialog/d2"])
    );
    out.clear();
    assert!(router.pop_scope(&mut tree, &mut out));
    assert_eq!(router.focused(), Some(key(&tree, "root/b")));
    assert!(matches!(
        out.last(),
        Some(Action::FocusChanged {
            reason: crate::input::FocusReason::Scope,
            ..
        })
    ));
    assert!(!router.pop_scope(&mut tree, &mut out), "no scope is left");
}

#[test]
fn focus_outside_the_active_scope_is_refused() {
    let mut tree = row();
    let mut router = InputRouter::new();
    let mut out = Vec::new();
    push_at(&mut router, &mut tree, "root/dialog", None, &mut out).unwrap();
    assert!(!focus_at(&mut router, &mut tree, "root/a", &mut out).unwrap());
}

#[test]
fn move_focus_shows_the_ring_and_keeps_the_scope() {
    let mut tree = row();
    let n = names(&tree, &PATHS);
    let mut router = InputRouter::new();
    let mut out = Vec::new();
    // After a pointer press the ring is hidden; a move shows it, as a key does.
    let down = crate::input::test_support::ptr(crate::input::PointerKind::Down, 10.0, 10.0, 0);
    feed(&mut router, &mut tree, &n, &[down]);
    assert!(!router.focus_visible());
    let b = key(&tree, "root/b");
    assert!(router.move_focus(&mut tree, b, &mut out).unwrap());
    assert_eq!(router.focused(), Some(b));
    assert!(router.focus_visible());
    assert!(tree
        .flags(node(&tree, "root/b"))
        .unwrap()
        .contains(StateFlags::FOCUSED));
    assert!(matches!(
        out.last(),
        Some(Action::FocusChanged {
            reason: crate::input::FocusReason::Keyboard,
            visible: true,
            ..
        })
    ));
    // Outside the active scope it is refused; a node that does not exist is an error.
    push_at(&mut router, &mut tree, "root/dialog", None, &mut out).unwrap();
    let a = key(&tree, "root/a");
    assert!(!router.move_focus(&mut tree, a, &mut out).unwrap());
    assert_eq!(router.focused(), Some(key(&tree, "root/dialog/d1")));
    let gone = WidgetKey::root(crate::LocalKey::named("gone"), NodeKind::Button);
    let error = router.move_focus(&mut tree, gone, &mut out).unwrap_err();
    assert_eq!(error.code(), FOCUS_TARGET_MISSING.code);
}

#[test]
fn closing_a_scope_whose_restore_target_is_gone_uses_the_fallback() {
    let mut tree = row();
    let mut router = InputRouter::new();
    let mut out = Vec::new();
    focus_at(&mut router, &mut tree, "root/c", &mut out).unwrap();
    push_at(&mut router, &mut tree, "root/dialog", None, &mut out).unwrap();
    let decl = boxed("root")
        .child(button("a"))
        .child(button("b"))
        .child(boxed("dialog").child(button("d1")).child(button("d2")));
    tree.reconcile(&decl).unwrap();
    router.after_reconcile(&mut tree, &mut out);
    assert!(router.pop_scope(&mut tree, &mut out));
    assert_eq!(router.focused(), Some(key(&tree, "root/a")));
}

#[test]
fn directional_navigation_picks_the_nearest_in_the_direction() {
    let decl = boxed("root")
        .child(button("diag"))
        .child(button("far"))
        .child(button("tr"))
        .child(button("tl"))
        .child(button("bl"));
    let mut tree = scene(&decl);
    put(&mut tree, "root/diag", [60.0, 80.0, 80.0, 30.0]);
    put(&mut tree, "root/far", [400.0, 0.0, 80.0, 30.0]);
    put(&mut tree, "root/tr", [100.0, 0.0, 80.0, 30.0]);
    put(&mut tree, "root/tl", [0.0, 0.0, 80.0, 30.0]);
    put(&mut tree, "root/bl", [0.0, 100.0, 80.0, 30.0]);
    lay(&mut tree);
    let router = InputRouter::new();
    let tl = key(&tree, "root/tl");
    assert_eq!(
        router.focus_direction(&tree, tl, NavDir::Right),
        Some(key(&tree, "root/tr"))
    );
    assert_eq!(
        router.focus_direction(&tree, tl, NavDir::Down),
        Some(key(&tree, "root/bl"))
    );
    assert_eq!(router.focus_direction(&tree, tl, NavDir::Left), None);
    assert_eq!(router.focus_direction(&tree, tl, NavDir::Up), None);
    assert_eq!(
        router.focus_direction(&tree, key(&tree, "root/tr"), NavDir::Right),
        Some(key(&tree, "root/far"))
    );
    assert_eq!(
        router.focus_direction(&tree, key(&tree, "root/far"), NavDir::Left),
        Some(key(&tree, "root/tr"))
    );
}

#[test]
fn arrow_keys_move_focus_only_inside_a_directional_composite() {
    let mut tree = row();
    let n = names(&tree, &PATHS);
    let mut router = InputRouter::new();
    let mut out = Vec::new();
    focus_at(&mut router, &mut tree, "root/a", &mut out).unwrap();
    let log = feed(&mut router, &mut tree, &n, &[press(Key::Right)]);
    assert!(focus_lines(log).is_empty());
    router.set_props(key(&tree, "root"), NodeProps::new().directional());
    let log = feed(&mut router, &mut tree, &n, &[press(Key::Right)]);
    assert_eq!(focus_lines(log), ["focus a -> b keyboard visible"]);
}

#[test]
fn focusing_a_missing_node_is_the_error_ui_0006() {
    let mut tree = row();
    let mut router = InputRouter::new();
    let mut out = Vec::new();
    let missing = WidgetKey::root(crate::LocalKey::named("nowhere"), NodeKind::Button);
    let err = router.focus(&mut tree, missing, &mut out).unwrap_err();
    assert_eq!(err.code(), FOCUS_TARGET_MISSING.code);
    let err = router
        .push_scope(&mut tree, missing, None, &mut out)
        .unwrap_err();
    assert_eq!(err.code(), FOCUS_TARGET_MISSING.code);
    assert_eq!(router.focused(), None);
    assert!(out.is_empty());
}

#[test]
fn a_node_that_cannot_take_focus_is_refused_without_an_error() {
    let mut tree = row();
    let mut router = InputRouter::new();
    let mut out = Vec::new();
    assert!(!focus_at(&mut router, &mut tree, "root/dialog", &mut out).unwrap());
    tree.set_flags(node(&tree, "root/a"), StateFlags::DISABLED)
        .unwrap();
    assert!(!focus_at(&mut router, &mut tree, "root/a", &mut out).unwrap());
}

#[test]
fn focus_survives_a_reconcile_by_key() {
    let mut tree = row();
    let mut router = InputRouter::new();
    let mut out = Vec::new();
    focus_at(&mut router, &mut tree, "root/b", &mut out).unwrap();
    out.clear();
    let decl = boxed("root")
        .child(button("c"))
        .child(button("new"))
        .child(button("b"))
        .child(button("a"));
    tree.reconcile(&decl).unwrap();
    router.after_reconcile(&mut tree, &mut out);
    assert!(out.is_empty(), "{out:?}");
    assert_eq!(router.focused(), Some(key(&tree, "root/b")));
}

#[test]
fn a_removed_focused_node_moves_focus_to_the_fallback_and_says_so() {
    let mut tree = row();
    let n = names(&tree, &PATHS);
    let mut router = InputRouter::new();
    let mut out = Vec::new();
    let b = key(&tree, "root/b");
    router.focus(&mut tree, b, &mut out).unwrap();
    tree.reconcile(&boxed("root").child(button("a")).child(button("c")))
        .unwrap();
    out.clear();
    router.after_reconcile(&mut tree, &mut out);
    let lines: Vec<_> = out.iter().map(|a| n.describe(a)).collect();
    assert_eq!(lines, ["focus b -> a lost visible"]);
    assert_eq!(router.focused(), Some(key(&tree, "root/a")));
}

#[test]
fn a_scope_fallback_is_used_when_the_focused_node_goes() {
    let mut tree = row();
    let mut router = InputRouter::new();
    let mut out = Vec::new();
    let d2 = key(&tree, "root/dialog/d2");
    push_at(&mut router, &mut tree, "root/dialog", Some(d2), &mut out).unwrap();
    assert_eq!(router.focused(), Some(d2));
    focus_at(&mut router, &mut tree, "root/dialog/d1", &mut out).unwrap();
    let decl = boxed("root")
        .child(button("a"))
        .child(boxed("dialog").child(button("d2")));
    tree.reconcile(&decl).unwrap();
    router.after_reconcile(&mut tree, &mut out);
    assert_eq!(router.focused(), Some(d2));
}

#[test]
fn keys_go_to_the_focused_node_and_bubble() {
    let mut tree = row();
    let n = names(&tree, &PATHS);
    let mut router = InputRouter::new();
    let mut out = Vec::new();
    focus_at(&mut router, &mut tree, "root/dialog/d1", &mut out).unwrap();
    let log = feed(&mut router, &mut tree, &n, &[press(Key::F(5))]);
    assert_eq!(log, ["key F(5) root/dialog/d1"]);
    let log = feed(&mut router, &mut tree, &n, &[InputEvent::Text("hi".into())]);
    assert_eq!(log, ["text hi root/dialog/d1"]);
}

#[test]
fn enter_and_space_activate_the_focused_node_and_request_its_command() {
    let mut tree = row();
    let n = names(&tree, &PATHS);
    let mut router = InputRouter::new();
    let mut out = Vec::new();
    router.set_props(key(&tree, "root/a"), NodeProps::new().command("file.save"));
    focus_at(&mut router, &mut tree, "root/a", &mut out).unwrap();
    let log = feed(&mut router, &mut tree, &n, &[press(Key::Enter)]);
    assert_eq!(
        log,
        ["key Enter root/a", "activate root/a", "command file.save"]
    );
    let log = feed(&mut router, &mut tree, &n, &[press(Key::Space)]);
    assert_eq!(log.last().map(String::as_str), Some("command file.save"));
    let mut repeat = KeyEvent::press(Key::Enter);
    repeat.repeat = true;
    let log = feed(&mut router, &mut tree, &n, &[InputEvent::Key(repeat)]);
    assert_eq!(log, ["key Enter root/a"], "a repeat does not activate");
    let log = feed(
        &mut router,
        &mut tree,
        &n,
        &[InputEvent::Key(KeyEvent::press(Key::Enter).release())],
    );
    assert_eq!(log, ["keyup Enter root/a"]);
}

#[test]
fn a_text_input_is_not_activated_by_space() {
    let decl = boxed("root").child(Decl::named("t", NodeKind::TextInput));
    let mut tree = scene(&decl);
    put(&mut tree, "root/t", [0.0, 0.0, 100.0, 30.0]);
    lay(&mut tree);
    let n = names(&tree, &["root", "root/t"]);
    let mut router = InputRouter::new();
    focus_at(&mut router, &mut tree, "root/t", &mut Vec::new()).unwrap();
    let log = feed(&mut router, &mut tree, &n, &[press(Key::Space)]);
    assert_eq!(log, ["key Space root/t"]);
    assert!(
        tree.flags(node(&tree, "root/t"))
            .unwrap()
            .contains(StateFlags::FOCUSED),
        "a text input always shows its ring"
    );
}

#[test]
fn a_focused_node_that_keeps_tab_gets_it_and_keeps_the_focus() {
    let mut tree = row();
    let n = names(&tree, &PATHS);
    let mut router = InputRouter::new();
    let mut out = Vec::new();
    router.set_props(key(&tree, "root/b"), NodeProps::new().keeps_tab());
    focus_at(&mut router, &mut tree, "root/b", &mut out).unwrap();
    let log = feed(&mut router, &mut tree, &n, &[press(Key::Tab)]);
    assert_eq!(log, ["key Tab root/b"], "no focus move");
    assert_eq!(router.focused(), Some(key(&tree, "root/b")));
    // Shift and Tab too; another node without the property still moves on.
    let log = feed(&mut router, &mut tree, &n, &[shift(Key::Tab)]);
    assert_eq!(log, ["key Tab root/b"]);
    focus_at(&mut router, &mut tree, "root/a", &mut out).unwrap();
    let log = feed(&mut router, &mut tree, &n, &[press(Key::Tab)]);
    assert_eq!(focus_lines(log), ["focus a -> b keyboard visible"]);
}

#[test]
fn a_scope_opened_with_no_focus_gives_back_none() {
    let mut tree = row();
    let mut router = InputRouter::new();
    let mut out = Vec::new();
    push_at(&mut router, &mut tree, "root/dialog", None, &mut out).unwrap();
    assert_eq!(router.focused(), Some(key(&tree, "root/dialog/d1")));
    assert!(router.pop_scope(&mut tree, &mut out));
    assert_eq!(router.focused(), None);
}

#[test]
fn a_node_focused_by_a_call_that_goes_gives_the_focus_back() {
    let without_b = || {
        boxed("root")
            .child(button("a"))
            .child(button("c"))
            .child(boxed("dialog").child(button("d1")).child(button("d2")))
    };
    // A field the host opened over a control: the control has the focus again.
    let mut tree = row();
    let mut router = InputRouter::new();
    let mut out = Vec::new();
    focus_at(&mut router, &mut tree, "root/c", &mut out).unwrap();
    focus_at(&mut router, &mut tree, "root/b", &mut out).unwrap();
    tree.reconcile(&without_b()).unwrap();
    router.after_reconcile(&mut tree, &mut out);
    assert_eq!(router.focused(), Some(key(&tree, "root/c")));
    // Two such fields, one after the other: to the last control before them.
    let mut tree = row();
    let mut router = InputRouter::new();
    focus_at(&mut router, &mut tree, "root/c", &mut out).unwrap();
    focus_at(&mut router, &mut tree, "root/b", &mut out).unwrap();
    focus_at(&mut router, &mut tree, "root/b", &mut out).unwrap();
    tree.reconcile(&without_b()).unwrap();
    router.after_reconcile(&mut tree, &mut out);
    assert_eq!(router.focused(), Some(key(&tree, "root/c")), "asked twice");
    // The person went on with the keyboard: what goes then falls back as ever.
    let mut tree = row();
    let mut router = InputRouter::new();
    focus_at(&mut router, &mut tree, "root/c", &mut out).unwrap();
    focus_at(&mut router, &mut tree, "root/a", &mut out).unwrap();
    router.handle(&mut tree, &press(Key::Tab), &mut out);
    assert_eq!(router.focused(), Some(key(&tree, "root/b")));
    tree.reconcile(&without_b()).unwrap();
    router.after_reconcile(&mut tree, &mut out);
    assert_eq!(router.focused(), Some(key(&tree, "root/a")));
}

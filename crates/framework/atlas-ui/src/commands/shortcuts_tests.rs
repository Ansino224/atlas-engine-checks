//! The shortcut dispatcher and the key route: single chords, two-step chords with a timeout,
//! and the order widget, scope, global.

use super::bindings::Layer;
use super::chord::Sequence;
use super::route::route_key;
use super::shortcuts::{KeyOutcome, Shortcuts};
use super::when::Context;
use crate::input::test_support::{boxed, button, key, lay, names, put, scene};
use crate::input::{Action, Key, KeyEvent, Modifiers, NodeProps};
use crate::test_support::Rng;
use crate::{Decl, InputRouter, NodeKind};

fn seq(text: &str) -> Sequence {
    Sequence::parse(text).unwrap()
}

fn press(key: Key, mods: Modifiers) -> KeyEvent {
    KeyEvent::press(key).modifiers(mods)
}

const CTRL: Modifiers = Modifiers::CTRL;

fn shortcuts() -> Shortcuts {
    let mut s = Shortcuts::new();
    s.table.bind(
        Layer::Default,
        seq("Ctrl+Shift+P"),
        "app.palette",
        None,
        None,
    );
    s.table.bind(
        Layer::Default,
        seq("Ctrl+K Ctrl+S"),
        "app.shortcuts",
        None,
        None,
    );
    s.table
        .bind(Layer::Default, seq("Ctrl+S"), "file.save", None, None);
    s
}

#[test]
fn a_bound_chord_runs_its_command() {
    let mut s = shortcuts();
    let ctx = Context::new();
    let ev = press(Key::Char('P'), CTRL.with(Modifiers::SHIFT));
    assert_eq!(s.key(&ev, &ctx, 0), KeyOutcome::Run("app.palette".into()));
    assert_eq!(
        s.key(&press(Key::Char('q'), CTRL), &ctx, 1),
        KeyOutcome::Unbound
    );
    assert_eq!(s.key(&ev.release(), &ctx, 2), KeyOutcome::Unbound);
}

#[test]
fn a_two_step_chord_waits_and_then_runs() {
    let mut s = shortcuts();
    let ctx = Context::new();
    assert_eq!(
        s.key(&press(Key::Char('k'), CTRL), &ctx, 100),
        KeyOutcome::Pending
    );
    assert!(s.pending(150).is_some());
    assert_eq!(
        s.key(&press(Key::Char('s'), CTRL), &ctx, 200),
        KeyOutcome::Run("app.shortcuts".into())
    );
    assert!(s.pending(201).is_none());
}

#[test]
fn a_wrong_second_chord_cancels_and_is_swallowed() {
    let mut s = shortcuts();
    let ctx = Context::new();
    s.key(&press(Key::Char('k'), CTRL), &ctx, 0);
    assert_eq!(
        s.key(&press(Key::Char('d'), CTRL), &ctx, 10),
        KeyOutcome::Cancelled
    );
    assert!(s.pending(11).is_none());
    // The next chord starts fresh.
    assert_eq!(
        s.key(&press(Key::Char('s'), CTRL), &ctx, 20),
        KeyOutcome::Run("file.save".into())
    );
}

#[test]
fn the_pending_chord_times_out() {
    let mut s = shortcuts();
    let ctx = Context::new();
    let t = s.timeout_ms();
    s.key(&press(Key::Char('k'), CTRL), &ctx, 1000);
    assert!(s.pending(1000 + t - 1).is_some());
    assert!(s.pending(1000 + t).is_none());
    assert!(s.tick(1000 + t));
    assert!(!s.tick(1000 + t));
    // A late second chord is a fresh first chord, not the end of the sequence.
    s.key(&press(Key::Char('k'), CTRL), &ctx, 5000);
    assert_eq!(
        s.key(&press(Key::Char('s'), CTRL), &ctx, 5000 + t + 1),
        KeyOutcome::Run("file.save".into())
    );
}

#[test]
fn a_timeout_never_leaves_a_pending_state_on_random_input() {
    for seed in 0..200 {
        let mut rng = Rng(seed);
        let mut s = shortcuts();
        let ctx = Context::new();
        let t = s.timeout_ms();
        let mut now = 0u64;
        for _ in 0..40 {
            now += rng.below(t * 2);
            let key = [Key::Char('k'), Key::Char('s'), Key::Char('x')][rng.below(3) as usize];
            let out = s.key(&press(key, CTRL), &ctx, now);
            assert_eq!(
                out == KeyOutcome::Pending,
                s.pending(now).is_some(),
                "seed {seed}"
            );
            // Past the timeout nothing is pending, and tick agrees.
            let later = now + t;
            assert!(s.pending(later).is_none(), "seed {seed}");
            s.tick(later);
            assert!(
                s.pending(later).is_none(),
                "seed {seed}: pending after tick"
            );
            now = later;
        }
    }
}

#[test]
fn resolution_is_deterministic_and_the_last_layer_wins() {
    for seed in 0..100 {
        let build = |rng: &mut Rng| {
            let mut s = Shortcuts::new();
            for i in 0..8 {
                let layer = [Layer::Default, Layer::User, Layer::Project][rng.below(3) as usize];
                s.table
                    .bind(layer, seq("Ctrl+J"), &format!("c.n{i}"), None, None);
            }
            s
        };
        let (mut a, mut b) = (build(&mut Rng(seed)), build(&mut Rng(seed)));
        let ctx = Context::new();
        let ev = press(Key::Char('j'), CTRL);
        let first = a.key(&ev, &ctx, 0);
        assert_eq!(first, b.key(&ev, &ctx, 0), "seed {seed}");
        let KeyOutcome::Run(winner) = first else {
            panic!("bound")
        };
        let rows = a.table.entries();
        let top = rows.iter().map(|e| e.layer).max().unwrap();
        let last_of_top = rows.iter().rev().find(|e| e.layer == top).unwrap();
        assert_eq!(winner, last_of_top.command, "seed {seed}");
    }
}

// ---- the route --------------------------------------------------------------------------------

fn surface() -> (crate::UiTree, InputRouter) {
    let decl = boxed("root")
        .child(button("btn"))
        .child(Decl::named("field", NodeKind::TextInput))
        .child(button("pop"));
    let mut tree = scene(&decl);
    put(&mut tree, "root/btn", [0.0, 0.0, 100.0, 40.0]);
    put(&mut tree, "root/field", [0.0, 50.0, 100.0, 40.0]);
    put(&mut tree, "root/pop", [0.0, 100.0, 100.0, 40.0]);
    lay(&mut tree);
    let mut router = InputRouter::new();
    let k = key(&tree, "root/pop");
    router.set_props(k, NodeProps::new().takes_keys());
    (tree, router)
}

fn route(
    router: &mut InputRouter,
    tree: &mut crate::UiTree,
    s: &mut Shortcuts,
    ctx: &Context,
    ev: KeyEvent,
    now: u64,
) -> Vec<Action> {
    let mut out = Vec::new();
    route_key(router, tree, s, ctx, &ev, now, &mut out);
    out
}

#[test]
fn an_unhandled_chord_reaches_the_dispatcher_and_not_the_router() {
    let (mut tree, mut router) = surface();
    let nm = names(&tree, &["root", "btn", "field", "pop"]);
    let mut s = shortcuts();
    let ctx = Context::new();
    let k = key(&tree, "root/btn");
    router.focus(&mut tree, k, &mut Vec::new()).unwrap();
    let out = route(
        &mut router,
        &mut tree,
        &mut s,
        &ctx,
        press(Key::Char('s'), CTRL),
        0,
    );
    let log: Vec<String> = out.iter().map(|a| nm.describe(a)).collect();
    assert_eq!(log, vec!["command file.save"]);
}

#[test]
fn a_text_field_keeps_its_own_chords_but_not_the_others() {
    let (mut tree, mut router) = surface();
    let nm = names(&tree, &["root", "btn", "field", "pop"]);
    let mut s = shortcuts();
    let ctx = Context::new();
    s.table.bind(
        Layer::Default,
        seq("Ctrl+C"),
        "edit.copy_selection",
        None,
        None,
    );
    s.table.bind(Layer::Default, seq("A"), "tool.a", None, None);
    let k = key(&tree, "root/field");
    router.focus(&mut tree, k, &mut Vec::new()).unwrap();
    // Ctrl+C and plain letters belong to the field: the router sees them.
    for ev in [
        press(Key::Char('c'), CTRL),
        press(Key::Char('a'), Modifiers::NONE),
    ] {
        let out = route(&mut router, &mut tree, &mut s, &ctx, ev, 0);
        let log: Vec<String> = out.iter().map(|a| nm.describe(a)).collect();
        assert_eq!(log.len(), 1, "{log:?}");
        assert!(log[0].starts_with("key "), "{log:?}");
    }
    // Ctrl+S is not an editing chord: it runs the command.
    let out = route(
        &mut router,
        &mut tree,
        &mut s,
        &ctx,
        press(Key::Char('s'), CTRL),
        1,
    );
    assert_eq!(nm.describe(&out[0]), "command file.save");
}

#[test]
fn a_widget_that_takes_keys_gets_the_plain_ones_first() {
    let (mut tree, mut router) = surface();
    let nm = names(&tree, &["root", "btn", "field", "pop"]);
    let mut s = shortcuts();
    s.table
        .bind(Layer::Default, seq("Escape"), "selection.clear", None, None);
    let ctx = Context::new();
    let k = key(&tree, "root/pop");
    router.focus(&mut tree, k, &mut Vec::new()).unwrap();
    let out = route(
        &mut router,
        &mut tree,
        &mut s,
        &ctx,
        press(Key::Escape, Modifiers::NONE),
        0,
    );
    assert!(nm.describe(&out[0]).starts_with("key Escape"), "{out:?}");
    // Elsewhere the same key runs the global binding.
    let k = key(&tree, "root/btn");
    router.focus(&mut tree, k, &mut Vec::new()).unwrap();
    let out = route(
        &mut router,
        &mut tree,
        &mut s,
        &ctx,
        press(Key::Escape, Modifiers::NONE),
        1,
    );
    assert_eq!(nm.describe(&out[0]), "command selection.clear");
}

#[test]
fn a_pending_first_chord_is_swallowed_and_unbound_keys_fall_through() {
    let (mut tree, mut router) = surface();
    let mut s = shortcuts();
    let ctx = Context::new();
    let out = route(
        &mut router,
        &mut tree,
        &mut s,
        &ctx,
        press(Key::Char('k'), CTRL),
        0,
    );
    assert!(out.is_empty());
    let out = route(
        &mut router,
        &mut tree,
        &mut s,
        &ctx,
        press(Key::Tab, Modifiers::NONE),
        5000,
    );
    assert!(out.iter().any(|a| matches!(a, Action::FocusChanged { .. })));
}

#[test]
fn an_open_menu_takes_the_plain_keys_with_nothing_of_it_focused() {
    let (mut tree, mut router) = surface();
    let nm = names(&tree, &["root", "btn", "field", "pop"]);
    let mut s = shortcuts();
    s.table.bind(Layer::Default, seq("A"), "tool.a", None, None);
    let ctx = Context::new();
    let k = key(&tree, "root/pop");
    router
        .push_scope(&mut tree, k, None, &mut Vec::new())
        .unwrap();
    router.blur(&mut tree, &mut Vec::new());
    let out = route(
        &mut router,
        &mut tree,
        &mut s,
        &ctx,
        press(Key::Char('a'), Modifiers::NONE),
        0,
    );
    assert!(nm.describe(&out[0]).starts_with("key "), "{out:?}");
}

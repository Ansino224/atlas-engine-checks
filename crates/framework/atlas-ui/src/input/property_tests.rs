//! Seeded property tests on random trees: hit testing, tab order, directional navigation,
//! capture and determinism. The generator is the crate's own `SplitMix64`.

use atlas_ui_style::component::StateFlags;

use crate::input::props::hit_mode;
use crate::input::test_support::lay;
use crate::input::{
    Action, Button, HitMode, InputEvent, Key, KeyEvent, Modifiers, NavDir, NodeProps, PointerEvent,
    PointerKind,
};
use crate::layout::{Edges, LayoutStyle, LayoutSurface, Len, Position};
use crate::test_support::Rng;
use crate::{Decl, InputRouter, LocalKey, NodeKind, UiNode, UiTree};

const SEEDS: u64 = 120; // fixed: random trees per property
const POINTS: usize = 60; // fixed: probe points per tree
const KINDS: [NodeKind; 5] = [
    NodeKind::Panel,
    NodeKind::Button,
    NodeKind::Scroll,
    NodeKind::Container,
    NodeKind::Label,
]; // fixed: the kinds the generator draws

fn decl(rng: &mut Rng, depth: u32, id: u64) -> Decl {
    let kind = if depth == 0 {
        NodeKind::Panel
    } else {
        KINDS[rng.below(5) as usize]
    };
    let mut d = Decl::new(LocalKey::from_id(id), kind);
    if depth < 4 {
        for i in 0..rng.below(4) {
            d = d.child(decl(rng, depth + 1, i));
        }
    }
    d
}

fn place(tree: &mut UiTree, node: UiNode, rng: &mut Rng, root: bool) {
    let mut style = if root {
        LayoutStyle::column().sized(Len::Px(800.0), Len::Px(600.0))
    } else {
        let (w, h) = (20.0 + rng.below(300) as f32, 20.0 + rng.below(300) as f32);
        let mut s = LayoutStyle::column().sized(Len::Px(w), Len::Px(h));
        s.position = Position::Absolute(Edges {
            start: Len::Px(rng.below(400) as f32),
            end: Len::Auto,
            top: Len::Px(rng.below(300) as f32),
            bottom: Len::Auto,
        });
        s
    };
    style.shrink = 0.0;
    tree.set_layout_style(node, style).expect("a valid style");
    let kids: Vec<_> = tree.children(node).collect();
    for kid in kids {
        place(tree, kid, rng, false);
    }
}

fn all_nodes(tree: &UiTree) -> Vec<UiNode> {
    let mut out = Vec::new();
    let mut stack: Vec<UiNode> = tree.root().into_iter().collect();
    while let Some(n) = stack.pop() {
        out.push(n);
        let mut kids: Vec<_> = tree.children(n).collect();
        kids.reverse();
        stack.extend(kids);
    }
    out
}

/// A random tree, router properties and states, laid out, with some nodes scrolled.
fn world(seed: u64) -> (UiTree, InputRouter, Rng) {
    let mut rng = Rng(seed.wrapping_mul(0x1234_5679) ^ 0xABCD);
    let d = decl(&mut rng, 0, 0);
    let mut tree = UiTree::new();
    tree.reconcile(&d).expect("valid");
    tree.set_layout_surface(LayoutSurface {
        width: 800.0,
        height: 600.0,
        ..LayoutSurface::default()
    })
    .expect("surface");
    let root = tree.root().expect("root");
    place(&mut tree, root, &mut rng, true);
    lay(&mut tree);
    let mut router = InputRouter::new();
    for n in all_nodes(&tree) {
        let mut p = NodeProps::new();
        match rng.below(8) {
            0 => p = p.hit(HitMode::Pass),
            1 => p = p.hit(HitMode::Children),
            2 => p = p.focusable(true).tab_index(rng.below(4) as i32 - 1),
            3 => p = p.focusable(false),
            4 => p = p.capture_on_press(),
            _ => {}
        }
        router.set_props(tree.key(n).expect("live"), p);
        match rng.below(12) {
            0 => tree.set_flags(n, StateFlags::DISABLED).expect("live"),
            1 => tree.set_visible(n, false).expect("live"),
            2 if tree.kind(n) == Some(NodeKind::Scroll) => {
                let _ = tree.scroll_to(n, [rng.below(100) as f32, rng.below(100) as f32]);
            }
            _ => {}
        }
    }
    (tree, router, rng)
}

fn point(rng: &mut Rng) -> [f32; 2] {
    [rng.below(840) as f32 - 20.0, rng.below(640) as f32 - 20.0]
}

fn inside(r: crate::layout::Rect, p: [f32; 2]) -> bool {
    p[0] >= r.x && p[0] < r.x + r.w && p[1] >= r.y && p[1] < r.y + r.h
}

fn usable(tree: &UiTree, router: &InputRouter, n: UiNode) -> bool {
    let key = tree.key(n).expect("live");
    let mode = Some(hit_mode(tree.kind(n).expect("live"), router.props(key)));
    tree.is_visible(n) == Some(true)
        && !tree.flags(n).expect("live").contains(StateFlags::DISABLED)
        && mode != Some(HitMode::Pass)
}

#[test]
fn a_hit_is_inside_every_clip_and_never_a_pass_or_disabled_node() {
    for seed in 0..SEEDS {
        let (tree, router, mut rng) = world(seed);
        for _ in 0..POINTS {
            let p = point(&mut rng);
            let first = router.hit_test(&tree, p);
            assert_eq!(first, router.hit_test(&tree, p), "deterministic");
            let Some(hit) = first else { continue };
            assert_eq!(hit.path.last(), Some(&hit.node));
            for (i, n) in hit.path.iter().enumerate() {
                assert!(
                    usable(&tree, &router, *n),
                    "seed {seed}: unusable node on the path"
                );
                assert!(
                    inside(tree.scrolled_rect(*n).expect("live"), p),
                    "seed {seed}: outside {i}"
                );
                if i > 0 {
                    assert_eq!(tree.parent(*n), Some(hit.path[i - 1]));
                }
            }
            let mode = hit_mode(
                tree.kind(hit.node).expect("live"),
                router.props(tree.key(hit.node).expect("live")),
            );
            assert_eq!(mode, HitMode::Solid, "seed {seed}");
        }
    }
}

#[test]
fn a_point_inside_a_hittable_chain_always_hits() {
    for seed in 0..SEEDS {
        let (tree, router, mut rng) = world(seed);
        let nodes = all_nodes(&tree);
        for _ in 0..POINTS {
            let p = point(&mut rng);
            let candidate = nodes.iter().any(|n| {
                let mut chain = vec![*n];
                while let Some(up) = tree.parent(*chain.last().expect("one")) {
                    chain.push(up);
                }
                let mode = hit_mode(
                    tree.kind(*n).expect("live"),
                    router.props(tree.key(*n).expect("live")),
                );
                mode == HitMode::Solid
                    && chain.iter().all(|c| {
                        usable(&tree, &router, *c)
                            && inside(tree.scrolled_rect(*c).expect("live"), p)
                    })
            });
            assert_eq!(
                router.hit_test(&tree, p).is_some(),
                candidate,
                "seed {seed} at {p:?}"
            );
        }
    }
}

fn focusable(tree: &UiTree, router: &InputRouter, n: UiNode) -> bool {
    let mut up = Some(n);
    while let Some(c) = up {
        if tree.is_visible(c) != Some(true)
            || tree.flags(c).expect("live").contains(StateFlags::DISABLED)
        {
            return false;
        }
        up = tree.parent(c);
    }
    let key = tree.key(n).expect("live");
    router
        .props(key)
        .and_then(NodeProps::focusable_value)
        .unwrap_or(matches!(
            tree.kind(n),
            Some(NodeKind::Button | NodeKind::TextInput)
        ))
}

#[test]
fn tab_cycles_through_every_focusable_exactly_once_and_never_lands_elsewhere() {
    for seed in 0..SEEDS {
        let (mut tree, mut router, _) = world(seed);
        let order = router.tab_order(&tree);
        for k in &order {
            let n = tree.find(*k).expect("live");
            assert!(focusable(&tree, &router, n), "seed {seed}");
        }
        let mut sorted = order.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), order.len(), "no duplicates");
        if order.is_empty() {
            continue;
        }
        let mut out = Vec::new();
        let tab = InputEvent::Key(KeyEvent::press(Key::Tab));
        let mut seen = Vec::new();
        for _ in 0..order.len() {
            router.handle(&mut tree, &tab, &mut out);
            seen.push(router.focused().expect("focus"));
        }
        let mut s2 = seen.clone();
        s2.sort();
        s2.dedup();
        assert_eq!(
            s2.len(),
            order.len(),
            "seed {seed}: every focusable exactly once"
        );
        router.handle(&mut tree, &tab, &mut out);
        assert_eq!(router.focused(), Some(seen[0]), "wraps");
    }
}

#[test]
fn directional_navigation_lands_on_a_focusable_node() {
    for seed in 0..SEEDS {
        let (tree, router, _) = world(seed);
        for n in all_nodes(&tree) {
            if !focusable(&tree, &router, n) {
                continue;
            }
            let from = tree.key(n).expect("live");
            for dir in [NavDir::Up, NavDir::Down, NavDir::Left, NavDir::Right] {
                let first = router.focus_direction(&tree, from, dir);
                assert_eq!(first, router.focus_direction(&tree, from, dir));
                if let Some(to) = first {
                    assert_ne!(to, from);
                    assert!(
                        focusable(&tree, &router, tree.find(to).expect("live")),
                        "seed {seed}"
                    );
                }
            }
        }
    }
}

fn random_event(rng: &mut Rng, t: u64) -> InputEvent {
    let p = point(rng);
    match rng.below(9) {
        0 | 1 => {
            InputEvent::Pointer(PointerEvent::new(PointerKind::Down, p, t).button(Button::Left))
        }
        2 | 3 => InputEvent::Pointer(PointerEvent::new(PointerKind::Up, p, t).button(Button::Left)),
        4 => InputEvent::Pointer(PointerEvent::new(PointerKind::Cancel, p, t)),
        5 => InputEvent::Pointer(PointerEvent::new(PointerKind::Wheel, p, t).wheel([0.0, 25.0])),
        6 => InputEvent::Key(KeyEvent::press(Key::Escape)),
        7 => InputEvent::Key(KeyEvent::press(Key::Tab).modifiers(Modifiers::SHIFT)),
        _ => InputEvent::Pointer(PointerEvent::new(PointerKind::Move, p, t)),
    }
}

#[test]
fn capture_always_ends_on_up_or_cancel() {
    for seed in 0..SEEDS {
        let (mut tree, mut router, mut rng) = world(seed);
        let mut out = Vec::new();
        for t in 0..80u64 {
            let ev = random_event(&mut rng, t * 10);
            router.handle(&mut tree, &ev, &mut out);
            let ends = matches!(
                &ev,
                InputEvent::Pointer(p) if matches!(p.kind, PointerKind::Up | PointerKind::Cancel)
            ) || matches!(&ev, InputEvent::Key(k) if k.key == Key::Escape);
            if ends {
                assert_eq!(router.captured(0), None, "seed {seed} after {ev:?}");
            }
            if let Some(k) = router.captured(0) {
                assert!(
                    tree.find(k).is_some(),
                    "a capture never names a missing node"
                );
            }
        }
        router.handle(
            &mut tree,
            &InputEvent::Pointer(PointerEvent::new(PointerKind::Cancel, [0.0; 2], 9999)),
            &mut out,
        );
        assert_eq!(router.captured(0), None);
    }
}

#[test]
fn the_same_events_give_the_same_actions_bit_for_bit() {
    for seed in 0..SEEDS {
        let run = || -> Vec<Action> {
            let (mut tree, mut router, mut rng) = world(seed);
            let mut out = Vec::new();
            for t in 0..80u64 {
                let ev = random_event(&mut rng, t * 100);
                router.handle(&mut tree, &ev, &mut out);
            }
            out
        };
        let (a, b) = (run(), run());
        assert_eq!(format!("{a:?}"), format!("{b:?}"), "seed {seed}");
    }
}

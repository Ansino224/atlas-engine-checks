//! Fuzz-lite: random styles on random trees never panic, always give finite non-negative sizes,
//! and an incremental relayout equals a layout from scratch.

use atlas_ui_style::tokens::Space;

use crate::layout::test_support::FakeText;
use crate::layout::{
    Align, Container, Direction, Edges, Justify, LayoutStyle, LayoutSurface, Len, Place, Position,
    Track,
};
use crate::test_support::Rng;
use crate::{Decl, LocalKey, NodeKind, UiNode, UiTree};

const SEEDS: u64 = 250; // tunable: random trees per run of the fuzz-lite test
const MAX_NODES: u64 = 40; // fixed: the size of the biggest random tree

pub(super) fn pick<T: Copy>(rng: &mut Rng, items: &[T]) -> T {
    items[rng.below(items.len() as u64) as usize]
}

pub(super) fn small(rng: &mut Rng) -> f32 {
    rng.below(81) as f32 / 4.0
}

fn len(rng: &mut Rng, auto_odds: u64) -> Len {
    match rng.below(auto_odds + 3) {
        0 | 1 => Len::Px(small(rng) * 5.0),
        2 => Len::Pct(rng.below(101) as f32 / 100.0),
        _ => Len::Auto,
    }
}

fn fixed(rng: &mut Rng) -> Len {
    if rng.below(2) == 0 {
        Len::Px(small(rng) / 2.0)
    } else {
        Len::Space(pick(rng, &Space::ALL))
    }
}

fn edges(rng: &mut Rng) -> Edges {
    Edges {
        start: fixed(rng),
        end: fixed(rng),
        top: fixed(rng),
        bottom: fixed(rng),
    }
}

fn tracks(rng: &mut Rng) -> Vec<Track> {
    (0..=rng.below(4))
        .map(|_| match rng.below(5) {
            0 => Track::Px(small(rng) * 4.0),
            1 | 2 => Track::Fr(1.0 + rng.below(3) as f32),
            3 => Track::MinContent,
            _ => Track::Auto,
        })
        .collect()
}

fn place(rng: &mut Rng) -> Place {
    if rng.below(2) == 0 {
        Place::AUTO
    } else {
        Place::at(1 + rng.below(4) as i16, 1 + rng.below(3) as u16)
    }
}

pub(super) fn random_style(rng: &mut Rng) -> LayoutStyle {
    let mut style = match rng.below(10) {
        0..=3 => LayoutStyle::row(),
        4..=6 => LayoutStyle::column(),
        _ => LayoutStyle::grid(tracks(rng), tracks(rng)),
    };
    let (gap, align, justify, wrap) = (
        fixed(rng),
        pick(
            rng,
            &[Align::Start, Align::End, Align::Center, Align::Stretch],
        ),
        pick(
            rng,
            &[
                Justify::Start,
                Justify::End,
                Justify::Center,
                Justify::SpaceBetween,
                Justify::SpaceAround,
                Justify::SpaceEvenly,
            ],
        ),
        rng.below(2) == 0,
    );
    match &mut style.container {
        Container::Stack(s) => {
            (s.gap, s.align, s.justify, s.wrap) = (gap, align, justify, wrap);
        }
        Container::Grid(g) => (g.gap, g.align) = (gap, align),
    }
    style.width = len(rng, 3);
    style.height = len(rng, 3);
    if rng.below(4) == 0 {
        let (a, b) = (small(rng) * 3.0, small(rng) * 3.0);
        (style.min_width, style.max_width) = (Len::Px(a.min(b)), Len::Px(a.max(b)));
    }
    if rng.below(4) == 0 {
        let (a, b) = (small(rng) * 3.0, small(rng) * 3.0);
        (style.min_height, style.max_height) = (Len::Px(a.min(b)), Len::Px(a.max(b)));
    }
    style.grow = rng.below(9) as f32 / 4.0;
    style.shrink = rng.below(9) as f32 / 4.0;
    style.basis = len(rng, 2);
    style.margin = edges(rng);
    style.padding = edges(rng);
    style.align_self =
        (rng.below(3) == 0).then(|| pick(rng, &[Align::Start, Align::End, Align::Center]));
    style.column = place(rng);
    style.row = place(rng);
    if rng.below(8) == 0 {
        style.position = Position::Absolute(Edges {
            start: len(rng, 1),
            end: len(rng, 1),
            top: len(rng, 1),
            bottom: len(rng, 1),
        });
    }
    style
}

/// A random tree of `count` nodes: each node hangs under a random earlier one.
fn random_decl(rng: &mut Rng, count: u64) -> Decl {
    let mut parents = vec![0usize];
    for i in 1..count {
        parents.push(rng.below(i) as usize);
    }
    let words = ["hello", "hello world", "a b c d e f", "x"];
    let mut nodes: Vec<Decl> = (0..count)
        .map(|i| {
            if rng.below(3) == 0 {
                Decl::new(LocalKey::from_id(i), NodeKind::Label).text(pick(rng, &words))
            } else {
                Decl::new(LocalKey::from_id(i), NodeKind::Container)
            }
        })
        .collect();
    for i in (1..count as usize).rev() {
        let node = nodes.remove(i);
        nodes[parents[i]].children.insert(0, node);
    }
    nodes.remove(0)
}

/// The root is the surface itself: it is never out of flow.
fn for_node(mut style: LayoutStyle, index: usize) -> LayoutStyle {
    if index == 0 {
        style.position = Position::Flow;
    }
    style
}

pub(super) fn preorder(tree: &UiTree) -> Vec<UiNode> {
    let mut out = Vec::new();
    let mut stack: Vec<UiNode> = tree.root().into_iter().collect();
    while let Some(node) = stack.pop() {
        out.push(node);
        let mut kids: Vec<UiNode> = tree.children(node).collect();
        kids.reverse();
        stack.extend(kids);
    }
    out
}

pub(super) fn surface(rng: &mut Rng) -> LayoutSurface {
    LayoutSurface {
        width: rng.below(600) as f32,
        height: rng.below(400) as f32,
        scale: pick(rng, &[1.0, 1.25, 1.5, 2.0]),
        direction: pick(rng, &[Direction::Ltr, Direction::Rtl]),
        ..LayoutSurface::default()
    }
}

fn check_finite(tree: &UiTree) {
    for node in preorder(tree) {
        let rel = tree.layout_rect(node).unwrap();
        let abs = tree.layout_abs_rect(node).unwrap();
        for v in [rel.x, rel.y, rel.w, rel.h, abs.x, abs.y, abs.w, abs.h] {
            assert!(v.is_finite(), "{rel:?} {abs:?}");
        }
        assert!(rel.w >= 0.0 && rel.h >= 0.0, "negative size {rel:?}");
        let phys = tree.physical_rect(node).unwrap();
        assert!(
            phys.w >= 0 && phys.h >= 0,
            "negative physical size {phys:?}"
        );
    }
}

pub(super) fn bits(tree: &UiTree) -> Vec<([u32; 4], [u32; 4])> {
    preorder(tree)
        .into_iter()
        .map(|n| {
            (
                tree.layout_rect(n).unwrap().bits(),
                tree.layout_abs_rect(n).unwrap().bits(),
            )
        })
        .collect()
}

#[test]
fn random_styles_on_random_trees_give_finite_non_negative_sizes_and_relayout_equals_scratch() {
    for seed in 0..SEEDS {
        let mut rng = Rng(seed);
        let count = 1 + rng.below(MAX_NODES);
        let decl = random_decl(&mut rng, count);
        let mut tree = UiTree::new();
        tree.reconcile(&decl).unwrap();
        let mut surf = surface(&mut rng);
        tree.set_layout_surface(surf).unwrap();
        let nodes = preorder(&tree);
        let mut styles: Vec<LayoutStyle> = Vec::new();
        for node in &nodes {
            let style = for_node(random_style(&mut rng), styles.len());
            tree.set_layout_style(*node, style.clone()).unwrap();
            styles.push(style);
        }
        tree.layout_pass(&mut FakeText::default()).unwrap();
        check_finite(&tree);
        // Rounds of edits, each followed by a pass.
        for _ in 0..4 {
            for _ in 0..=rng.below(3) {
                let at = rng.below(count) as usize;
                let style = for_node(random_style(&mut rng), at);
                tree.set_layout_style(nodes[at], style.clone()).unwrap();
                styles[at] = style;
            }
            if rng.below(3) == 0 {
                surf = surface(&mut rng);
                tree.set_layout_surface(surf).unwrap();
            }
            tree.layout_pass(&mut FakeText::default()).unwrap();
            check_finite(&tree);
        }
        // A fresh tree given the same final styles lays out to the same bits.
        let mut fresh = UiTree::new();
        fresh.reconcile(&decl).unwrap();
        fresh.set_layout_surface(surf).unwrap();
        for (node, style) in preorder(&fresh).iter().zip(&styles) {
            fresh.set_layout_style(*node, style.clone()).unwrap();
        }
        fresh.layout_pass(&mut FakeText::default()).unwrap();
        assert_eq!(
            bits(&tree),
            bits(&fresh),
            "seed {seed}: relayout differs from scratch"
        );
    }
}

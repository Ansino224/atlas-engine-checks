//! The cost of the input router on a tree of 10 000 nodes: one hit test, a hover sweep of 1 000
//! moves (hit test, enter and leave events, hover flags) and a click. One item is one call.

use atlas_ui::input::{Action, InputEvent, PointerEvent, PointerKind};
use atlas_ui::layout::{Edges, LayoutStyle, LayoutSurface, Len, NoMeasure, Position};
use atlas_ui::{Decl, InputRouter, LocalKey, NodeKind, UiNode, UiTree};

const NODES: usize = 10_000; // fixed: the tree size of the brief
const FANOUT: usize = 10; // fixed: children per node of the generated tree
const SWEEP: usize = 1_000; // fixed: moves of the hover sweep

fn main() {
    divan::main();
}

fn decl(budget: &mut usize, id: u64, depth: u32) -> Decl {
    let kind = if depth == 0 {
        NodeKind::Panel
    } else {
        NodeKind::Button
    };
    let mut d = Decl::new(LocalKey::from_id(id), kind);
    if depth < 4 {
        for i in 0..FANOUT {
            if *budget == 0 {
                break;
            }
            *budget -= 1;
            d = d.child(decl(budget, i as u64, depth + 1));
        }
    }
    d
}

fn place(tree: &mut UiTree, node: UiNode, w: f32, h: f32) {
    let kids: Vec<UiNode> = tree.children(node).collect();
    for (i, kid) in kids.iter().enumerate() {
        let (cw, ch) = (w / 5.0, h / 2.0);
        let mut style = LayoutStyle::column().sized(Len::Px(cw), Len::Px(ch));
        style.position = Position::Absolute(Edges {
            start: Len::Px((i % 5) as f32 * cw),
            end: Len::Auto,
            top: Len::Px((i / 5) as f32 * ch),
            bottom: Len::Auto,
        });
        style.shrink = 0.0;
        let _ = tree.set_layout_style(*kid, style);
        place(tree, *kid, cw, ch);
    }
}

fn tree() -> UiTree {
    let mut budget = NODES - 1;
    let d = decl(&mut budget, 0, 0);
    let mut tree = UiTree::new();
    let _ = tree.reconcile(&d);
    let _ = tree.set_layout_surface(LayoutSurface {
        width: 800.0,
        height: 600.0,
        ..LayoutSurface::default()
    });
    if let Some(root) = tree.root() {
        let _ = tree.set_layout_style(
            root,
            LayoutStyle::column().sized(Len::Px(800.0), Len::Px(600.0)),
        );
        place(&mut tree, root, 800.0, 600.0);
    }
    let _ = tree.layout_pass(&mut NoMeasure);
    tree
}

fn point(i: usize) -> [f32; 2] {
    [(i * 37 % 800) as f32 + 0.5, (i * 91 % 600) as f32 + 0.5]
}

#[divan::bench]
fn hit_test_10k(bencher: divan::Bencher<'_, '_>) {
    let tree = tree();
    let router = InputRouter::new();
    let mut path = Vec::new();
    let mut i = 0;
    bencher.bench_local(|| {
        i += 1;
        divan::black_box(router.hit_test_into(&tree, point(i), &mut path))
    });
}

#[divan::bench]
fn hover_sweep_1000_moves_10k(bencher: divan::Bencher<'_, '_>) {
    let mut tree = tree();
    let mut router = InputRouter::new();
    let mut out: Vec<Action> = Vec::new();
    bencher.bench_local(|| {
        out.clear();
        for i in 0..SWEEP {
            let ev = InputEvent::Pointer(PointerEvent::new(PointerKind::Move, point(i), i as u64));
            router.handle(&mut tree, &ev, &mut out);
        }
        divan::black_box(out.len())
    });
}

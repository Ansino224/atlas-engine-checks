//! The cost of layout: a full pass over a new tree of 10 000 nodes, a relayout after one leaf
//! changed (the style of one node, and the text of one measured label), and a pass with nothing
//! to do. One item is one node. The measurer is a fixed-size stub: text shaping is another module.

use atlas_ui::layout::{Len, MeasureCall, NoMeasure, Size};
use atlas_ui::{Decl, LayoutStyle, LayoutSurface, LocalKey, NodeKind, UiNode, UiTree};
use divan::counter::ItemsCount;

const GROUPS: u64 = 100; // fixed: the panels of a Studio window hold a few hundred rows each

fn main() {
    divan::main();
}

fn stub(call: &MeasureCall<'_>) -> Size {
    Size {
        w: call.text.len() as f32 * 7.0,
        h: 16.0,
    }
}

/// A column of `GROUPS` rows holding `n` nodes in all (rows of labels).
fn build(n: usize) -> UiTree {
    let per_group = (n as u64 - 1 - GROUPS) / GROUPS;
    let mut root = Decl::new(LocalKey::from_id(0), NodeKind::Panel);
    for g in 0..GROUPS {
        let mut row = Decl::new(LocalKey::from_id(g), NodeKind::Container);
        for r in 0..per_group {
            row.children
                .push(Decl::new(LocalKey::from_id(r), NodeKind::Label).text("row"));
        }
        root.children.push(row);
    }
    let mut tree = UiTree::new();
    let _ = tree.reconcile(&root);
    let _ = tree.set_layout_surface(LayoutSurface {
        width: 1920.0,
        height: 1080.0,
        ..LayoutSurface::default()
    });
    let group_nodes: Vec<UiNode> = tree
        .root()
        .into_iter()
        .flat_map(|root| tree.children(root))
        .collect();
    for node in group_nodes {
        let _ = tree.set_layout_style(node, LayoutStyle::row());
    }
    tree
}

fn first_leaf(tree: &UiTree) -> Option<UiNode> {
    let group = tree.root().and_then(|root| tree.children(root).next())?;
    tree.children(group).next()
}

#[divan::bench(args = [10_000])]
fn full_layout(bencher: divan::Bencher<'_, '_>, n: usize) {
    bencher
        .counter(ItemsCount::new(n))
        .with_inputs(|| build(n))
        .bench_local_values(|mut tree| {
            let stats = tree.layout_pass(&mut stub);
            (stats, tree)
        });
}

#[divan::bench(args = [10_000])]
fn relayout_one_style_change(bencher: divan::Bencher<'_, '_>, n: usize) {
    let mut tree = build(n);
    let _ = tree.layout_pass(&mut stub);
    let Some(leaf) = first_leaf(&tree) else {
        return;
    };
    let mut flip = false;
    bencher.counter(ItemsCount::new(n)).bench_local(|| {
        flip = !flip;
        let width = if flip { Len::Px(50.0) } else { Len::Px(60.0) };
        let _ = tree.set_layout_style(leaf, LayoutStyle::column().sized(width, Len::Auto));
        let stats = tree.layout_pass(&mut stub);
        tree.clear_dirty_all();
        stats
    });
}

#[divan::bench(args = [10_000])]
fn relayout_one_text_change(bencher: divan::Bencher<'_, '_>, n: usize) {
    let mut tree = build(n);
    let _ = tree.layout_pass(&mut stub);
    let mut flip = false;
    // The declaration is rebuilt outside the timed region once per sample.
    let (a, b) = (decl_with(n, "row"), decl_with(n, "longer row"));
    let _ = tree.reconcile(&a);
    let _ = tree.layout_pass(&mut stub);
    bencher.counter(ItemsCount::new(n)).bench_local(|| {
        flip = !flip;
        let _ = tree.reconcile(if flip { &b } else { &a });
        let stats = tree.layout_pass(&mut stub);
        tree.clear_dirty_all();
        stats
    });
}

#[divan::bench(args = [10_000])]
fn nothing_to_do(bencher: divan::Bencher<'_, '_>, n: usize) {
    let mut tree = build(n);
    let _ = tree.layout_pass(&mut NoMeasure);
    tree.clear_dirty_all();
    bencher
        .counter(ItemsCount::new(n))
        .bench_local(|| tree.layout_pass(&mut NoMeasure));
}

/// The same tree as `build` with the first label holding `text`.
fn decl_with(n: usize, text: &str) -> Decl {
    let per_group = (n as u64 - 1 - GROUPS) / GROUPS;
    let mut root = Decl::new(LocalKey::from_id(0), NodeKind::Panel);
    for g in 0..GROUPS {
        let mut row = Decl::new(LocalKey::from_id(g), NodeKind::Container);
        for r in 0..per_group {
            let t = if g == 0 && r == 0 { text } else { "row" };
            row.children
                .push(Decl::new(LocalKey::from_id(r), NodeKind::Label).text(t));
        }
        root.children.push(row);
    }
    root
}

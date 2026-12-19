//! The cost of the tree: the first build, the reconcile of an unchanged and of a 1 percent
//! changed declaration at 10 000 and 100 000 nodes, and the style pass over 10 000 dirty nodes
//! (every node's state flags changed, and a theme switch). One item is one node.

use atlas_ui::{Decl, LocalKey, NodeKind, UiNode, UiTree};
use atlas_ui_style::component::StateFlags;
use atlas_ui_style::theme::Theme;
use divan::counter::ItemsCount;

const GROUPS: u64 = 100; // fixed: the panels of a Studio window hold a few hundred rows each

fn main() {
    divan::main();
}

/// A panel of `GROUPS` lists with `n` nodes in all; with `edited`, every 100th label has other text.
fn build(n: usize, edited: bool) -> Decl {
    let per_group = (n as u64 - 1 - GROUPS) / GROUPS;
    let mut root = Decl::new(LocalKey::from_id(0), NodeKind::Panel);
    for g in 0..GROUPS {
        let mut list = Decl::new(LocalKey::from_id(g), NodeKind::List);
        for r in 0..per_group {
            let id = g * per_group + r;
            let text = if edited && id.is_multiple_of(100) {
                "edited"
            } else {
                "row"
            };
            list.children
                .push(Decl::new(LocalKey::from_id(r), NodeKind::Label).text(text));
        }
        root.children.push(list);
    }
    root
}

fn handles(tree: &UiTree) -> Vec<UiNode> {
    let mut all = Vec::with_capacity(tree.len());
    let mut stack: Vec<UiNode> = tree.root().into_iter().collect();
    while let Some(node) = stack.pop() {
        all.push(node);
        stack.extend(tree.children(node));
    }
    all
}

#[divan::bench(args = [10_000, 100_000])]
fn first_build(bencher: divan::Bencher<'_, '_>, n: usize) {
    bencher
        .counter(ItemsCount::new(n))
        .with_inputs(|| (build(n, false), UiTree::new()))
        .bench_local_values(|(decl, mut tree)| {
            let stats = tree.reconcile(&decl);
            (stats, tree)
        });
}

#[divan::bench(args = [10_000, 100_000])]
fn reconcile_unchanged(bencher: divan::Bencher<'_, '_>, n: usize) {
    let decl = build(n, false);
    let mut tree = UiTree::new();
    let _ = tree.reconcile(&decl);
    bencher.counter(ItemsCount::new(n)).bench_local(|| {
        let stats = tree.reconcile(&decl);
        tree.clear_dirty_all();
        stats
    });
}

#[divan::bench(args = [10_000, 100_000])]
fn reconcile_one_percent_changed(bencher: divan::Bencher<'_, '_>, n: usize) {
    let (a, b) = (build(n, false), build(n, true));
    let mut tree = UiTree::new();
    let _ = tree.reconcile(&a);
    let mut flip = false;
    bencher.counter(ItemsCount::new(n)).bench_local(|| {
        flip = !flip;
        let stats = tree.reconcile(if flip { &b } else { &a });
        tree.clear_dirty_all();
        stats
    });
}

#[divan::bench]
fn style_pass_10k_state_changed(bencher: divan::Bencher<'_, '_>) {
    let mut tree = UiTree::new();
    let _ = tree.reconcile(&build(10_000, false));
    let all = handles(&tree);
    tree.style_pass();
    let mut flip = false;
    bencher.counter(ItemsCount::new(all.len())).bench_local(|| {
        flip = !flip;
        let flags = if flip {
            StateFlags::HOVER
        } else {
            StateFlags::NONE
        };
        for node in &all {
            let _ = tree.set_flags(*node, flags);
        }
        let stats = tree.style_pass();
        tree.clear_dirty_all();
        stats
    });
}

#[divan::bench]
fn style_pass_10k_theme_switch(bencher: divan::Bencher<'_, '_>) {
    let mut tree = UiTree::new();
    let _ = tree.reconcile(&build(10_000, false));
    tree.style_pass();
    let mut flip = false;
    bencher
        .counter(ItemsCount::new(tree.len()))
        .bench_local(|| {
            flip = !flip;
            tree.set_theme(if flip { Theme::light() } else { Theme::dark() });
            tree.style_pass()
        });
}

#[divan::bench]
fn style_pass_10k_nothing_dirty(bencher: divan::Bencher<'_, '_>) {
    let mut tree = UiTree::new();
    let _ = tree.reconcile(&build(10_000, false));
    tree.style_pass();
    tree.clear_dirty_all();
    bencher.bench_local(|| tree.style_pass());
}

//! The cost of painting a tree of 10 000 nodes at 1080p: the paint pass (full, with nothing
//! changed, with one node changed) and the software paint (the whole frame, and only the damage
//! of one changed node). One item is one node. No gate: these are the first measurements.

use atlas_ui::layout::{Len, NoMeasure};
use atlas_ui::paint::{NoHooks, PaintFrame, PaintState, SoftPainter, Surface, UiPainter};
use atlas_ui::{
    Decl, LayoutStyle, LayoutSurface, LocalKey, NodeKind, StyleOverrides, UiNode, UiTree,
};
use atlas_ui_style::component::StateFlags;
use atlas_ui_style::Rgba;
use divan::counter::ItemsCount;

const GROUPS: u64 = 100; // fixed: rows of the benchmark tree
const N: usize = 10_000; // fixed: the tree size of the design budget

fn main() {
    divan::main();
}

fn build() -> UiTree {
    let per_group = (N as u64 - 1 - GROUPS) / GROUPS;
    let mut root = Decl::new(LocalKey::from_id(0), NodeKind::Panel);
    for g in 0..GROUPS {
        let mut row = Decl::new(LocalKey::from_id(g), NodeKind::Container);
        for r in 0..per_group {
            let shade = (r * 2 % 200) as u8 + 30;
            let leaf =
                Decl::new(LocalKey::from_id(r), NodeKind::Container).overrides(StyleOverrides {
                    bg: Some(Rgba::rgb(shade, 90, 255 - shade)),
                    ..StyleOverrides::NONE
                });
            row.children.push(leaf);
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
    let rows: Vec<UiNode> = tree
        .root()
        .into_iter()
        .flat_map(|root| tree.children(root))
        .collect();
    for row in rows {
        let _ = tree.set_layout_style(row, LayoutStyle::row().sized(Len::Auto, Len::Px(10.0)));
        for leaf in tree.children(row).collect::<Vec<_>>() {
            let mut s = LayoutStyle::column().sized(Len::Px(19.0), Len::Px(10.0));
            s.shrink = 0.0;
            let _ = tree.set_layout_style(leaf, s);
        }
    }
    tree.style_pass();
    let _ = tree.layout_pass(&mut NoMeasure);
    tree
}

fn leaf(tree: &UiTree) -> Option<UiNode> {
    let group = tree.root().and_then(|root| tree.children(root).nth(50))?;
    tree.children(group).nth(40)
}

#[divan::bench]
fn paint_pass_full(bencher: divan::Bencher<'_, '_>) {
    bencher
        .counter(ItemsCount::new(N))
        .with_inputs(build)
        .bench_local_values(|mut tree| {
            let mut frame = PaintFrame::default();
            tree.paint_pass(&mut PaintState::new(), &mut NoHooks, &mut frame);
            (frame, tree)
        });
}

#[divan::bench]
fn paint_pass_nothing_changed(bencher: divan::Bencher<'_, '_>) {
    let mut tree = build();
    let mut state = PaintState::new();
    let mut frame = PaintFrame::default();
    tree.paint_pass(&mut state, &mut NoHooks, &mut frame);
    bencher.counter(ItemsCount::new(N)).bench_local(|| {
        tree.paint_pass(&mut state, &mut NoHooks, &mut frame);
        frame.stats.emitted
    });
}

#[divan::bench]
fn paint_pass_one_node_changed(bencher: divan::Bencher<'_, '_>) {
    let mut tree = build();
    let mut state = PaintState::new();
    let mut frame = PaintFrame::default();
    tree.paint_pass(&mut state, &mut NoHooks, &mut frame);
    let Some(node) = leaf(&tree) else {
        return;
    };
    let mut flip = false;
    bencher.counter(ItemsCount::new(N)).bench_local(|| {
        flip = !flip;
        let flags = if flip {
            StateFlags::HOVER
        } else {
            StateFlags::NONE
        };
        let _ = tree.set_flags(node, flags);
        tree.style_pass();
        tree.paint_pass(&mut state, &mut NoHooks, &mut frame);
        tree.clear_dirty_all();
        frame.stats.emitted
    });
}

#[divan::bench]
fn soft_paint_full_1080p(bencher: divan::Bencher<'_, '_>) {
    let mut tree = build();
    let mut frame = PaintFrame::default();
    tree.paint_pass(&mut PaintState::new(), &mut NoHooks, &mut frame);
    let mut surface = Surface::new(1920, 1080, 1.0);
    let bounds = surface.bounds();
    let mut painter = SoftPainter::new();
    bencher
        .counter(ItemsCount::new(N))
        .bench_local(|| painter.paint(&frame.list, &mut surface, &[bounds]));
}

#[divan::bench]
fn soft_paint_one_damaged_node(bencher: divan::Bencher<'_, '_>) {
    let mut tree = build();
    let mut state = PaintState::new();
    let mut frame = PaintFrame::default();
    tree.paint_pass(&mut state, &mut NoHooks, &mut frame);
    let mut surface = Surface::new(1920, 1080, 1.0);
    let bounds = surface.bounds();
    let mut painter = SoftPainter::new();
    painter.paint(&frame.list, &mut surface, &[bounds]);
    let Some(node) = leaf(&tree) else {
        return;
    };
    let mut flip = false;
    // The pass runs outside the timed region of the painter: only the damaged paint is timed.
    bencher
        .counter(ItemsCount::new(1usize))
        .with_inputs(|| {
            flip = !flip;
            let flags = if flip {
                StateFlags::HOVER
            } else {
                StateFlags::NONE
            };
            let _ = tree.set_flags(node, flags);
            tree.style_pass();
            tree.paint_pass(&mut state, &mut NoHooks, &mut frame);
            tree.clear_dirty_all();
            (frame.damage.clone(), frame.list.clone())
        })
        .bench_local_values(|(damage, list)| painter.paint(&list, &mut surface, &damage));
}

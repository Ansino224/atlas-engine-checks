//! The cost of the containers: a virtual list of 100 000 rows (the first frame and one scroll
//! step: window, declaration, reconcile, row styles, layout), a divider drag on a split, and a
//! dock operation on a tree of 200 panels. One item is one frame or one operation.

use atlas_ui::containers::{DockSide, DockTarget, DockTree, ListSource, SplitSpec, VirtualList};
use atlas_ui::layout::{Axis, Len, NoMeasure};
use atlas_ui::{Decl, LayoutStyle, LayoutSurface, LocalKey, NodeKind, UiTree};

const ROWS: usize = 100_000; // fixed: the larger of the two list sizes of the design (6.4)
const VIEW: f32 = 600.0; // fixed: a tall Studio panel in logical pixels
const PANELS: usize = 200; // fixed: the dock tree size of the brief

fn main() {
    divan::main();
}

struct Rows {
    count: usize,
    fixed: bool,
}

impl ListSource for Rows {
    fn item_count(&self) -> usize {
        self.count
    }

    fn key(&self, index: usize) -> LocalKey {
        LocalKey::from_id(index as u64)
    }

    fn item_extent(&self, index: usize) -> f32 {
        20.0 + (index % 4) as f32 * 2.0
    }

    fn fixed_extent(&self) -> Option<f32> {
        self.fixed.then_some(24.0)
    }
}

fn frame(tree: &mut UiTree, list: &VirtualList, rows: &Rows, offset: f32) {
    let window = list.window(offset, VIEW, &[]);
    let root = Decl::named("root", NodeKind::Container).child(list.decl(
        Decl::named("list", NodeKind::List),
        rows,
        &window,
        |_| Decl::named("row", NodeKind::Container).child(Decl::named("name", NodeKind::Label)),
    ));
    let _ = tree.reconcile(&root);
    let _ = tree.set_layout_surface(LayoutSurface {
        width: 400.0,
        height: VIEW,
        ..LayoutSurface::default()
    });
    if let Some(node) = tree.root().and_then(|r| tree.children(r).next()) {
        let _ = tree.set_layout_style(
            node,
            LayoutStyle::column().sized(Len::Px(400.0), Len::Px(VIEW)),
        );
        let _ = list.style_children(tree, node, &window);
    }
    let _ = tree.layout_pass(&mut NoMeasure);
    tree.clear_dirty_all();
}

#[divan::bench(args = [false, true])]
fn virtual_list_first_frame(bencher: divan::Bencher<'_, '_>, fixed: bool) {
    let rows = Rows { count: ROWS, fixed };
    bencher
        .with_inputs(|| {
            let mut list = VirtualList::new(8);
            list.reset(&rows);
            (list, UiTree::new())
        })
        .bench_local_refs(|(list, tree)| frame(tree, list, &rows, 0.0));
}

#[divan::bench(args = [false, true])]
fn virtual_list_scroll_step(bencher: divan::Bencher<'_, '_>, fixed: bool) {
    let rows = Rows { count: ROWS, fixed };
    let mut list = VirtualList::new(8);
    list.reset(&rows);
    let mut tree = UiTree::new();
    let mut offset = 1_000_000.0;
    frame(&mut tree, &list, &rows, offset);
    bencher.bench_local(|| {
        offset += 24.0;
        frame(&mut tree, &list, &rows, offset);
    });
}

#[divan::bench]
fn virtual_list_reset_variable(bencher: divan::Bencher<'_, '_>) {
    let rows = Rows {
        count: ROWS,
        fixed: false,
    };
    let mut list = VirtualList::new(8);
    bencher.bench_local(|| list.reset(&rows));
}

#[divan::bench]
fn split_resize(bencher: divan::Bencher<'_, '_>) {
    let decl = Decl::named("split", NodeKind::Split)
        .child(Decl::named("a", NodeKind::Panel))
        .child(Decl::named("d0", NodeKind::Container))
        .child(Decl::named("b", NodeKind::Panel))
        .child(Decl::named("d1", NodeKind::Container))
        .child(Decl::named("c", NodeKind::Panel));
    let spec = SplitSpec {
        axis: Axis::Row,
        divider: 4.0,
        min: vec![50.0; 3],
    };
    let mut tree = UiTree::new();
    let _ = tree.reconcile(&decl);
    let _ = tree.set_layout_surface(LayoutSurface {
        width: 1000.0,
        height: 600.0,
        ..LayoutSurface::default()
    });
    let Some(node) = tree.root() else { return };
    let _ = tree.apply_split(node, &spec);
    let _ = tree.layout_pass(&mut NoMeasure);
    let mut delta = 7.0;
    bencher.bench_local(|| {
        delta = -delta;
        let _ = tree.resize_divider(node, &spec, 0, delta);
        let _ = tree.layout_pass(&mut NoMeasure);
    });
}

/// A balanced tree of 200 panels: every panel docked beside an earlier one.
fn dock_tree() -> DockTree {
    let mut tree = DockTree::new();
    let sides = [
        DockSide::Right,
        DockSide::Bottom,
        DockSide::Left,
        DockSide::Top,
        DockSide::Center,
    ];
    let _ = tree.dock("p0", DockTarget::Root, DockSide::Center);
    for i in 1..PANELS {
        let target = format!("p{}", i / 2);
        let _ = tree.dock(
            &format!("p{i}"),
            DockTarget::Panel(&target),
            sides[i % sides.len()],
        );
    }
    tree
}

#[divan::bench]
fn dock_move_on_200_panels(bencher: divan::Bencher<'_, '_>) {
    let mut tree = dock_tree();
    let mut flip = false;
    bencher.bench_local(|| {
        flip = !flip;
        let side = if flip {
            DockSide::Left
        } else {
            DockSide::Bottom
        };
        let _ = tree.dock("p150", DockTarget::Panel("p20"), side);
    });
}

#[divan::bench]
fn dock_text_round_trip_200_panels(bencher: divan::Bencher<'_, '_>) {
    let tree = dock_tree();
    bencher.bench_local(|| DockTree::from_text(&tree.to_text()));
}

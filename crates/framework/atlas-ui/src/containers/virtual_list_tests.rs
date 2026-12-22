//! Virtualised lists: the window, the prefix cache, recycling by key, keep-alive, bounded nodes.

#![expect(
    clippy::float_cmp,
    reason = "the expected rectangles are whole pixels and sums of 1/64: exact on purpose"
)]

use std::cell::Cell;

use crate::containers::virtual_list::{ListSource, VirtualList, Window};
use crate::layout::test_support::{at, boxed, set};
use crate::layout::{LayoutSurface, Len, NoMeasure};
use crate::{Decl, LayoutStyle, LocalKey, NodeKind, UiNode, UiTree};

const VIEW: f32 = 400.0;

/// Rows of one fixed height, or of heights cycling through 10, 14, 18, 22, 26.
struct Rows {
    count: usize,
    fixed: Option<f32>,
    asked: Cell<usize>,
}

impl Rows {
    fn fixed(count: usize, extent: f32) -> Self {
        Self {
            count,
            fixed: Some(extent),
            asked: Cell::new(0),
        }
    }

    fn varied(count: usize) -> Self {
        Self {
            count,
            fixed: None,
            asked: Cell::new(0),
        }
    }
}

impl ListSource for Rows {
    fn item_count(&self) -> usize {
        self.count
    }

    fn key(&self, index: usize) -> LocalKey {
        LocalKey::from_id(index as u64)
    }

    fn item_extent(&self, index: usize) -> f32 {
        self.asked.set(self.asked.get() + 1);
        self.fixed.unwrap_or(10.0 + (index % 5) as f32 * 4.0)
    }

    fn fixed_extent(&self) -> Option<f32> {
        self.fixed
    }
}

fn row(_index: usize) -> Decl {
    boxed("row")
}

fn surface(tree: &mut UiTree) {
    tree.set_layout_surface(LayoutSurface {
        width: 300.0,
        height: 500.0,
        ..LayoutSurface::default()
    })
    .unwrap();
    set(
        tree,
        &["root", "list"],
        LayoutStyle::column().sized(Len::Px(300.0), Len::Px(VIEW)),
    );
}

/// One frame of a host: window, declaration, reconcile, row styles, layout.
fn frame(
    tree: &mut UiTree,
    list: &VirtualList,
    rows: &Rows,
    offset: f32,
    keep: &[usize],
) -> Window {
    let window = list.window(offset, VIEW, keep);
    let decl =
        boxed("root").child(list.decl(Decl::named("list", NodeKind::List), rows, &window, row));
    tree.reconcile(&decl).unwrap();
    surface(tree);
    list.style_children(tree, at(tree, &["root", "list"]), &window)
        .unwrap();
    tree.layout_pass(&mut NoMeasure).unwrap();
    window
}

fn list_of(rows: &Rows) -> VirtualList {
    let mut list = VirtualList::new(4);
    list.reset(rows);
    list
}

fn children(tree: &UiTree) -> Vec<UiNode> {
    tree.children(at(tree, &["root", "list"])).collect()
}

#[test]
fn a_virtual_list_of_100000_rows_keeps_the_node_count_bounded() {
    let rows = Rows::fixed(100_000, 20.0);
    let list = list_of(&rows);
    let mut tree = UiTree::new();
    // 20 visible rows, 4 of overscan below; at the top there is no row above.
    let window = frame(&mut tree, &list, &rows, 0.0, &[]);
    assert_eq!((window.first(), window.end()), (0, 24));
    assert_eq!(tree.len(), 2 + 24 + 1);
    // Row 50 000 starts at 1 000 000: 28 rows and a spacer above and below.
    let window = frame(&mut tree, &list, &rows, 1_000_000.0, &[]);
    assert_eq!((window.first(), window.end()), (49_996, 50_024));
    assert_eq!(tree.len(), 2 + 1 + 28 + 1);
    let kids = children(&tree);
    let at_child = |i: usize| tree.layout_rect(kids[i]).unwrap();
    assert_eq!((at_child(0).y, at_child(0).h), (0.0, 999_920.0));
    assert_eq!(
        (at_child(5).y, at_child(5).h, at_child(5).w),
        (1_000_000.0, 20.0, 300.0)
    );
    assert_eq!(at_child(29).h, (100_000.0 - 50_024.0) * 20.0);
    // Anywhere in between the count stays inside the bound.
    for step in 0..200 {
        frame(&mut tree, &list, &rows, step as f32 * 9_973.0, &[]);
        assert!(
            tree.len() <= 2 + 30 + 2,
            "{} nodes at step {step}",
            tree.len()
        );
    }
    // Past the end the last rows show.
    let window = frame(&mut tree, &list, &rows, 5.0e9, &[]);
    assert_eq!(window.end(), 100_000);
}

#[test]
fn variable_row_extents_use_the_prefix_cache() {
    let rows = Rows::varied(1000);
    let mut list = list_of(&rows);
    assert_eq!(rows.asked.get(), 1000);
    assert_eq!(list.offset_of(7), 114.0);
    assert_eq!(list.total_extent(), 18_000.0);
    assert_eq!(list.index_at(114.0), 7);
    assert_eq!(list.index_at(113.9), 6);
    assert_eq!(list.index_at(0.0), 0);
    assert_eq!(list.index_at(1.0e9), 999);
    // Rows 7 to 9 start before 114 + 50: no overscan, exactly those three.
    let mut tight = VirtualList::new(0);
    tight.reset(&rows);
    let w = tight.window(114.0, 50.0, &[]);
    assert_eq!((w.first(), w.end()), (7, 10));
    // A measured row of another height moves only what lies after it.
    list.set_extent(3, 100.0);
    assert_eq!(list.offset_of(3), 42.0);
    assert_eq!(list.offset_of(4), 142.0);
    assert_eq!(list.total_extent(), 18_078.0);
    assert_eq!(list.index_at(142.0), 4);
    // The source was asked once per row of each list and never again.
    for step in 0..100 {
        let _ = list.window(step as f32 * 77.0, 300.0, &[]);
    }
    assert_eq!(rows.asked.get(), 2000);
}

#[test]
fn the_focused_row_is_kept_alive_outside_the_window() {
    let rows = Rows::fixed(1000, 20.0);
    let mut list = VirtualList::new(0);
    list.reset(&rows);
    let mut tree = UiTree::new();
    let window = frame(&mut tree, &list, &rows, 0.0, &[500, 2, 5000]);
    // Rows 0 to 19 are visible; 2 is inside; 5000 does not exist; 500 is kept.
    assert_eq!(
        (window.first(), window.end(), window.keep()),
        (0, 20, &[500][..])
    );
    // 20 rows, a spacer, the kept row and the tail.
    assert_eq!(children(&tree).len(), 20 + 1 + 1 + 1);
    let kept = children(&tree)[21];
    assert_eq!(tree.layout_rect(kept).unwrap().y, 10_000.0);
    tree.view_state(kept).unwrap().expanded = true;
    // The window moves far away: the same node (and its state) is still the row 500.
    frame(&mut tree, &list, &rows, 2_000.0, &[500]);
    assert!(tree.contains(kept));
    assert!(tree.view_state(kept).unwrap().expanded);
    assert_eq!(tree.layout_rect(kept).unwrap().y, 10_000.0);
    // Without the keep-alive the row is gone.
    frame(&mut tree, &list, &rows, 2_000.0, &[]);
    assert!(!tree.contains(kept));
}

#[test]
fn scrolling_recycles_the_row_nodes_by_key() {
    let rows = Rows::fixed(10_000, 20.0);
    let list = list_of(&rows);
    let mut tree = UiTree::new();
    frame(&mut tree, &list, &rows, 1_000.0, &[]);
    let before = children(&tree);
    // One row further down: the nodes of the rows that stay are the same nodes.
    frame(&mut tree, &list, &rows, 1_020.0, &[]);
    let after = children(&tree);
    let same = after.iter().filter(|n| before.contains(n)).count();
    assert!(same + 3 >= after.len(), "{same} of {} kept", after.len());
}

#[test]
fn a_property_grid_of_10000_rows_lays_out_the_visible_range_only() {
    let rows = Rows::fixed(10_000, 24.0);
    let list = list_of(&rows);
    let mut tree = UiTree::new();
    let build = |tree: &mut UiTree, offset: f32| {
        let window = list.window(offset, VIEW, &[]);
        let decl = boxed("root").child(list.decl(
            Decl::named("list", NodeKind::List),
            &rows,
            &window,
            |_| boxed("row").child(boxed("name")).child(boxed("value")),
        ));
        tree.reconcile(&decl).unwrap();
        surface(tree);
        list.style_children(tree, at(tree, &["root", "list"]), &window)
            .unwrap();
        tree.layout_pass(&mut NoMeasure).unwrap()
    };
    let stats = build(&mut tree, 0.0);
    // 17 visible rows and 4 more below, each of three nodes, a spacer, the list and the root.
    assert!(tree.len() < 3 * 25 + 4, "{} nodes", tree.len());
    assert!(stats.synced < 3 * 25 + 4);
    let stats = build(&mut tree, 120_000.0);
    assert!(tree.len() < 3 * 29 + 4, "{} nodes", tree.len());
    assert!(stats.synced < 3 * 29 + 4);
}

#[test]
fn a_row_count_change_keeps_the_prefix_right() {
    let mut rows = Rows::varied(100);
    let mut list = list_of(&rows);
    assert_eq!(list.total_extent(), 1800.0);
    rows.count = 103;
    list.reset(&rows);
    assert_eq!(list.len(), 103);
    assert_eq!(list.total_extent(), 1800.0 + 10.0 + 14.0 + 18.0);
    rows.count = 0;
    list.reset(&rows);
    let window = list.window(0.0, 100.0, &[0]);
    assert_eq!(
        (window.first(), window.end(), window.keep().len()),
        (0, 0, 0)
    );
}

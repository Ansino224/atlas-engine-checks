//! Seeded property tests of the containers (no dependency: the crate's own generator).

#![expect(
    clippy::float_cmp,
    reason = "the expected rectangles are whole pixels and sums of 1/64: exact on purpose"
)]

use crate::containers::dock::{DockSide, DockTarget, DockTree};
use crate::containers::scroll_tests::{frame, scroll_tree};
use crate::containers::split::{resize_weights, SplitSpec};
use crate::containers::split_tests::split_tree;
use crate::containers::virtual_list::{ListSource, VirtualList};
use crate::layout::test_support::at;
use crate::layout::Axis;
use crate::test_support::Rng;
use crate::LocalKey;

const CASES: u64 = 300; // tunable: random cases per property
const DOCK_STEPS: u64 = 4000; // tunable: random dock operations per sequence

#[test]
fn a_scroll_offset_is_always_within_the_content() {
    for seed in 0..CASES {
        let mut rng = Rng(seed);
        let scale = [1.0, 1.25, 1.5, 2.0][rng.below(4) as usize];
        let names = ["a", "b", "c", "d", "e"];
        let mut tree = scroll_tree(scale, &names[..=rng.below(5) as usize]);
        for _ in 0..20 {
            let node = at(&tree, &["root", "scroll"]);
            let v = |rng: &mut Rng| rng.below(4000) as f32 / 10.0 - 100.0;
            let got = match rng.below(3) {
                0 => tree.scroll_to(node, [v(&mut rng), v(&mut rng)]),
                1 => tree.scroll_by(node, [v(&mut rng), v(&mut rng)]),
                _ => {
                    frame(&mut tree, scale, &names[..=rng.below(5) as usize]);
                    tree.scroll_offset(at(&tree, &["root", "scroll"]))
                }
            }
            .unwrap();
            let max = tree.scroll_max(at(&tree, &["root", "scroll"])).unwrap();
            for axis in 0..2 {
                assert!(
                    got[axis] >= 0.0 && got[axis] <= max[axis],
                    "seed {seed}: {got:?} of {max:?}"
                );
            }
        }
    }
}

#[test]
fn split_panes_fill_the_split_exactly_and_respect_the_minimums() {
    for seed in 0..CASES {
        let mut rng = Rng(seed);
        let scale = [1.0, 1.25, 1.5, 2.0][rng.below(4) as usize];
        let min = 4.0 * rng.below(6) as f32;
        let width = 100.0 + rng.below(300) as f32;
        let weights: Vec<f32> = (0..3).map(|_| rng.below(10) as f32).collect();
        let spec = SplitSpec {
            axis: Axis::Row,
            divider: 4.0,
            min: vec![min; 3],
        };
        let tree = split_tree(width, scale, &spec, &weights);
        let split = tree.physical_rect(at(&tree, &["root", "split"])).unwrap();
        let min_phys = (min * scale).ceil() as i32;
        let mut edge = 0;
        for name in ["a", "d0", "b", "d1", "c"] {
            let r = tree
                .physical_rect(at(&tree, &["root", "split", name]))
                .unwrap();
            assert_eq!(r.x, edge, "seed {seed} {name}");
            edge += r.w;
            if matches!(name, "a" | "b" | "c") {
                assert!(
                    r.w >= min_phys - 1,
                    "seed {seed}: {name} is {} under {min_phys}",
                    r.w
                );
            }
        }
        assert_eq!(edge, split.w, "seed {seed}");
    }
}

#[test]
fn divider_drags_keep_the_sum_and_the_minimums() {
    for seed in 0..CASES {
        let mut rng = Rng(seed);
        let n = 2 + rng.below(5) as usize;
        let mins: Vec<i32> = (0..n).map(|_| rng.below(40) as i32).collect();
        let mut sizes: Vec<i32> = mins.iter().map(|m| m + rng.below(200) as i32).collect();
        let total: i32 = sizes.iter().sum();
        for _ in 0..50 {
            let divider = rng.below(n as u64 + 1) as usize;
            let delta = rng.below(600) as i32 - 300;
            let weights = resize_weights(&sizes, &mins, divider, delta);
            sizes = weights.iter().map(|w| *w as i32).collect();
            assert_eq!(sizes.iter().sum::<i32>(), total, "seed {seed}");
            for (s, m) in sizes.iter().zip(&mins) {
                assert!(s >= m, "seed {seed}: {sizes:?} under {mins:?}");
            }
        }
    }
}

struct Varied(Vec<f32>);

impl ListSource for Varied {
    fn item_count(&self) -> usize {
        self.0.len()
    }

    fn key(&self, index: usize) -> LocalKey {
        LocalKey::from_id(index as u64)
    }

    fn item_extent(&self, index: usize) -> f32 {
        self.0[index]
    }
}

#[test]
fn the_prefix_cache_agrees_with_a_linear_scan() {
    for seed in 0..CASES {
        let mut rng = Rng(seed);
        let n = 1 + rng.below(300) as usize;
        let mut extents: Vec<f32> = (0..n).map(|_| 4.0 + rng.below(80) as f32 / 4.0).collect();
        let mut list = VirtualList::new(0);
        list.reset(&Varied(extents.clone()));
        for _ in 0..10 {
            let i = rng.below(n as u64) as usize;
            extents[i] = 4.0 + rng.below(80) as f32 / 4.0;
            list.set_extent(i, extents[i]);
        }
        let mut start = 0.0f32;
        for (i, e) in extents.iter().enumerate() {
            assert_eq!(list.offset_of(i), start, "seed {seed} row {i}");
            assert_eq!(list.index_at(start), i, "seed {seed}");
            assert_eq!(list.index_at(start + e - 0.25), i, "seed {seed}");
            start += e;
        }
        assert_eq!(list.total_extent(), start, "seed {seed}");
    }
}

#[test]
fn a_virtual_list_never_creates_more_nodes_than_visible_plus_overscan_plus_keep_alive() {
    for seed in 0..CASES {
        let mut rng = Rng(seed);
        let n = rng.below(5000) as usize;
        let extents: Vec<f32> = (0..n).map(|_| 8.0 + rng.below(40) as f32).collect();
        let overscan = rng.below(8) as usize;
        let mut list = VirtualList::new(overscan);
        list.reset(&Varied(extents.clone()));
        let keep: Vec<usize> = (0..rng.below(4))
            .map(|_| rng.below(6000) as usize)
            .collect();
        let offset = rng.below(300_000) as f32 / 2.0 - 100.0;
        let viewport = 50.0 + rng.below(800) as f32;
        let w = list.window(offset, viewport, &keep);
        assert!(w.first() <= w.end() && w.end() <= n, "seed {seed}");
        let visible = extents
            .iter()
            .enumerate()
            .filter(|(i, e)| {
                let top = list.offset_of(*i);
                top < offset + viewport && top + **e > offset
            })
            .count();
        let rows = w.end() - w.first();
        assert!(
            rows <= visible + 2 * overscan,
            "seed {seed}: {rows} rows for {visible} visible"
        );
        assert!(w.keep().len() <= keep.len(), "seed {seed}");
        // Everything visible is inside the window (or beyond the content).
        if n > 0 && offset >= 0.0 && offset < list.total_extent() {
            assert!(w.first() <= list.index_at(offset), "seed {seed}");
        }
        for k in w.keep() {
            assert!(*k < w.first() || *k >= w.end(), "seed {seed}");
        }
    }
}

const IDS: [&str; 8] = ["p0", "p1", "p2", "p3", "p4", "p5", "p6", "p7"];

fn random_op(rng: &mut Rng, tree: &mut DockTree) {
    let panel = IDS[rng.below(8) as usize];
    let other = IDS[rng.below(8) as usize];
    let side = [
        DockSide::Left,
        DockSide::Right,
        DockSide::Top,
        DockSide::Bottom,
        DockSide::Center,
    ][rng.below(5) as usize];
    let _ = match rng.below(12) {
        0 | 1 => tree.dock(panel, DockTarget::Panel(other), side),
        2 => tree.dock(panel, DockTarget::Root, side),
        3 => tree.float(panel),
        4 => tree.close(panel),
        5 => tree.move_tab(panel, other, rng.below(4) as usize),
        6 | 7 => tree.hide(panel),
        8 => {
            tree.show(panel);
            Ok(())
        }
        9 => tree.maximise(panel),
        10 => {
            let target = if rng.below(2) == 0 {
                DockTarget::Root
            } else {
                DockTarget::Panel(other)
            };
            tree.dock_in(panel, target, side, [900.0, 500.0], 4.0)
        }
        _ => tree.activate_tab(panel),
    };
}

#[test]
fn dock_operations_keep_the_tree_valid() {
    for seed in 0..6 {
        let mut rng = Rng(seed);
        let mut tree = DockTree::new();
        for step in 0..DOCK_STEPS {
            let before = tree.clone();
            let mut probe = tree.clone();
            random_op(&mut Rng(seed * 1_000_003 + step), &mut probe);
            // The same operation on the same tree gives the same bits.
            let mut again = tree.clone();
            random_op(&mut Rng(seed * 1_000_003 + step), &mut again);
            assert_eq!(probe, again);
            random_op(&mut rng, &mut tree);
            tree.validate()
                .unwrap_or_else(|e| panic!("seed {seed} step {step}: {e}"));
            if step % 50 == 0 {
                let text = tree.to_text();
                assert_eq!(DockTree::from_text(&text).unwrap().to_text(), text);
            }
            let _ = before;
        }
    }
}

#[test]
fn a_failed_dock_operation_changes_nothing() {
    let mut tree = DockTree::new();
    tree.dock("p0", DockTarget::Root, DockSide::Center).unwrap();
    tree.dock("p1", DockTarget::Panel("p0"), DockSide::Right)
        .unwrap();
    let before = tree.clone();
    assert!(tree
        .dock("p0", DockTarget::Panel("p0"), DockSide::Left)
        .is_err());
    assert!(tree.close("none").is_err());
    assert!(tree.move_tab("p0", "none", 0).is_err());
    assert!(tree.float("none").is_err());
    assert_eq!(tree, before);
}

#[test]
fn damaged_dock_text_never_panics_and_parsed_trees_are_valid() {
    let mut tree = DockTree::new();
    tree.dock("a", DockTarget::Root, DockSide::Center).unwrap();
    tree.dock("b", DockTarget::Panel("a"), DockSide::Right)
        .unwrap();
    tree.dock("c", DockTarget::Panel("b"), DockSide::Bottom)
        .unwrap();
    tree.float("a").unwrap();
    let text = tree.to_text().into_bytes();
    for seed in 0..2000 {
        let mut rng = Rng(seed);
        let mut bytes = text.clone();
        for _ in 0..=rng.below(4) {
            let at = rng.below(bytes.len() as u64) as usize;
            match rng.below(3) {
                0 => bytes[at] = b" \n0123456789abc-.xNaN"[rng.below(20) as usize],
                1 => {
                    bytes.remove(at);
                }
                _ => bytes.insert(at, b' '),
            }
        }
        if let Ok(s) = String::from_utf8(bytes) {
            if let Ok(parsed) = DockTree::from_text(&s) {
                parsed.validate().unwrap();
            }
        }
    }
}

use std::time::Duration;

use crate::{Budgets, Event, EventKind, HitchRing, Trace};

const MS: u64 = 1_000_000; // fixed: nanoseconds in a millisecond

fn zone(name: &'static str, depth: u16, start_ms: u64, duration_ms: u64) -> Event {
    Event {
        name,
        thread: 1,
        start_ns: start_ms * MS,
        depth,
        kind: EventKind::Zone {
            duration_ns: duration_ms * MS,
        },
    }
}

/// One frame: `ui.frame` holding `ui.layout` of `layout_ms`.
fn frame(layout_ms: u64) -> Trace {
    Trace::from_parts(
        vec![
            zone("ui.frame", 0, 0, layout_ms + 1),
            zone("ui.layout", 1, 0, layout_ms),
        ],
        0,
        vec![(1, "main".to_owned())],
    )
}

fn layout_budget(ms: u64) -> Budgets {
    let mut budgets = Budgets::default();
    budgets.insert("ui.layout", Duration::from_millis(ms));
    budgets
}

#[test]
fn over_budget_frame_lands_in_hitch_ring() {
    let budgets = layout_budget(2);
    let mut ring = HitchRing::new(4);
    assert!(!ring.push(0, &frame(1), &budgets), "under the budget");
    assert!(!ring.push(1, &frame(2), &budgets), "exactly at the budget");
    assert!(ring.push(2, &frame(5), &budgets), "over the budget");
    let hitches: Vec<_> = ring.hitches().collect();
    assert_eq!(hitches.len(), 1);
    let hitch = hitches[0];
    assert_eq!(hitch.frame, 2);
    assert_eq!(hitch.over.len(), 1);
    assert_eq!(hitch.over[0].name, "ui.layout");
    assert_eq!(hitch.over[0].spent_ns, 5 * MS);
    assert_eq!(hitch.over[0].budget_ns, 2 * MS);
    let paths: Vec<&str> = hitch.zones.iter().map(|n| n.path.as_str()).collect();
    assert_eq!(paths, ["ui.frame", "ui.frame/ui.layout"]);
    let dump = ring.dump();
    assert!(dump.contains("frame 2"), "{dump}");
    assert!(dump.contains("ui.layout 5.000 ms over 2.000 ms"), "{dump}");
}

#[test]
fn hitch_ring_keeps_last_n() {
    let budgets = layout_budget(1);
    let mut ring = HitchRing::new(3);
    for f in 0..10 {
        assert!(ring.push(f, &frame(4), &budgets));
    }
    let frames: Vec<u64> = ring.hitches().map(|h| h.frame).collect();
    assert_eq!(frames, [7, 8, 9]);
    assert_eq!(ring.capacity(), 3);
}

#[test]
fn budgets_report_only_the_zones_over_them_by_the_total_of_the_frame() {
    let mut budgets = layout_budget(3);
    budgets.insert("ui.frame", Duration::from_millis(100));
    budgets.insert("absent", Duration::from_millis(1));
    // Two layouts of 2 ms each: 4 ms in the frame, over its 3 ms.
    let trace = Trace::from_parts(
        vec![
            zone("ui.frame", 0, 0, 10),
            zone("ui.layout", 1, 0, 2),
            zone("ui.layout", 1, 3, 2),
        ],
        0,
        Vec::new(),
    );
    let over = budgets.over(&trace.zone_stats());
    assert_eq!(over.len(), 1);
    assert_eq!(
        (over[0].name.as_str(), over[0].spent_ns),
        ("ui.layout", 4 * MS)
    );
    assert_eq!(budgets.len(), 3);
}

#[test]
fn the_tree_gives_self_time_and_sorts_siblings_by_total() {
    let trace = Trace::from_parts(
        vec![
            zone("frame", 0, 0, 10),
            zone("small", 1, 0, 1),
            zone("big", 1, 2, 6),
            zone("leaf", 2, 2, 2),
        ],
        0,
        vec![(1, "main".to_owned())],
    );
    let tree = trace.zone_tree();
    let rows: Vec<(&str, u16, u64)> = tree
        .iter()
        .map(|n| (n.path.as_str(), n.depth, n.self_ns / MS))
        .collect();
    assert_eq!(
        rows,
        [
            ("frame", 0, 3),
            ("frame/big", 1, 4),
            ("frame/big/leaf", 2, 2),
            ("frame/small", 1, 1),
        ]
    );
    let text = trace.breakdown(2);
    assert!(text.contains("thread 1 main"), "{text}");
    let big = text.lines().find(|l| l.contains("big")).unwrap_or_default();
    assert!(big.starts_with("    big"), "indented by depth: {text}");
    assert!(
        big.contains("3.000"),
        "6 ms over 2 frames is 3 ms a frame: {text}"
    );
}

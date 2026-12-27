//! Breakpoints by panel width and the collapse order.

use crate::responsive::{
    breakpoint_for_width, breakpoint_with_hysteresis, property_layout, Breakpoint, Collapse,
    PropertyLayout, HYSTERESIS_PX,
};

#[test]
fn widths_map_to_bands_at_the_exact_edges() {
    let cases = [
        (0, Breakpoint::Tiny),
        (179, Breakpoint::Tiny),
        (180, Breakpoint::Narrow),
        (279, Breakpoint::Narrow),
        (280, Breakpoint::Compact),
        (419, Breakpoint::Compact),
        (420, Breakpoint::Regular),
        (639, Breakpoint::Regular),
        (640, Breakpoint::Wide),
        (100_000, Breakpoint::Wide),
        (u32::MAX, Breakpoint::Wide),
    ];
    for (width, expected) in cases {
        assert_eq!(breakpoint_for_width(width), expected, "width {width}");
    }
    let names: Vec<&str> = Breakpoint::ALL.iter().map(|b| b.name()).collect();
    assert_eq!(names, ["tiny", "narrow", "compact", "regular", "wide"]);
}

#[test]
fn the_band_never_narrows_as_the_width_grows() {
    let mut last = Breakpoint::Tiny;
    for width in 0..1_000 {
        let now = breakpoint_for_width(width);
        assert!(now >= last);
        assert!(width >= now.min_width());
        last = now;
    }
}

#[test]
fn hysteresis_holds_the_band_near_a_boundary() {
    let edge = Breakpoint::Compact.min_width();
    // Growing from Narrow: not yet inside Compact until the margin is passed.
    assert_eq!(
        breakpoint_with_hysteresis(edge, Breakpoint::Narrow),
        Breakpoint::Narrow
    );
    assert_eq!(
        breakpoint_with_hysteresis(edge + HYSTERESIS_PX - 1, Breakpoint::Narrow),
        Breakpoint::Narrow
    );
    assert_eq!(
        breakpoint_with_hysteresis(edge + HYSTERESIS_PX, Breakpoint::Narrow),
        Breakpoint::Compact
    );
    // Shrinking from Compact: stays until the margin below the edge is passed.
    assert_eq!(
        breakpoint_with_hysteresis(edge - 1, Breakpoint::Compact),
        Breakpoint::Compact
    );
    assert_eq!(
        breakpoint_with_hysteresis(edge - HYSTERESIS_PX, Breakpoint::Compact),
        Breakpoint::Compact
    );
    assert_eq!(
        breakpoint_with_hysteresis(edge - HYSTERESIS_PX - 1, Breakpoint::Compact),
        Breakpoint::Narrow
    );
    // Same band stays, and a big jump goes straight to the target.
    assert_eq!(
        breakpoint_with_hysteresis(300, Breakpoint::Compact),
        Breakpoint::Compact
    );
    assert_eq!(
        breakpoint_with_hysteresis(2_000, Breakpoint::Tiny),
        Breakpoint::Wide
    );
    assert_eq!(
        breakpoint_with_hysteresis(10, Breakpoint::Wide),
        Breakpoint::Tiny
    );
}

#[test]
fn collapsing_is_monotonic_and_follows_the_declared_order() {
    // Narrower never un-collapses something.
    for step in Collapse::ORDER {
        let mut collapsed = false;
        for bp in Breakpoint::ALL.into_iter().rev() {
            if collapsed {
                assert!(
                    step.is_collapsed(bp),
                    "{step:?} must stay collapsed at {bp:?}"
                );
            }
            collapsed = step.is_collapsed(bp);
        }
    }
    // ORDER is sorted from widest to narrowest trigger.
    assert!(Collapse::ORDER
        .windows(2)
        .all(|w| w[0].collapses_at() >= w[1].collapses_at()));
    // Nothing collapses at Wide; everything at Tiny.
    assert!(Collapse::ORDER
        .iter()
        .all(|c| !c.is_collapsed(Breakpoint::Wide)));
    assert!(Collapse::ORDER
        .iter()
        .all(|c| c.is_collapsed(Breakpoint::Tiny)));
    // Shortcut hints go first, header actions last.
    assert!(Collapse::ShortcutHints.is_collapsed(Breakpoint::Regular));
    assert!(!Collapse::HeaderActions.is_collapsed(Breakpoint::Narrow));
    assert!(Collapse::HeaderActions.is_collapsed(Breakpoint::Tiny));
    assert!(!Collapse::ButtonLabels.is_collapsed(Breakpoint::Regular));
    assert!(Collapse::ButtonLabels.is_collapsed(Breakpoint::Compact));
}

#[test]
fn collapse_names_are_unique() {
    let mut names: Vec<&str> = Collapse::ORDER.iter().map(|c| c.name()).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), Collapse::ORDER.len());
    assert!(names.contains(&"stack_property_rows"));
}

#[test]
fn property_rows_share_the_width_then_stack() {
    assert_eq!(property_layout(100), PropertyLayout::Stacked);
    assert_eq!(property_layout(279), PropertyLayout::Stacked);
    assert_eq!(property_layout(280), PropertyLayout::Side(98));
    assert_eq!(property_layout(300), PropertyLayout::Side(105));
    assert_eq!(property_layout(1_000), PropertyLayout::Side(168));
    // The label never leaves its bounds.
    for width in 280..2_000 {
        match property_layout(width) {
            PropertyLayout::Side(px) => assert!((98..=168).contains(&px)),
            PropertyLayout::Stacked => panic!("wide enough to sit side by side: {width}"),
        }
    }
}

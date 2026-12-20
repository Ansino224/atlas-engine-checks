//! Closed panels, the maximised one and the pixel sizes of the dock.

#![expect(
    clippy::float_cmp,
    reason = "the expected rectangles are whole pixels: exact on purpose"
)]

use crate::containers::{DockLayout, DockSide, DockTarget, DockTree};
use crate::errors::{INVALID_CONSTRAINT, LAYOUT_DOCUMENT_DAMAGED};
use crate::layout::test_support::{abs, at};
use crate::layout::{LayoutSurface, NoMeasure};
use crate::UiTree;

const LAYOUT: DockLayout = DockLayout {
    divider: 6.0,
    min_pane: 100.0,
    min_height: 50.0,
    inset: 0.0,
};

const TEXT: &str = "atlas-dock 2\ndocked px\n  split row 270 500 330\n    stack 0 tree\n    split column 300 220\n      stack 0 view game\n      stack 0 log\n    stack 0 props\n";

fn columns() -> DockTree {
    let mut dock = DockTree::from_text(TEXT).unwrap();
    dock.set_main("view");
    dock
}

/// The dock laid out in a window of `size` logical pixels.
fn laid(dock: &DockTree, size: [f32; 2]) -> UiTree {
    let mut tree = UiTree::new();
    put(dock, &mut tree, size);
    tree
}

fn put(dock: &DockTree, tree: &mut UiTree, size: [f32; 2]) {
    tree.reconcile(&dock.decl("dock").unwrap()).unwrap();
    tree.set_layout_surface(LayoutSurface {
        width: size[0],
        height: size[1],
        ..LayoutSurface::default()
    })
    .unwrap();
    dock.apply(tree, &LAYOUT).unwrap();
    tree.layout_pass(&mut NoMeasure).unwrap();
}

fn r(tree: &UiTree, path: &[&str]) -> [f32; 4] {
    let r = abs(tree, path);
    [r.x, r.y, r.w, r.h]
}

#[test]
fn the_main_panel_takes_the_room_and_the_others_keep_their_pixels() {
    let dock = columns();
    for (w, h) in [(1200.0, 600.0), (1900.0, 1000.0)] {
        let tree = laid(&dock, [w, h]);
        assert_eq!(r(&tree, &["dock", "p0"]), [0.0, 0.0, 270.0, h]);
        assert_eq!(r(&tree, &["dock", "p2"]), [w - 330.0, 0.0, 330.0, h]);
        assert_eq!(
            r(&tree, &["dock", "p1", "p1"]),
            [276.0, h - 220.0, w - 612.0, 220.0]
        );
        assert_eq!(r(&tree, &["dock", "p1", "p0"])[3], h - 226.0);
    }
    // No room for the sizes: they shrink, never under the minimum.
    let tree = laid(&dock, [500.0, 600.0]);
    let (a, v, p) = (
        r(&tree, &["dock", "p0"])[2],
        r(&tree, &["dock", "p1"])[2],
        r(&tree, &["dock", "p2"])[2],
    );
    assert!(v >= 100.0 && a >= 100.0 && p >= 100.0, "{a} {v} {p}");
    assert!(a < 270.0 && p < 330.0 && (a + v + p + 12.0 - 500.0).abs() < 1.5);
    // A low window: the pane under the main one gives its room first, down to its minimum, then
    // the main one, and both come back.
    for (h, log) in [(376.0, 220.0), (300.0, 144.0), (200.0, 50.0), (110.0, 50.0)] {
        let tree = laid(&dock, [1200.0, h]);
        let low = r(&tree, &["dock", "p1", "p1"])[3];
        assert!((low - log).abs() < 1.0, "{h}: {low} for {log}");
        let view = r(&tree, &["dock", "p1", "p0"])[3];
        assert!((view + low + 6.0 - h).abs() < 1.0, "{h}: {view}");
    }
    // Without the main panel the panes share by their sizes.
    let mut none = columns();
    none.hide("view").unwrap();
    none.hide("game").unwrap();
    let tree = laid(&none, [1212.0, 600.0]);
    let sum = 270.0 + 500.0 + 330.0;
    assert!((r(&tree, &["dock", "p0"])[2] - 1200.0 * 270.0 / sum).abs() < 1.0);
    assert_eq!(r(&tree, &["dock", "p1", "p1"])[3], 600.0, "the log alone");
}

#[test]
fn a_hidden_panel_keeps_its_place_and_comes_back() {
    let mut dock = columns();
    let before = dock.clone();
    let tree = laid(&dock, [1200.0, 600.0]);
    let was = r(&tree, &["dock", "p2"]);
    dock.hide("props").unwrap();
    assert!(!dock.contains("props") && dock.holds("props"));
    assert_eq!(dock.panels(), ["tree", "view", "game", "log"]);
    assert_eq!(dock.all_panels().len(), 5);
    dock.validate().unwrap();
    let tree = laid(&dock, [1200.0, 600.0]);
    assert_eq!(r(&tree, &["dock", "p1"])[2], 1200.0 - 276.0);
    assert_eq!(
        tree.is_visible(at(&tree, &["dock", "d1"])),
        Some(false),
        "its divider goes with it"
    );
    // Saved and read again; then shown where it was.
    let text = dock.to_text();
    assert!(text.ends_with("closed props\n"), "{text}");
    let mut dock = DockTree::from_text(&text).unwrap();
    dock.set_main("view");
    assert!(dock.show("props") && !dock.show("props"));
    assert_eq!(dock, before);
    let tree = laid(&dock, [1200.0, 600.0]);
    assert_eq!(r(&tree, &["dock", "p2"]), was);
    // A tab: the one beside it comes to the front, and it returns as the tab it was.
    dock.hide("view").unwrap();
    assert!(dock.to_text().contains("stack 1 view game"));
    dock.hide("game").unwrap();
    dock.validate().unwrap();
    assert!(dock.show("view"));
    assert!(dock.to_text().contains("stack 0 view game"));
    // The last one: nothing is declared and the way back is there.
    for id in ["tree", "view", "log", "props"] {
        dock.hide(id).unwrap();
    }
    assert!(dock.decl("dock").is_none());
    assert_eq!(dock.panels().len(), 0);
    assert!(dock.hide("view").is_err() && dock.hide("nobody").is_err());
    // A panel docked into an empty window gets it all; the rest still return.
    dock.dock_in(
        "fresh",
        DockTarget::Root,
        DockSide::Center,
        [1200.0, 600.0],
        6.0,
    )
    .unwrap();
    let tree = laid(&dock, [1200.0, 600.0]);
    let shown = abs(&tree, &["dock", "p3"]);
    assert_eq!([shown.w, shown.h], [1200.0, 600.0]);
    assert!(dock.show("tree"));
    dock.validate().unwrap();
    // Moving a closed panel opens it there; a panel taken out leaves no mark.
    dock.dock("props", DockTarget::Panel("tree"), DockSide::Bottom)
        .unwrap();
    assert!(dock.contains("props"));
    dock.hide("props").unwrap();
    dock.close("props").unwrap();
    assert!(!dock.holds("props") && !dock.to_text().contains("props"));
    dock.validate().unwrap();
}

#[test]
fn absent_panels_keep_their_places_in_the_text() {
    let mut dock = columns();
    dock.set_absent(["view".to_owned(), "log".to_owned()]);
    assert_eq!(dock.panels(), ["tree", "game", "props"]);
    dock.validate().unwrap();
    assert!(!dock.show("log"), "it cannot be shown");
    let text = dock.to_text();
    assert!(!text.contains("closed"), "{text}");
    assert!(text.contains("view game") && text.contains("stack 0 log"));
}

#[test]
fn the_maximised_panel_fills_the_dock_and_is_not_saved() {
    let mut dock = columns();
    let text = dock.to_text();
    let mut tree = laid(&dock, [1200.0, 600.0]);
    let was: Vec<[f32; 4]> = [&["dock", "p0"][..], &["dock", "p1", "p1"], &["dock", "p2"]]
        .iter()
        .map(|p| r(&tree, p))
        .collect();
    dock.maximise("log").unwrap();
    assert_eq!(
        (dock.maximised(), dock.to_text()),
        (Some("log"), text.clone())
    );
    put(&dock, &mut tree, [1200.0, 600.0]);
    assert_eq!(r(&tree, &["dock", "p1", "p1"]), [0.0, 0.0, 1200.0, 600.0]);
    assert_eq!(tree.is_visible(at(&tree, &["dock", "p0"])), Some(false));
    assert!(
        tree.children(at(&tree, &["dock", "p0"])).next().is_some(),
        "the others stay declared, with their state"
    );
    dock.restore();
    put(&dock, &mut tree, [1200.0, 600.0]);
    let now: Vec<[f32; 4]> = [&["dock", "p0"][..], &["dock", "p1", "p1"], &["dock", "p2"]]
        .iter()
        .map(|p| r(&tree, p))
        .collect();
    assert_eq!(now, was);
    // A tab of the same stack takes its place, any other panel restores; so does a change.
    dock.maximise("view").unwrap();
    dock.activate_tab("game").unwrap();
    assert_eq!(dock.maximised(), Some("game"));
    dock.activate_tab("props").unwrap();
    assert_eq!(dock.maximised(), None);
    dock.maximise("view").unwrap();
    dock.hide("tree").unwrap();
    assert_eq!(dock.maximised(), None);
    dock.maximise("view").unwrap();
    assert!(dock.show("tree"));
    assert_eq!(dock.maximised(), None);
    dock.maximise("view").unwrap();
    dock.dock("log", DockTarget::Root, DockSide::Left).unwrap();
    assert_eq!(dock.maximised(), None);
    assert_eq!(
        dock.maximise("nobody").unwrap_err().code(),
        INVALID_CONSTRAINT.code
    );
}

#[test]
fn a_new_pane_takes_half_of_its_target_and_a_quarter_of_the_window() {
    let extent = [1200.0, 600.0];
    // Beside a column: half of its pixels.
    let mut dock = columns();
    dock.dock_in(
        "log",
        DockTarget::Panel("props"),
        DockSide::Left,
        extent,
        6.0,
    )
    .unwrap();
    assert!(dock.to_text().contains("split row 270 500 162 162"));
    // Beside the main panel: half of the room it has in this window, not of its stored size.
    let mut dock = columns();
    dock.dock_in(
        "log",
        DockTarget::Panel("view"),
        DockSide::Right,
        extent,
        6.0,
    )
    .unwrap();
    let tree = laid(&dock, extent);
    let (v, l) = (abs(&tree, &["dock", "p1"]).w, abs(&tree, &["dock", "p2"]).w);
    assert_eq!((v, l), (291.0, 291.0));
    // Above it, in its column.
    let mut dock = columns();
    dock.dock_in(
        "tree",
        DockTarget::Panel("view"),
        DockSide::Top,
        extent,
        6.0,
    )
    .unwrap();
    let tree = laid(&dock, extent);
    assert_eq!(abs(&tree, &["dock", "p0", "p0"]).h, 184.0);
    // The whole side of the window.
    let mut dock = columns();
    dock.dock_in("log", DockTarget::Root, DockSide::Bottom, extent, 6.0)
        .unwrap();
    let tree = laid(&dock, extent);
    assert_eq!(r(&tree, &["dock", "p1"]), [0.0, 450.0, 1200.0, 150.0]);
    assert_eq!(r(&tree, &["dock", "p0", "p0"]), [0.0, 0.0, 270.0, 444.0]);
    dock.dock_in("props", DockTarget::Root, DockSide::Left, extent, 6.0)
        .unwrap();
    let tree = laid(&dock, extent);
    assert_eq!(r(&tree, &["dock", "p0"]), [0.0, 0.0, 300.0, 600.0]);
    // A tab keeps every size; a refused drop changes nothing.
    let before = dock.clone();
    assert!(dock
        .dock_in("log", DockTarget::Panel("log"), DockSide::Left, extent, 6.0)
        .is_err());
    assert_eq!(dock, before);
}

#[test]
fn shares_become_pixels_of_the_dock() {
    let mut dock = DockTree::from_text(
        "atlas-dock 1\ndocked\n  split row 1 3\n    stack 0 a\n    split column 1 1\n      stack 0 b\n      stack 0 c\n",
    )
    .unwrap();
    assert!(!dock.in_pixels());
    dock.to_pixels([806.0, 406.0], 6.0);
    let text = dock.to_text();
    assert_eq!(
        text,
        "atlas-dock 2\ndocked px\n  split row 200 600\n    stack 0 a\n    split column 200 200\n      stack 0 b\n      stack 0 c\n"
    );
    dock.to_pixels([9.0, 9.0], 6.0);
    assert_eq!(dock.to_text(), text, "once");
    assert_eq!(dock.room("c", [806.0, 406.0], 6.0), Some([600.0, 200.0]));
    assert_eq!(dock.room("nobody", [806.0, 406.0], 6.0), None);
}

#[test]
fn a_divider_between_shown_panes_skips_the_hidden_one() {
    let mut dock = DockTree::from_text(
        "atlas-dock 2\ndocked px\n  split row 200 150 300 400\n    stack 0 a\n    stack 0 b\n    stack 0 c\n    stack 0 d\n",
    )
    .unwrap();
    dock.set_main("d");
    dock.hide("b").unwrap();
    let mut tree = laid(&dock, [1200.0, 400.0]);
    let root = tree.root().unwrap();
    let spec = dock.splits(&tree, root, &LAYOUT).remove(0).spec;
    assert_eq!(spec.min, [100.0, 0.0, 100.0, 100.0]);
    // The strip before `c` is between `a` and `c`.
    let sizes = tree.resize_divider(root, &spec, 1, 40.0).unwrap();
    assert_eq!(sizes[..3], [240.0, 0.0, 260.0]);
    dock.resize(&[], &sizes).unwrap();
    assert!(dock.to_text().contains("split row 240 150 260"));
    assert!(dock.resize(&[3], &sizes).is_err());
    // Past the minimum of the pane on the other side of it.
    put(&dock, &mut tree, [1200.0, 400.0]);
    let sizes = tree.resize_divider(root, &spec, 1, 500.0).unwrap();
    assert_eq!(sizes[..3], [400.0, 0.0, 100.0]);
    let sizes = tree.resize_divider(root, &spec, 1, -900.0).unwrap();
    assert_eq!(sizes[..3], [100.0, 0.0, 400.0]);
}

#[test]
fn closed_panels_of_the_text_are_checked() {
    for text in [
        "atlas-dock 2\ndocked px\n  stack 0 a\nclosed b\n",
        "atlas-dock 2\ndocked px\n  stack 0 a b\nclosed a\n",
        "atlas-dock 1\ndocked px\n  stack 0 a\n",
        "atlas-dock 1\ndocked\n  stack 0 a b\nclosed b\n",
        "atlas-dock 2\ndocked\n  stack 0 a b c\nclosed b\nclosed c\n",
    ] {
        let err = DockTree::from_text(text).unwrap_err();
        assert_eq!(err.code(), LAYOUT_DOCUMENT_DAMAGED.code, "{text:?}");
    }
}

#[test]
fn the_least_room_is_the_shown_panes() {
    let mut dock = columns();
    assert_eq!(dock.least_room(&LAYOUT), [312.0, 106.0]);
    dock.hide("props").unwrap();
    assert_eq!(dock.least_room(&LAYOUT), [206.0, 106.0]);
    assert_eq!(DockTree::new().least_room(&LAYOUT), [0.0, 0.0]);
}

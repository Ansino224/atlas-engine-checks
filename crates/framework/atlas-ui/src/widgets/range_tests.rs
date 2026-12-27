//! Scenarios and properties for the slider, the scroll bar, the split handle and popup placement.
#![expect(
    clippy::float_cmp,
    reason = "values come from exact snapping and from exact layout numbers"
)]

use super::test_support::{metrics, surface, Surface};
use super::{place, progress, scroll_bar, slider, snap, split, Side, Widget};
use crate::containers::SplitSpec;
use crate::layout::{Axis, LayoutStyle, Len, NoMeasure, Rect};
use crate::test_support::Rng;
use crate::{Decl, NodeKind};

fn slider_surface(value: f64) -> Surface {
    let w = slider("s", &metrics(), "slider.name", value, [0.0, 10.0], 1.0);
    surface(&w, &["s", "s/fill", "s/thumb", "s/rest"])
}

/// The x that puts the slider thumb centre at this share of the track.
fn x_at(s: &Surface, frac: f32) -> f32 {
    let r = s.rect("s");
    let t = s.rect("thumb").w;
    r.x + t / 2.0 + frac * (r.w - t)
}

#[test]
fn a_slider_follows_the_pointer_and_snaps_to_its_step() {
    let mut s = slider_surface(5.0);
    let y = s.rect("s").y + 5.0;
    let x = x_at(&s, 0.26);
    s.run(&format!(
        "move {x} {y}; down left; up left; expect value s 3"
    ));
    assert!(s.log().contains(&"widget value s 3"), "{:?}", s.log());
    // A drag follows the pointer past the ends and stays in range.
    let (mid, high) = (x_at(&s, 0.5), x_at(&s, 0.9));
    s.run(&format!(
        "move {mid} {y}; down left; move {high} {y}; move 5000 {y}; expect value s 10; move -5000 {y}; expect value s 0; up left"
    ));
    // Lower value in the same drag gesture reports each change once.
    let changes = s
        .log()
        .iter()
        .filter(|l| l.starts_with("widget value"))
        .count();
    assert!(changes >= 4, "{:?}", s.log());
}

#[test]
fn a_slider_moves_with_the_keyboard() {
    let mut s = slider_surface(5.0);
    s.run("focus s; key Right; expect value s 6; key Left; key Left; expect value s 4; key PageUp; expect value s 10; key PageDown; expect value s 0; key End; expect value s 10; key Home; expect value s 0; key Down; expect value s 0; key Up; expect value s 1");
    // Setting the value again from a declaration is snapped and bounded too.
    let w = slider("s", &metrics(), "slider.name", 99.0, [0.0, 10.0], 1.0);
    let t = surface(&w, &["s"]);
    let k = t.run.names.key("s").unwrap();
    assert_eq!(t.run.widgets.access(k).unwrap().value, Some(10.0));
}

#[test]
fn the_slider_fill_follows_the_value() {
    let mut s = slider_surface(0.0);
    let fill_w = |s: &mut Surface| {
        s.tree.layout_pass(&mut NoMeasure).unwrap();
        s.rect("fill").w
    };
    assert!(fill_w(&mut s) < 0.01);
    s.run("focus s; key End");
    let full = fill_w(&mut s);
    let track = s.rect("s").w - s.rect("thumb").w;
    assert!((full - track).abs() < 0.5, "{full} vs {track}");
}

#[test]
fn snap_stays_in_range_and_on_the_grid_for_random_inputs() {
    for seed in 0..400 {
        let mut rng = Rng(seed);
        let min = rng.below(200) as f64 / 4.0 - 25.0;
        let max = min + rng.below(400) as f64 / 8.0;
        let step = if rng.below(5) == 0 {
            0.0
        } else {
            (rng.below(40) + 1) as f64 / 8.0
        };
        let v = rng.below(10_000) as f64 / 20.0 - 250.0;
        let s = snap(v, min, max, step);
        assert!(
            s >= min - 1e-9 && s <= max + 1e-9,
            "seed {seed}: {s} not in [{min}, {max}]"
        );
        if step > 0.0 {
            let k = (s - min) / step;
            assert!(
                (k - k.round()).abs() < 1e-9,
                "seed {seed}: {s} off the grid {min}+k*{step}"
            );
        }
        assert_eq!(snap(s, min, max, step), s, "seed {seed}: not idempotent");
    }
    assert_eq!(snap(f64::NAN, 1.0, 5.0, 1.0), 1.0);
    assert_eq!(snap(f64::INFINITY, 1.0, 5.0, 1.0), 5.0);
    assert_eq!(snap(3.2, 5.0, 1.0, 0.0), 3.2);
}

#[test]
fn a_progress_bar_clamps_its_value() {
    for (v, want) in [(-1.0, 0.0), (0.25, 0.25), (3.0, 1.0), (f64::NAN, 0.0)] {
        let w = progress("p", &metrics(), "p.name", v);
        let s = surface(&w, &["p", "p/fill"]);
        let k = s.run.names.key("p").unwrap();
        assert_eq!(s.run.widgets.access(k).unwrap().value, Some(want));
    }
}

// ---- scroll bar --------------------------------------------------------------------------------

fn scroll_surface() -> Surface {
    let m = metrics();
    let mut scroll = Widget::new(Decl::named("view", NodeKind::Scroll));
    let mut s = LayoutStyle::column().sized(Len::Px(200.0), Len::Px(100.0));
    s.shrink = 0.0;
    scroll.root().layout = Some(s);
    for i in 0..10 {
        let mut row = Widget::new(Decl::named(&format!("r{i}"), NodeKind::Panel));
        let mut st = LayoutStyle::column().sized(Len::Px(200.0), Len::Px(30.0));
        st.shrink = 0.0;
        row.root().layout = Some(st);
        scroll = scroll.child(row);
    }
    let holder = {
        let mut h = Widget::new(Decl::named("holder", NodeKind::Panel));
        h.root().layout = Some(LayoutStyle::row());
        h.child(scroll).child(scroll_bar("bar", &m, Axis::Column))
    };
    let mut s = surface(
        &holder,
        &["holder", "holder/view", "holder/bar", "holder/bar/thumb"],
    );
    let (bar, view) = (
        s.run.names.key("bar").unwrap(),
        s.run.names.key("view").unwrap(),
    );
    s.run.widgets.attach_scroll(bar, view);
    s.run.widgets.sync_scroll(&mut s.tree);
    s.tree.layout_pass(&mut NoMeasure).unwrap();
    s
}

fn offset(s: &Surface) -> f32 {
    s.tree.scroll_offset(s.node("view")).unwrap()[1]
}

#[test]
fn the_thumb_has_the_share_of_the_viewport_and_dragging_it_scrolls_the_view() {
    let mut s = scroll_surface();
    let thumb = s.rect("thumb");
    let bar = s.rect("bar");
    // 100 of 300 px visible: a third of the track.
    assert!((thumb.h - bar.h / 3.0).abs() < 0.5, "{thumb:?} {bar:?}");
    let (x, y) = (thumb.x + 2.0, thumb.y + 5.0);
    s.run(&format!(
        "move {x} {y}; down left; move {x} {}; move {x} {}",
        y + 10.0,
        y + 30.0
    ));
    assert!((offset(&s) - 90.0).abs() < 0.5, "{}", offset(&s));
    s.run("up left");
    s.run.widgets.sync_scroll(&mut s.tree);
    s.tree.layout_pass(&mut NoMeasure).unwrap();
    // The thumb moved with the offset: 90 of 300 is 30 percent of the track.
    let moved = s.rect("thumb").y - s.rect("bar").y;
    assert!((moved - 30.0).abs() < 0.6, "{moved}");
}

#[test]
fn a_click_on_the_track_scrolls_a_page_and_the_wheel_scrolls_too() {
    let mut s = scroll_surface();
    let bar = s.rect("bar");
    let (x, y) = (bar.x + 2.0, bar.y + bar.h - 3.0);
    s.run(&format!("move {x} {y}; down left; up left"));
    assert!((offset(&s) - 100.0).abs() < 0.5, "{}", offset(&s));
    s.run("wheel 0 -40");
    assert!((offset(&s) - 60.0).abs() < 0.5, "{}", offset(&s));
    // Clicking above the thumb pages back, never below zero.
    s.run.widgets.sync_scroll(&mut s.tree);
    s.tree.layout_pass(&mut NoMeasure).unwrap();
    let bar = s.rect("bar");
    s.run(&format!(
        "move {x} {}; down left; up left; down left; up left",
        bar.y + 1.0
    ));
    assert!(offset(&s) >= 0.0 && offset(&s) < 0.5, "{}", offset(&s));
}

// ---- split handle ------------------------------------------------------------------------------

#[test]
fn dragging_a_split_handle_resizes_the_panes() {
    let spec = SplitSpec {
        axis: Axis::Row,
        divider: 6.0,
        min: vec![50.0, 50.0],
    };
    let pane = |n: &str| Widget::new(Decl::named(n, NodeKind::Panel));
    let widget = split("sp", &spec, vec![pane("a"), pane("b")]);
    let mut s = surface(&widget, &["sp", "sp/a", "sp/handle1", "sp/b"]);
    let node = s.node("sp");
    let mut style = LayoutStyle::row().sized(Len::Px(400.0), Len::Px(100.0));
    style.shrink = 0.0;
    s.tree.set_layout_style(node, style).unwrap();
    s.tree.apply_split(node, &spec).unwrap();
    s.tree.layout_pass(&mut NoMeasure).unwrap();
    let before = s.rect("a").w;
    let handle = s.rect("handle1");
    let (x, y) = (handle.x + 2.0, handle.y + 5.0);
    s.run(&format!(
        "move {x} {y}; down left; move {} {y}; move {} {y}; up left",
        x + 8.0,
        x + 40.0
    ));
    s.tree.layout_pass(&mut NoMeasure).unwrap();
    let after = s.rect("a").w;
    assert!(after > before + 30.0, "{before} -> {after}");
    assert!(
        s.log().iter().any(|l| l.starts_with("widget resized sp")),
        "{:?}",
        s.log()
    );
}

#[test]
fn a_split_handle_stays_under_the_pointer() {
    let spec = SplitSpec {
        axis: Axis::Row,
        divider: 6.0,
        min: vec![50.0, 50.0],
    };
    let pane = |n: &str| Widget::new(Decl::named(n, NodeKind::Panel));
    let widget = split("sp", &spec, vec![pane("a"), pane("b")]);
    let mut s = surface(&widget, &["sp", "sp/a", "sp/handle1", "sp/b"]);
    let node = s.node("sp");
    let mut style = LayoutStyle::row().sized(Len::Px(400.0), Len::Px(100.0));
    style.shrink = 0.0;
    s.tree.set_layout_style(node, style).unwrap();
    s.tree.apply_split(node, &spec).unwrap();
    s.tree.layout_pass(&mut NoMeasure).unwrap();
    let before = s.rect("a").w;
    let handle = s.rect("handle1");
    let (x, y) = (handle.x + 2.0, handle.y + 5.0);
    // Far past the smallest size and back: the handle waits for the pointer.
    s.run(&format!(
        "move {x} {y}; down left; move {} {y}; move {} {y}; move {} {y}",
        x - 20.0,
        x - 500.0,
        x - 100.0
    ));
    s.tree.layout_pass(&mut NoMeasure).unwrap();
    assert!((s.rect("a").w - (before - 100.0)).abs() <= 1.0);
    s.run("up left");
}

// ---- placement ---------------------------------------------------------------------------------

#[test]
fn placement_stays_inside_the_surface_whenever_the_popup_fits() {
    let sides = [Side::Below, Side::Above, Side::Left, Side::Right];
    for seed in 0..600 {
        let mut rng = Rng(seed);
        let surface = [100.0 + rng.below(700) as f32, 100.0 + rng.below(500) as f32];
        let size = [
            1.0 + rng.below(surface[0] as u64) as f32,
            1.0 + rng.below(surface[1] as u64) as f32,
        ];
        let anchor = Rect {
            x: rng.below(surface[0] as u64) as f32,
            y: rng.below(surface[1] as u64) as f32,
            w: 1.0 + rng.below(100) as f32,
            h: 1.0 + rng.below(40) as f32,
        };
        for side in sides {
            let r = place(anchor, size, surface, side);
            assert_eq!([r.w, r.h], size);
            assert!(
                r.x >= 0.0 && r.y >= 0.0 && r.x + r.w <= surface[0] && r.y + r.h <= surface[1],
                "seed {seed} {side:?}: {r:?} in {surface:?} for {anchor:?}"
            );
        }
    }
}

#[test]
fn placement_prefers_the_asked_side_and_flips_when_it_does_not_fit() {
    let anchor = Rect {
        x: 100.0,
        y: 100.0,
        w: 50.0,
        h: 20.0,
    };
    let below = place(anchor, [80.0, 60.0], [800.0, 600.0], Side::Below);
    assert_eq!((below.x, below.y), (100.0, 120.0));
    let flipped = place(
        Rect { y: 560.0, ..anchor },
        [80.0, 60.0],
        [800.0, 600.0],
        Side::Below,
    );
    assert_eq!(flipped.y, 500.0);
    let left = place(
        Rect { x: 740.0, ..anchor },
        [80.0, 60.0],
        [800.0, 600.0],
        Side::Right,
    );
    assert_eq!(left.x, 660.0);
}

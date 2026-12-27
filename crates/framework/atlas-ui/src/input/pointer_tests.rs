//! Pointer events: hover, bubbling, capture, click, double click, drag, wheel, commands.

use atlas_ui_style::component::StateFlags;

use crate::containers::SplitSpec;
use crate::input::test_support::{boxed, button, feed, key, lay, names, node, ptr, put, scene};
use crate::input::{
    Action, Dispatch, EventKind, InputEvent, Key, KeyEvent, NodeProps, Phase, PointerKind,
};
use crate::layout::{Axis, LayoutStyle, Len, NoMeasure};
use crate::{Decl, Dirty, InputRouter, NodeKind, UiTree};

const PATHS: [&str; 4] = ["root", "root/a", "root/a/lbl", "root/b"]; // fixed: the nodes of the scene

fn two_buttons() -> UiTree {
    let decl = boxed("root")
        .child(button("a").child(Decl::named("lbl", NodeKind::Label)))
        .child(button("b"));
    let mut tree = scene(&decl);
    put(&mut tree, "root/a", [0.0, 0.0, 100.0, 100.0]);
    put(&mut tree, "root/a/lbl", [10.0, 10.0, 50.0, 50.0]);
    put(&mut tree, "root/b", [200.0, 0.0, 100.0, 100.0]);
    lay(&mut tree);
    tree
}

use PointerKind::{Cancel, Down, Move, Up, Wheel};

#[test]
fn hover_enters_and_leaves_and_flags_the_target_and_interactive_ancestors() {
    let mut tree = two_buttons();
    let n = names(&tree, &PATHS);
    let mut router = InputRouter::new();
    tree.clear_dirty_all();
    let log = feed(&mut router, &mut tree, &n, &[ptr(Move, 20.0, 20.0, 0)]);
    assert_eq!(
        log,
        ["enter root", "enter a", "enter lbl", "move root/a/lbl"]
    );
    let a = node(&tree, "root/a");
    let lbl = node(&tree, "root/a/lbl");
    assert!(tree.flags(a).unwrap().contains(StateFlags::HOVER));
    assert!(tree.flags(lbl).unwrap().contains(StateFlags::HOVER));
    assert!(!tree
        .flags(node(&tree, "root"))
        .unwrap()
        .contains(StateFlags::HOVER));
    assert!(tree.dirty(a).unwrap().contains(Dirty::STYLE));
    assert_eq!(router.hovered().len(), 3);

    let log = feed(&mut router, &mut tree, &n, &[ptr(Move, 250.0, 20.0, 1)]);
    assert_eq!(log, ["leave lbl", "leave a", "enter b", "move root/b"]);
    assert_eq!(tree.flags(a), Some(StateFlags::NONE));
    assert!(tree
        .flags(node(&tree, "root/b"))
        .unwrap()
        .contains(StateFlags::HOVER));

    let log = feed(&mut router, &mut tree, &n, &[ptr(Move, 250.0, 21.0, 2)]);
    assert_eq!(
        log,
        ["move root/b"],
        "a move inside the same node enters and leaves nothing"
    );
}

#[test]
fn an_event_bubbles_through_the_path_in_dom_order() {
    let mut tree = two_buttons();
    let n = names(&tree, &PATHS);
    let mut router = InputRouter::new();
    let mut out = Vec::new();
    router.handle(&mut tree, &ptr(Down, 20.0, 20.0, 0), &mut out);
    let Some(Action::Event(d)) = out
        .iter()
        .find(|a| matches!(a, Action::Event(d) if matches!(d.event, EventKind::Pointer(_))))
    else {
        panic!("no down event");
    };
    assert_eq!(d.target, key(&tree, "root/a/lbl"));
    let visits: Vec<_> = d.visits().map(|(k, p)| (n.name(k), p)).collect();
    assert_eq!(
        visits,
        [
            ("root".to_owned(), Phase::Capture),
            ("a".to_owned(), Phase::Capture),
            ("lbl".to_owned(), Phase::Target),
            ("a".to_owned(), Phase::Bubble),
            ("root".to_owned(), Phase::Bubble),
        ]
    );
    let enter = Dispatch {
        target: d.target,
        path: vec![d.target],
        event: EventKind::Enter { pointer_id: 0 },
    };
    assert_eq!(enter.visits().count(), 1, "enter does not bubble");
}

#[test]
fn press_sets_pressed_and_release_clears_it() {
    let mut tree = two_buttons();
    let n = names(&tree, &PATHS);
    let mut router = InputRouter::new();
    feed(&mut router, &mut tree, &n, &[ptr(Down, 20.0, 20.0, 0)]);
    let a = node(&tree, "root/a");
    assert!(tree.flags(a).unwrap().contains(StateFlags::PRESSED));
    feed(&mut router, &mut tree, &n, &[ptr(Up, 20.0, 20.0, 10)]);
    assert!(!tree.flags(a).unwrap().contains(StateFlags::PRESSED));
}

#[test]
fn a_press_focuses_the_nearest_focusable_without_showing_the_ring() {
    let mut tree = two_buttons();
    let n = names(&tree, &PATHS);
    let mut router = InputRouter::new();
    let log = feed(&mut router, &mut tree, &n, &[ptr(Down, 20.0, 20.0, 0)]);
    assert!(
        log.contains(&"focus - -> a pointer hidden".to_owned()),
        "{log:?}"
    );
    assert_eq!(router.focused(), Some(key(&tree, "root/a")));
    assert!(!router.focus_visible());
}

fn clicks(gap_ms: u64, dx: f32) -> Vec<String> {
    let mut tree = two_buttons();
    let n = names(&tree, &PATHS);
    let mut router = InputRouter::new();
    let log = feed(
        &mut router,
        &mut tree,
        &n,
        &[
            ptr(Down, 20.0, 20.0, 1000),
            ptr(Up, 20.0, 20.0, 1010),
            ptr(Down, 20.0 + dx, 20.0, 1000 + gap_ms),
            ptr(Up, 20.0 + dx, 20.0, 1010 + gap_ms),
        ],
    );
    log.into_iter()
        .filter(|l| l.starts_with("click") || l.starts_with("dblclick"))
        .collect()
}

#[test]
fn click_is_down_and_up_on_the_same_node() {
    let mut tree = two_buttons();
    let n = names(&tree, &PATHS);
    let mut router = InputRouter::new();
    let log = feed(
        &mut router,
        &mut tree,
        &n,
        &[ptr(Down, 20.0, 20.0, 0), ptr(Up, 20.0, 20.0, 5)],
    );
    assert!(log.contains(&"click root/a/lbl".to_owned()));
    let log = feed(
        &mut router,
        &mut tree,
        &n,
        &[ptr(Down, 20.0, 20.0, 9000), ptr(Up, 250.0, 20.0, 9005)],
    );
    assert!(!log.iter().any(|l| l.starts_with("click")), "{log:?}");
}

#[test]
fn double_click_uses_the_input_clock_window() {
    assert_eq!(
        clicks(400, 0.0),
        [
            "click root/a/lbl",
            "click root/a/lbl",
            "dblclick root/a/lbl"
        ]
    );
    assert_eq!(clicks(500, 0.0).len(), 3, "the window is inclusive");
    assert_eq!(clicks(501, 0.0), ["click root/a/lbl", "click root/a/lbl"]);
}

#[test]
fn double_click_needs_the_second_click_near_the_first() {
    assert_eq!(clicks(100, 3.0).len(), 3);
    assert_eq!(clicks(100, 5.0).len(), 2);
}

#[test]
fn a_third_click_starts_a_new_count() {
    let mut tree = two_buttons();
    let n = names(&tree, &PATHS);
    let mut router = InputRouter::new();
    let mut ev = Vec::new();
    for t in [0u64, 100, 200] {
        ev.push(ptr(Down, 20.0, 20.0, t));
        ev.push(ptr(Up, 20.0, 20.0, t + 1));
    }
    let log = feed(&mut router, &mut tree, &n, &ev);
    assert_eq!(log.iter().filter(|l| l.starts_with("dblclick")).count(), 1);
}

#[test]
fn a_drag_starts_at_the_threshold_and_replaces_the_click() {
    let mut tree = two_buttons();
    let n = names(&tree, &PATHS);
    let mut router = InputRouter::new();
    let log = feed(
        &mut router,
        &mut tree,
        &n,
        &[ptr(Down, 20.0, 20.0, 0), ptr(Move, 23.0, 20.0, 1)],
    );
    assert!(!log.iter().any(|l| l.starts_with("drag")), "{log:?}");
    let log = feed(&mut router, &mut tree, &n, &[ptr(Move, 24.0, 20.0, 2)]);
    assert!(log.contains(&"dragstart root/a/lbl".to_owned()), "{log:?}");
    assert!(log.contains(&"dragmove root/a/lbl".to_owned()));
    let log = feed(
        &mut router,
        &mut tree,
        &n,
        &[ptr(Move, 60.0, 20.0, 3), ptr(Up, 60.0, 20.0, 4)],
    );
    assert!(!log.iter().any(|l| l.starts_with("dragstart")));
    assert!(log.contains(&"dragend root/a/lbl".to_owned()), "{log:?}");
    assert!(!log.iter().any(|l| l.starts_with("click")));
}

fn capture_router(tree: &UiTree) -> InputRouter {
    let mut router = InputRouter::new();
    router.set_props(key(tree, "root/a"), NodeProps::new().capture_on_press());
    router
}

#[test]
fn a_captured_pointer_keeps_its_node_until_up() {
    let mut tree = two_buttons();
    let n = names(&tree, &PATHS);
    let mut router = capture_router(&tree);
    let log = feed(&mut router, &mut tree, &n, &[ptr(Down, 20.0, 20.0, 0)]);
    assert!(log.contains(&"down root/a".to_owned()), "{log:?}");
    assert_eq!(router.captured(0), Some(key(&tree, "root/a")));
    let log = feed(
        &mut router,
        &mut tree,
        &n,
        &[ptr(Move, 500.0, 500.0, 1), ptr(Move, 250.0, 20.0, 2)],
    );
    assert!(
        log.iter()
            .all(|l| l == "move root/a" || l.starts_with("drag")),
        "{log:?}"
    );
    assert!(!log
        .iter()
        .any(|l| l.starts_with("enter") || l.starts_with("leave")));
    let log = feed(&mut router, &mut tree, &n, &[ptr(Up, 500.0, 500.0, 3)]);
    assert!(log.contains(&"up root/a".to_owned()), "{log:?}");
    assert_eq!(router.captured(0), None);
    let log = feed(&mut router, &mut tree, &n, &[ptr(Move, 250.0, 20.0, 4)]);
    assert!(
        log.contains(&"enter b".to_owned()),
        "hover works again: {log:?}"
    );
}

#[test]
fn a_cancel_releases_the_capture_and_the_press() {
    let mut tree = two_buttons();
    let n = names(&tree, &PATHS);
    let mut router = capture_router(&tree);
    feed(
        &mut router,
        &mut tree,
        &n,
        &[ptr(Down, 20.0, 20.0, 0), ptr(Move, 40.0, 20.0, 1)],
    );
    let log = feed(&mut router, &mut tree, &n, &[ptr(Cancel, 40.0, 20.0, 2)]);
    assert!(log.contains(&"dragcancel root/a".to_owned()), "{log:?}");
    assert!(log.contains(&"cancel root/a".to_owned()));
    assert_eq!(router.captured(0), None);
    assert!(!tree
        .flags(node(&tree, "root/a"))
        .unwrap()
        .contains(StateFlags::PRESSED));
}

#[test]
fn removing_the_captured_node_cancels_the_capture() {
    let mut tree = two_buttons();
    let n = names(&tree, &PATHS);
    let mut router = capture_router(&tree);
    feed(&mut router, &mut tree, &n, &[ptr(Down, 20.0, 20.0, 0)]);
    let a = key(&tree, "root/a");
    tree.reconcile(&boxed("root").child(button("b"))).unwrap();
    let mut out = Vec::new();
    router.after_reconcile(&mut tree, &mut out);
    assert!(out.iter().any(|x| matches!(x, Action::Event(d) if d.target == a && matches!(&d.event, EventKind::Pointer(p) if p.kind == Cancel))), "{out:?}");
    assert_eq!(router.captured(0), None);
}

#[test]
fn escape_cancels_a_captured_gesture_and_is_not_delivered() {
    let mut tree = two_buttons();
    let n = names(&tree, &PATHS);
    let mut router = capture_router(&tree);
    feed(
        &mut router,
        &mut tree,
        &n,
        &[ptr(Down, 20.0, 20.0, 0), ptr(Move, 40.0, 20.0, 1)],
    );
    let log = feed(
        &mut router,
        &mut tree,
        &n,
        &[InputEvent::Key(KeyEvent::press(Key::Escape))],
    );
    assert!(log.contains(&"dragcancel root/a".to_owned()), "{log:?}");
    assert!(!log.iter().any(|l| l.starts_with("key")));
    assert_eq!(router.captured(0), None);
}

#[test]
fn a_click_requests_the_command_of_its_node() {
    let mut tree = two_buttons();
    let n = names(&tree, &PATHS);
    let mut router = InputRouter::new();
    router.set_props(key(&tree, "root/a"), NodeProps::new().command("file.save"));
    let log = feed(
        &mut router,
        &mut tree,
        &n,
        &[ptr(Down, 20.0, 20.0, 0), ptr(Up, 20.0, 20.0, 1)],
    );
    let click = log
        .iter()
        .position(|l| l == "click root/a/lbl")
        .expect("click");
    assert_eq!(log[click + 1], "command file.save");
    let log = feed(
        &mut router,
        &mut tree,
        &n,
        &[ptr(Down, 250.0, 20.0, 9000), ptr(Up, 250.0, 20.0, 9001)],
    );
    assert!(!log.iter().any(|l| l.starts_with("command")));
}

#[test]
fn a_button_inside_a_capturing_node_gets_its_press() {
    // A capturing surface (a viewport) with a button over it: the press goes to the deepest
    // node that takes presses, so the button gets its click and its command; the surface
    // keeps its capture for presses that land on it or on a child that takes none.
    let decl = boxed("root").child(
        boxed("view")
            .child(button("btn").child(Decl::named("lbl", NodeKind::Label)))
            .child(Decl::named("mark", NodeKind::Label)),
    );
    let mut tree = scene(&decl);
    put(&mut tree, "root/view", [100.0, 100.0, 400.0, 300.0]);
    put(&mut tree, "root/view/btn", [10.0, 10.0, 80.0, 30.0]);
    put(&mut tree, "root/view/btn/lbl", [5.0, 5.0, 40.0, 20.0]);
    put(&mut tree, "root/view/mark", [200.0, 200.0, 40.0, 40.0]);
    lay(&mut tree);
    let paths = [
        "root",
        "root/view",
        "root/view/btn",
        "root/view/btn/lbl",
        "root/view/mark",
    ];
    let n = names(&tree, &paths);
    let mut router = InputRouter::new();
    router.set_props(key(&tree, "root/view"), NodeProps::new().capture_on_press());
    router.set_props(
        key(&tree, "root/view/btn"),
        NodeProps::new().command("view.toggle"),
    );
    let log = feed(
        &mut router,
        &mut tree,
        &n,
        &[ptr(Down, 120.0, 120.0, 0), ptr(Up, 120.0, 120.0, 1)],
    );
    assert!(
        log.contains(&"down root/view/btn/lbl".to_owned()),
        "{log:?}"
    );
    let click = log
        .iter()
        .position(|l| l == "click root/view/btn/lbl")
        .unwrap_or_else(|| panic!("the button is clicked: {log:?}"));
    assert_eq!(log[click + 1], "command view.toggle");
    assert_eq!(router.captured(0), None);

    // A press on the label of the surface still captures for the surface.
    let log = feed(&mut router, &mut tree, &n, &[ptr(Down, 310.0, 310.0, 9000)]);
    assert!(log.contains(&"down root/view".to_owned()), "{log:?}");
    assert_eq!(router.captured(0), Some(key(&tree, "root/view")));
}

#[test]
fn a_command_or_focus_below_a_capturing_node_keeps_the_press() {
    // Either is enough: a panel with only a command, a button with only focus. The capturing
    // node takes focus itself, which does not count against its own capture.
    let decl = boxed("root").child(
        boxed("view")
            .child(boxed("chip"))
            .child(button("knob"))
            .child(Decl::named("mark", NodeKind::Label)),
    );
    let mut tree = scene(&decl);
    put(&mut tree, "root/view", [100.0, 100.0, 400.0, 300.0]);
    put(&mut tree, "root/view/chip", [10.0, 10.0, 40.0, 20.0]);
    put(&mut tree, "root/view/knob", [10.0, 50.0, 40.0, 20.0]);
    put(&mut tree, "root/view/mark", [200.0, 200.0, 40.0, 40.0]);
    lay(&mut tree);
    let paths = [
        "root",
        "root/view",
        "root/view/chip",
        "root/view/knob",
        "root/view/mark",
    ];
    let n = names(&tree, &paths);
    let mut router = InputRouter::new();
    router.set_props(
        key(&tree, "root/view"),
        NodeProps::new().focusable(true).capture_on_press(),
    );
    router.set_props(
        key(&tree, "root/view/chip"),
        NodeProps::new().command("view.chip"),
    );
    let log = feed(
        &mut router,
        &mut tree,
        &n,
        &[ptr(Down, 120.0, 120.0, 0), ptr(Up, 120.0, 120.0, 1)],
    );
    assert!(log.contains(&"command view.chip".to_owned()), "{log:?}");
    let log = feed(&mut router, &mut tree, &n, &[ptr(Down, 120.0, 160.0, 5000)]);
    assert!(log.contains(&"down root/view/knob".to_owned()), "{log:?}");
    assert_eq!(router.captured(0), None);
    feed(&mut router, &mut tree, &n, &[ptr(Up, 120.0, 160.0, 5001)]);
    feed(&mut router, &mut tree, &n, &[ptr(Down, 310.0, 310.0, 9000)]);
    assert_eq!(router.captured(0), Some(key(&tree, "root/view")));
}

fn nested_scrolls() -> UiTree {
    let inner = Decl::named("inner", NodeKind::Scroll)
        .child(boxed("r0"))
        .child(boxed("r1"));
    let outer = Decl::named("outer", NodeKind::Scroll)
        .child(inner)
        .child(boxed("pad"));
    let mut tree = scene(&boxed("root").child(outer));
    put(&mut tree, "root/outer", [0.0, 0.0, 100.0, 100.0]);
    put(&mut tree, "root/outer/inner", [0.0, 0.0, 100.0, 100.0]);
    put(&mut tree, "root/outer/inner/r0", [0.0, 0.0, 100.0, 100.0]);
    put(&mut tree, "root/outer/inner/r1", [0.0, 100.0, 100.0, 100.0]);
    put(&mut tree, "root/outer/pad", [0.0, 100.0, 100.0, 200.0]);
    lay(&mut tree);
    tree
}

#[test]
fn the_wheel_scrolls_the_nearest_scrollable_and_chains_at_its_end() {
    let mut tree = nested_scrolls();
    let n = names(
        &tree,
        &[
            "root",
            "root/outer",
            "root/outer/inner",
            "root/outer/inner/r0",
        ],
    );
    let mut router = InputRouter::new();
    let wheel = |t| {
        InputEvent::Pointer(
            crate::input::PointerEvent::new(Wheel, [10.0, 10.0], t).wheel([0.0, 60.0]),
        )
    };
    let scrolls = |log: Vec<String>| {
        log.into_iter()
            .filter(|l| l.starts_with("scroll"))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        scrolls(feed(&mut router, &mut tree, &n, &[wheel(0)])),
        ["scroll inner 0 60"]
    );
    assert_eq!(
        scrolls(feed(&mut router, &mut tree, &n, &[wheel(1)])),
        ["scroll inner 0 100"]
    );
    assert_eq!(
        scrolls(feed(&mut router, &mut tree, &n, &[wheel(2)])),
        ["scroll outer 0 60"]
    );
    assert_eq!(
        tree.scroll_offset(node(&tree, "root/outer")),
        Some([0.0, 60.0])
    );
}

#[test]
fn a_node_that_takes_the_wheel_keeps_its_scroll_container_still() {
    let mut tree = nested_scrolls();
    let n = names(
        &tree,
        &[
            "root",
            "root/outer",
            "root/outer/inner",
            "root/outer/inner/r0",
        ],
    );
    let mut router = InputRouter::new();
    router.set_props(
        key(&tree, "root/outer/inner/r0"),
        NodeProps::new().takes_wheel(),
    );
    let wheel = InputEvent::Pointer(
        crate::input::PointerEvent::new(Wheel, [10.0, 10.0], 0).wheel([0.0, 60.0]),
    );
    let log = feed(&mut router, &mut tree, &n, &[wheel]);
    assert!(!log.iter().any(|l| l.starts_with("scroll")), "{log:?}");
    assert!(
        log.iter().any(|l| l.contains("r0")),
        "the node still gets it: {log:?}"
    );
    assert_eq!(
        tree.scroll_offset(node(&tree, "root/outer/inner")),
        Some([0.0, 0.0])
    );
}

#[test]
fn a_divider_drag_through_capture_resizes_a_split() {
    let spec = SplitSpec {
        axis: Axis::Row,
        divider: 4.0,
        min: vec![20.0; 3],
    };
    let split = Decl::named("split", NodeKind::Split)
        .child(boxed("a"))
        .child(boxed("d0"))
        .child(boxed("b"))
        .child(boxed("d1"))
        .child(boxed("c"));
    let mut tree = scene(&boxed("root").child(split));
    let split_node = node(&tree, "root/split");
    tree.set_layout_style(
        split_node,
        LayoutStyle::row().sized(Len::Px(500.0), Len::Px(100.0)),
    )
    .unwrap();
    tree.apply_split(split_node, &spec).unwrap();
    tree.layout_pass(&mut NoMeasure).unwrap();
    let d0 = node(&tree, "root/split/d0");
    let r = tree.layout_abs_rect(d0).unwrap();
    let before = tree.layout_abs_rect(node(&tree, "root/split/a")).unwrap().w;

    let mut router = InputRouter::new();
    router.set_props(
        key(&tree, "root/split/d0"),
        NodeProps::new().capture_on_press(),
    );
    let (x, y) = (r.x + r.w / 2.0, r.y + 10.0);
    let mut out = Vec::new();
    router.handle(&mut tree, &ptr(Down, x, y, 0), &mut out);
    out.clear();
    // The pointer leaves the split (y = 500) and the divider still follows it.
    let mut prev = x;
    for (i, dx) in [10.0f32, 20.0, 30.0].into_iter().enumerate() {
        router.handle(&mut tree, &ptr(Move, x + dx, 500.0, 1 + i as u64), &mut out);
        for a in out.drain(..) {
            if let Action::Event(Dispatch {
                event: EventKind::DragMove { position, .. },
                ..
            }) = a
            {
                tree.resize_divider(split_node, &spec, 0, position[0] - prev)
                    .unwrap();
                prev = position[0];
                tree.layout_pass(&mut NoMeasure).unwrap();
            }
        }
    }
    router.handle(&mut tree, &ptr(Up, x + 30.0, 500.0, 9), &mut out);
    let after = tree.layout_abs_rect(node(&tree, "root/split/a")).unwrap().w;
    assert!((after - before - 30.0).abs() < 1.5, "{before} -> {after}");
    assert_eq!(router.captured(0), None);
}

//! Audit findings 5 and 6: the strips between the panels move them, live, down to a smallest
//! size, and the layout keeps it; a tooltip floats over the window by the pointer and moves
//! nothing.

use atlas_platform::{ButtonState, MouseButton, PlatformEvent};
use atlas_ui::layout::Rect;
use atlas_ui::UiNode;

use crate::chrome::{BODY, DOCK, TIPS};
use crate::panels::{console, hierarchy, inspector};
use crate::session::ThemeChoice;
use crate::strings::Lang;
use crate::studio_support::{Rig, FRAME, SCENE};

fn rect(r: &Rig, node: UiNode) -> Rect {
    r.tree().layout_abs_rect(node).unwrap()
}

fn panel(r: &Rig, id: &str) -> Rect {
    let slot = r.slot(id).unwrap();
    rect(r, slot)
}

fn divider(r: &Rig, path: &[&str]) -> (f32, f32) {
    let mut all = vec!["studio", BODY, DOCK];
    all.extend(path);
    r.centre(r.s.node(&all).unwrap())
}

fn to(x: f32, y: f32) -> PlatformEvent {
    PlatformEvent::MouseMove {
        x: f64::from(x),
        y: f64::from(y),
    }
}

fn left(state: ButtonState) -> PlatformEvent {
    PlatformEvent::MouseButton {
        button: MouseButton::Left,
        state,
    }
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() <= 1.0
}

#[test]
fn dragging_a_splitter_resizes_the_panels_and_is_saved() {
    let mut r = Rig::new("split-drag");
    let file = r.dir.path().join(crate::shell::LAYOUT_FILE);
    let start = panel(&r, hierarchy::ID).w;
    let whole = rect(&r, r.s.node(&["studio", BODY, DOCK]).unwrap());
    let (x, y) = divider(&r, &["d0"]);
    r.s.frame(&[to(x, y), left(ButtonState::Pressed)], FRAME);
    // Live: the panels follow before the button is up, and two moves of one frame both count.
    r.s.frame(&[to(x + 20.0, y), to(x + 60.0, y)], FRAME);
    let live = panel(&r, hierarchy::ID).w;
    assert!(near(live, start + 60.0), "{start} -> {live}");
    assert!(!file.exists(), "saved when the drag ends");
    // Past the smallest size and back: the strip waits for the pointer.
    r.s.frame(&[to(0.0, y)], FRAME);
    let least = panel(&r, hierarchy::ID).w;
    assert!((155.0..=165.0).contains(&least), "{least}");
    r.s.frame(&[to(x - start + 200.0, y)], FRAME);
    let back = panel(&r, hierarchy::ID).w;
    assert!(near(back, 200.0), "{back}");
    r.s.frame(&[to(whole.x + whole.w, y)], FRAME);
    let (view, right) = (
        panel(&r, crate::viewport::panel::ID),
        panel(&r, inspector::ID),
    );
    assert!(view.w >= 90.0 && right.x + right.w <= whole.x + whole.w + 1.0);
    r.s.frame(&[to(x + 40.0, y)], FRAME);
    r.s.frame(&[left(ButtonState::Released)], FRAME);
    r.settle();
    let kept = panel(&r, hierarchy::ID).w;
    assert!(near(kept, start + 40.0), "{start} -> {kept}");
    // A nested strip, up.
    let before = panel(&r, console::ID).h;
    let (cx, cy) = divider(&r, &["p1", "d0"]);
    r.s.frame(&[to(cx, cy), left(ButtonState::Pressed)], FRAME);
    r.s.frame(&[to(cx, cy - 50.0)], FRAME);
    r.s.frame(&[left(ButtonState::Released)], FRAME);
    r.settle();
    let after = panel(&r, console::ID).h;
    assert!(near(after, before + 50.0), "{before} -> {after}");
    assert!(near(panel(&r, hierarchy::ID).w, kept));
    // Saved with the layout: opening the project again shows it.
    let saved = std::fs::read_to_string(&file).expect("the layout is saved");
    assert_eq!(saved, r.studio().panels().layout_text());
    let dir = r.dir.path().to_path_buf();
    let mut again = crate::session::Session::studio(
        crate::tests::bridge(),
        &crate::studio_support::options((1280, 720), Lang::En, ThemeChoice::Dark),
    );
    r.s.app_mut().close_project();
    again.app_mut().open(&dir).unwrap();
    std::mem::swap(&mut r.s, &mut again);
    r.settle();
    assert!(near(panel(&r, hierarchy::ID).w, kept));
    assert!(near(panel(&r, console::ID).h, after));
}

/// The shown tooltip.
fn tip(r: &Rig) -> Option<Rect> {
    let node = r.s.node(&["studio", TIPS])?;
    (r.tree().is_visible(node) == Some(true)).then(|| rect(r, node))
}

fn tip_text(r: &Rig) -> String {
    let node = r.s.node(&["studio", TIPS, "text"]);
    node.and_then(|n| r.tree().text(n)).unwrap_or("").to_owned()
}

/// Rests the pointer at a point until a tooltip shows.
fn rest(r: &mut Rig, x: f32, y: f32) -> Rect {
    r.s.frame(&[to(640.0, 60.0)], FRAME);
    r.s.frame(&[to(x, y)], FRAME);
    for _ in 0..60 {
        r.s.frame(&[], FRAME);
        if tip(r).is_some() {
            break;
        }
    }
    let first = tip(r).unwrap_or_else(|| panic!("no tooltip at {x} {y}"));
    // It is placed and filled on the frame it shows, and stays.
    assert!(!tip_text(r).is_empty());
    r.settle();
    assert_eq!(tip(r), Some(first), "it does not move");
    first
}

fn toolbar_button(r: &Rig, name: &str) -> (f32, f32) {
    r.centre(r.toolbar_node(name).unwrap())
}

#[test]
fn a_tooltip_floats_and_moves_no_layout() {
    let mut r = Rig::new("tip-float");
    let layout = |r: &Rig| {
        let body = r.s.node(&["studio", BODY]).unwrap();
        let status = r.s.node(&["studio", crate::chrome::STATUS]).unwrap();
        (rect(r, body), rect(r, status), panel(r, console::ID))
    };
    let before = layout(&r);
    let (x, y) = toolbar_button(&r, "rotate");
    let shown = rest(&mut r, x, y);
    assert_eq!(layout(&r), before, "the tooltip takes no room");
    assert_eq!(tip_text(&r), "Rotate Tool (E)");
    assert!(
        (shown.x - x).abs() < 40.0 && shown.y > y && shown.y < y + 40.0,
        "by the pointer at {x} {y}: {shown:?}"
    );
    assert!(
        shown.w > 40.0 && shown.w < 300.0 && shown.h < 60.0,
        "{shown:?}"
    );
    // Leaving and pressing take it away.
    r.s.frame(&[to(640.0, 600.0)], FRAME);
    r.s.frame(&[], FRAME);
    assert_eq!(tip(&r), None);
    rest(&mut r, x, y);
    r.s.frame(&[left(ButtonState::Pressed)], FRAME);
    r.s.frame(&[], FRAME);
    assert_eq!(tip(&r), None);
    r.s.frame(&[left(ButtonState::Released)], FRAME);
    r.settle();
    assert_eq!(layout(&r), before);
    // The buttons over the 3D picture have theirs.
    for (name, text) in [
        ("projection", "Switch Perspective and Orthographic"),
        ("shading", "Switch Lit and Unlit"),
        ("grid", "Toggle Grid"),
        ("axis_y", "Align View to Axis"),
    ] {
        let view = r.panel(crate::viewport::panel::ID).unwrap();
        let node = find(&r, view, name).unwrap_or_else(|| panic!("{name}"));
        let (x, y) = r.centre(node);
        rest(&mut r, x, y);
        assert!(tip_text(&r).starts_with(text), "{name}: {}", tip_text(&r));
    }
}

/// The node `name` under `from`.
fn find(r: &Rig, from: UiNode, name: &str) -> Option<UiNode> {
    let mut stack = vec![from];
    while let Some(n) = stack.pop() {
        if r.tree().local_key(n) == Some(atlas_ui::LocalKey::named(name)) {
            return Some(n);
        }
        stack.extend(r.tree().children(n));
    }
    None
}

#[test]
fn a_tooltip_stays_inside_the_window() {
    let size = [1280.0, 420.0];
    let mut r = Rig::with(
        "tip-inside",
        SCENE,
        (1280, 420),
        Lang::Es,
        ThemeChoice::Dark,
    );
    let header = r.s.node(&["studio", crate::chrome::HEADER]).unwrap();
    let console = r.slot(console::ID).unwrap();
    for (from, name) in [(header, "target"), (console, "clear")] {
        let node = find(&r, from, name).unwrap_or_else(|| panic!("{name}"));
        let (x, y) = r.centre(node);
        let t = rest(&mut r, x, y);
        assert!(
            t.x >= 0.0 && t.y >= 0.0 && t.x + t.w <= size[0] && t.y + t.h <= size[1],
            "{name}: {t:?}"
        );
        // By the pointer, never over it.
        assert!(t.y < y + 40.0 && t.y + t.h > y - 40.0, "{name}: {t:?}");
        assert!(y < t.y || y > t.y + t.h || x < t.x, "{name}: {t:?}");
    }
}

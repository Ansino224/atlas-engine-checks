//! Helpers of the input tests: scenes with exact rectangles, event shorthands and log lines.

use crate::input::event::{Action, Button, InputEvent, PointerEvent, PointerKind};
use crate::input::script::Names;
use crate::layout::{Edges, LayoutStyle, LayoutSurface, Len, NoMeasure, Position};
use crate::{Decl, InputRouter, LocalKey, NodeKind, UiNode, UiTree, WidgetKey};

pub fn boxed(name: &str) -> Decl {
    Decl::named(name, NodeKind::Panel)
}

pub fn button(name: &str) -> Decl {
    Decl::named(name, NodeKind::Button)
}

pub fn node(tree: &UiTree, path: &str) -> UiNode {
    let mut segs = path.split('/');
    let mut node = tree.root().expect("a root");
    assert_eq!(
        tree.local_key(node),
        Some(LocalKey::named(segs.next().expect("a path")))
    );
    for seg in segs {
        node = tree
            .children(node)
            .find(|c| tree.local_key(*c) == Some(LocalKey::named(seg)))
            .unwrap_or_else(|| panic!("no child {seg}"));
    }
    node
}

pub fn key(tree: &UiTree, path: &str) -> WidgetKey {
    tree.key(node(tree, path)).expect("live")
}

/// Puts the node at `path` at `rect` (relative to its parent), out of the flow.
pub fn put(tree: &mut UiTree, path: &str, rect: [f32; 4]) {
    let mut style = LayoutStyle::column().sized(Len::Px(rect[2]), Len::Px(rect[3]));
    style.position = Position::Absolute(Edges {
        start: Len::Px(rect[0]),
        end: Len::Auto,
        top: Len::Px(rect[1]),
        bottom: Len::Auto,
    });
    let n = node(tree, path);
    tree.set_layout_style(n, style).expect("a valid style");
}

/// Sizes the node at `path` and keeps it in the flow of a column.
pub fn flow(tree: &mut UiTree, path: &str, w: f32, h: f32) {
    let mut style = LayoutStyle::column().sized(Len::Px(w), Len::Px(h));
    style.shrink = 0.0;
    let n = node(tree, path);
    tree.set_layout_style(n, style).expect("a valid style");
}

/// A tree of the declaration in an 800 by 600 surface; the root fills it.
pub fn scene(decl: &Decl) -> UiTree {
    let mut tree = UiTree::new();
    tree.reconcile(decl).expect("a valid declaration");
    tree.set_layout_surface(LayoutSurface {
        width: 800.0,
        height: 600.0,
        ..LayoutSurface::default()
    })
    .expect("a valid surface");
    let root = tree.root().expect("a root");
    tree.set_layout_style(
        root,
        LayoutStyle::column().sized(Len::Px(800.0), Len::Px(600.0)),
    )
    .expect("a valid style");
    tree
}

pub fn lay(tree: &mut UiTree) {
    tree.layout_pass(&mut NoMeasure).expect("layout");
}

pub fn names(tree: &UiTree, paths: &[&str]) -> Names {
    Names::from_paths(tree, paths)
}

pub fn ptr(kind: PointerKind, x: f32, y: f32, t: u64) -> InputEvent {
    let e = PointerEvent::new(kind, [x, y], t);
    InputEvent::Pointer(match kind {
        PointerKind::Down | PointerKind::Up => e.button(Button::Left),
        _ => e,
    })
}

/// Handles events one after another and returns the log lines.
pub fn feed(
    router: &mut InputRouter,
    tree: &mut UiTree,
    names: &Names,
    events: &[InputEvent],
) -> Vec<String> {
    let mut out = Vec::new();
    for e in events {
        router.handle(tree, e, &mut out);
    }
    out.iter().map(|a: &Action| names.describe(a)).collect()
}

//! Helpers of the layout tests: small trees, a fake text measurer and rectangle checks.

use crate::layout::Avail;
use crate::layout::{Constraint, Direction, LayoutStyle, LayoutSurface, MeasureCall, Rect, Size};
use crate::{Decl, LocalKey, NodeKind, UiNode, UiTree};

/// A container named `name`.
pub fn boxed(name: &str) -> Decl {
    Decl::named(name, NodeKind::Container)
}

/// A label named `name` holding `text`.
pub fn text(name: &str, text: &str) -> Decl {
    Decl::named(name, NodeKind::Label).text(text)
}

/// The node at a path of local key names, starting at the root.
pub fn at(tree: &UiTree, path: &[&str]) -> UiNode {
    let mut node = tree.root().expect("the tree has a root");
    for name in &path[1..] {
        node = tree
            .children(node)
            .find(|c| tree.local_key(*c) == Some(LocalKey::named(name)))
            .unwrap_or_else(|| panic!("no child {name}"));
    }
    node
}

/// Sets the layout style of the node at a path.
pub fn set(tree: &mut UiTree, path: &[&str], style: LayoutStyle) {
    let node = at(tree, path);
    tree.set_layout_style(node, style).expect("a valid style");
}

/// A tree of the declaration in a surface of this size, scale 1, left to right.
pub fn tree_in(decl: &Decl, width: f32, height: f32) -> UiTree {
    let mut tree = UiTree::new();
    tree.reconcile(decl).expect("a valid declaration");
    tree.set_layout_surface(LayoutSurface {
        width,
        height,
        scale: 1.0,
        direction: Direction::Ltr,
        ..LayoutSurface::default()
    })
    .expect("a valid surface");
    tree
}

/// The absolute rectangle of the node at a path.
pub fn abs(tree: &UiTree, path: &[&str]) -> Rect {
    tree.layout_abs_rect(at(tree, path)).expect("live node")
}

/// The rectangle relative to the parent of the node at a path.
pub fn rel(tree: &UiTree, path: &[&str]) -> Rect {
    tree.layout_rect(at(tree, path)).expect("live node")
}

/// The golden tolerance of the design (section 6.1): 0.01 logical pixels.
const TOLERANCE: f32 = 0.01; // fixed: the tolerance of the layout golden tests (ui-runtime 6.1)

/// Checks a rectangle against `[x, y, w, h]`.
#[track_caller]
pub fn assert_rect(actual: Rect, expected: [f32; 4]) {
    let got = [actual.x, actual.y, actual.w, actual.h];
    for (g, e) in got.iter().zip(expected) {
        assert!(
            (g - e).abs() <= TOLERANCE,
            "rectangle {got:?} differs from {expected:?}"
        );
    }
}

/// Eight logical pixels per character, sixteen per line, words break at spaces: a stand-in for
/// the text module. Counts how many times each node was measured.
#[derive(Default)]
pub struct FakeText {
    pub calls: Vec<UiNode>,
}

const CHAR_W: f32 = 8.0; // fixed: the width of one character of the fake measurer
const LINE_H: f32 = 16.0; // fixed: the height of one line of the fake measurer

impl FakeText {
    fn lines(text: &str, width: f32) -> (usize, f32) {
        let mut lines = 1;
        let mut widest = 0.0f32;
        let mut line = 0.0f32;
        for (n, word) in text.split(' ').enumerate() {
            let w = word.chars().count() as f32 * CHAR_W;
            let with_space = if n == 0 { w } else { line + CHAR_W + w };
            if n > 0 && with_space > width {
                lines += 1;
                widest = widest.max(line);
                line = w;
            } else {
                line = with_space;
            }
        }
        (lines, widest.max(line))
    }
}

impl crate::layout::Measure for FakeText {
    fn measure(&mut self, call: &MeasureCall<'_>) -> Size {
        self.calls.push(call.node);
        let Constraint {
            known_w,
            known_h,
            avail_w,
            ..
        } = call.constraint;
        let longest = call
            .text
            .split(' ')
            .map(|w| w.chars().count() as f32 * CHAR_W)
            .fold(0.0, f32::max);
        let one_line = call.text.chars().count() as f32 * CHAR_W;
        let width = known_w.unwrap_or(match avail_w {
            Avail::MinContent => longest,
            Avail::MaxContent => one_line,
            Avail::Definite(w) => one_line.min(w).max(longest),
        });
        let (lines, _) = Self::lines(call.text, width);
        Size {
            w: width,
            h: known_h.unwrap_or(lines as f32 * LINE_H),
        }
    }
}

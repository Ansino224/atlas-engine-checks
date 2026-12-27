//! Stamps: what a canvas node shows that is no node.
//!
//! A mark over a picture that moves in every frame (an icon of a thing in a 3D view) costs a
//! declaration, a style and a layout as a node. A [`Stamp`] is the drawing of such a node alone:
//! the same commands from the same resolved style, at a rectangle its owner computes. It is not
//! in the tree, so it takes no pointer, no focus and no tooltip.

use atlas_ui_style::component::{StateFlags, StyleValues};

use crate::decl::Decl;
use crate::key::LocalKey;
use crate::layout::Rect;
use crate::paint::emit::{emit, NodeIn, NodeOut};
use crate::paint::geom::snap_rect;
use crate::paint::list::{DrawCmd, DrawList};
use crate::paint::pass::PaintHooks;
use crate::style::StyleContext;
use crate::{NodeKind, UiNode};

/// The drawing of a node that is not in the tree, with what is drawn inside it.
#[derive(Clone, Debug, PartialEq)]
pub struct Stamp {
    /// The name it was declared with.
    pub name: LocalKey,
    /// What it is drawn as.
    pub kind: NodeKind,
    /// Its text, or the icon of an image.
    pub text: String,
    /// Its style, resolved.
    pub style: StyleValues,
    /// Where it is on the surface, logical pixels (snapped like the rectangle of a node).
    pub rect: Rect,
    /// What is drawn over it, in order, with its opacity.
    pub inside: Vec<Stamp>,
}

impl Stamp {
    /// The drawing of `decl` at `rect` in the styles of `context`. The children of `decl` are
    /// left out: they have no place yet ([`Stamp::with`]).
    #[must_use]
    pub fn new(decl: &Decl, rect: Rect, context: &StyleContext) -> Self {
        let component = decl
            .component
            .unwrap_or_else(|| decl.kind.default_component());
        let style = context.resolve(component, StateFlags::NONE, decl.variant, decl.overrides);
        Self {
            name: decl.local,
            kind: decl.kind,
            text: decl.text.clone(),
            style,
            rect,
            inside: Vec::new(),
        }
    }

    /// Adds something drawn over it.
    #[must_use]
    pub fn with(mut self, stamp: Stamp) -> Self {
        self.inside.push(stamp);
        self
    }

    /// Adds its commands to `out`, at `scale` physical pixels per logical one: what
    /// [`PaintHooks::custom`] gives for the canvas `node`. `hooks` gives the runs of its text.
    pub fn draw(&self, node: UiNode, scale: f32, hooks: &mut dyn PaintHooks, out: &mut DrawList) {
        let mut own = NodeOut::default();
        let inp = NodeIn {
            node,
            kind: self.kind,
            text: &self.text,
            style: Some(&self.style),
            rect: snap_rect(self.rect, scale),
            clip: None,
            scale,
            clips_children: false,
            see_through: false,
        };
        emit(&inp, hooks, &mut own);
        let base = u32::try_from(out.points.len()).unwrap_or(u32::MAX);
        out.points.extend_from_slice(&own.points);
        let (before, after) = own.cmds.split_at(own.pre);
        out.cmds.extend(before.iter().map(|c| c.moved_points(base)));
        for stamp in &self.inside {
            stamp.draw(node, scale, hooks, out);
        }
        out.cmds.extend_from_slice(after);
    }
}

impl DrawCmd {
    /// The command in a list whose points start `base` later.
    pub(crate) fn moved_points(mut self, base: u32) -> Self {
        if let Self::Polyline { first, .. } = &mut self {
            *first = first.saturating_add(base);
        }
        self
    }
}

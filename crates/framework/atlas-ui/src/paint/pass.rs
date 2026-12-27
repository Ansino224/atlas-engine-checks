//! The paint pass: walks the tree and emits the frame list and the damage.
//!
//! Order. Parents paint before children, siblings in tree order; within a parent the in-flow
//! children come first and the out-of-flow ones (absolute, anchored) after them. **Overlay**
//! nodes (popups and tooltips) are not painted in place: they go after the whole tree, in tree
//! order, outside the clips of their ancestors (their position still follows the scroll of
//! their ancestors). Scroll, list, tree and table nodes clip their children to their box and
//! shift them by their scroll offset.
//!
//! Layers. With a see-through node (a window onto what the host draws below the interface, such
//! as a 3D view) the order from the back is: the host's picture; the interface, with the node's
//! box cleared to transparent where the node paints; the node's children, clipped to its box and
//! blended over the picture; the rest of the tree; the overlays. So a mark of the view never
//! leaves it, and nothing of the view ever covers a popup.
//!
//! Caching. The commands of a node are rebuilt only when it is new, its `PAINT` bit is set,
//! its snapped rectangle, its effective clip or its style version changed. Text and images come
//! from [`PaintHooks`]: a hook whose answer changes must mark `PAINT` on its node. The pass
//! clears `PAINT` on the nodes it visits.
//!
//! Damage. A rebuilt node whose commands or bounds really differ damages its old and new
//! bounds (a canvas: those of each command that differs; its whole old and new subtree when it clips or fades its children, or when the
//! children it kept are painted in another order); a new node damages its bounds as it is
//! emitted and a node that disappeared damages its old bounds, so adding or removing a child
//! never repaints its parent's whole subtree; a new scale or
//! surface size damages everything. Rectangles merge under the rule of [`super::damage`].
//!
//! Scroll. When a node only scrolled, the frame also says which drawn pixels move and what is
//! left to paint after that ([`super::shift`]); the damage is the same either way.

use atlas_ui_style::component::StyleValues;
use atlas_ui_style::Rgba;

use crate::dirty::Dirty;
use crate::layout::{PhysRect, Position, Rect};
use crate::paint::damage::add_damage;
use crate::paint::emit::{emit, NodeIn, NodeOut};
use crate::paint::geom::{intersect, is_empty, snap_len, snap_rect, union_opt};
use crate::paint::list::{DrawCmd, DrawList, Filter, Fit, GlyphRunId, ImageHandle};
use crate::paint::shift::{Marks, NodeCmds, Scrolled, Shift};
use crate::tree::{UiNode, UiTree, NONE};
use crate::NodeKind;

/// Where a shaped run goes inside its node.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextPlacement {
    /// The run.
    pub run: GlyphRunId,
    /// Logical offset of the run origin from the top-left of the node.
    pub offset: [f32; 2],
}

/// An image a node shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageRef {
    /// Which image.
    pub image: ImageHandle,
    /// The part shown (16.16).
    pub uv: [u32; 4],
    /// Tint.
    pub tint: Rgba,
    /// Fit.
    pub fit: Fit,
    /// Sampling.
    pub filter: Filter,
}

/// What the pass asks of the outside world: text runs, images and custom drawing.
pub trait PaintHooks {
    /// The shaped run of a node's text.
    fn glyph_run(
        &mut self,
        _node: UiNode,
        _text: &str,
        _style: &StyleValues,
    ) -> Option<TextPlacement> {
        None
    }
    /// The image of an image node.
    fn image(&mut self, _node: UiNode) -> Option<ImageRef> {
        None
    }
    /// Extra commands of a canvas node, in physical pixels; groups and clips only when the list
    /// is balanced. A change of one of them repaints where it was and is, not the whole canvas.
    fn custom(&mut self, _node: UiNode, _rect: PhysRect, _out: &mut DrawList) {}
}

/// Hooks that give nothing.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoHooks;
impl PaintHooks for NoHooks {}

/// What the walk remembers of one slot.
#[derive(Debug, Default)]
struct Entry {
    occupied: bool,
    generation: u32,
    epoch: u64,
    rect: PhysRect,
    clip: Option<PhysRect>,
    style_version: u64,
    cmds: Vec<DrawCmd>,
    points: Vec<[i32; 2]>,
    pre: usize,
    own: Option<PhysRect>,
    sub: Option<PhysRect>,
    clips: bool,
    kids_sig: u64,
    /// The parent, the place among its children and whether out of flow, as of the last pass
    /// whose parent's children changed (see [`UiTree::reordered`]).
    parent: u32,
    order: u32,
    out_of_flow: bool,
    /// The nearest scrolling node above it, and the offset its children were painted at.
    scroller: u32,
    child_off: [f32; 2],
}

impl Entry {
    fn cmds(&self) -> NodeCmds<'_> {
        NodeCmds {
            cmds: &self.cmds,
            points: &self.points,
            pre: self.pre,
        }
    }

    /// Whether the node wrapped its children in a group or a clip.
    fn grouped(&self) -> bool {
        self.cmds
            .iter()
            .any(|c| matches!(c, DrawCmd::PushOpacity { .. } | DrawCmd::PushClip { .. }))
    }
}

/// The cache of one surface.
#[derive(Debug, Default)]
pub struct PaintState {
    entries: Vec<Entry>,
    epoch: u64,
    primed: bool,
    scale_bits: u32,
    size: PhysRect,
    scratch: NodeOut,
    marks: Marks,
}

impl PaintState {
    /// The commands and points there is room for in every slot (tests watch what nodes that
    /// went leave behind).
    #[cfg(test)]
    pub(crate) fn room(&self) -> usize {
        let room = |e: &Entry| e.cmds.capacity() + e.points.capacity();
        self.entries.iter().map(room).sum()
    }

    /// An empty cache: the next pass paints everything.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

/// Counters of one pass.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PaintPassStats {
    /// Nodes walked.
    pub visited: usize,
    /// Nodes whose commands were rebuilt.
    pub emitted: usize,
}

/// The bounds of the commands that are not the same at the same place of the two lists: every
/// other pixel is drawn by the same commands in the same order. `None` when a group or a clip
/// differs, which reaches further than its own command.
fn differing(old: NodeCmds<'_>, new: NodeCmds<'_>) -> Option<Vec<PhysRect>> {
    let line = |n: &NodeCmds<'_>, first: u32, len: u32| {
        let (from, len) = (first as usize, len as usize);
        n.points
            .get(from..from.checked_add(len)?)
            .map(<[_]>::to_vec)
    };
    let mut out = Vec::new();
    for k in 0..old.cmds.len().max(new.cmds.len()) {
        let pair = (old.cmds.get(k), new.cmds.get(k));
        if let (Some(a), Some(b)) = pair {
            let same = match (a, b) {
                (DrawCmd::Polyline { first, len, .. }, DrawCmd::Polyline { first: to, .. }) => {
                    let mut there = *a;
                    if let DrawCmd::Polyline { first, .. } = &mut there {
                        *first = *to;
                    }
                    there == *b && line(&old, *first, *len) == line(&new, *to, *len)
                }
                _ => a == b,
            };
            if same {
                continue;
            }
        }
        for (cmd, list) in [(pair.0, &old), (pair.1, &new)] {
            if let Some(cmd) = cmd {
                if !cmd.draws() {
                    return None;
                }
                out.extend(cmd.bounds(list.points));
            }
        }
    }
    Some(out)
}

/// The result of a pass.
#[derive(Clone, Debug, Default)]
pub struct PaintFrame {
    /// The whole frame.
    pub list: DrawList,
    /// What changed since the previous pass, merged.
    pub damage: Vec<PhysRect>,
    /// Pixels of the last frame to move before painting: a scroll. A painter that keeps no
    /// pixels of the last frame paints `damage` and reads neither this nor `repaint`.
    pub shift: Option<Shift>,
    /// What to paint after `shift`: the same as `damage` when there is none.
    pub repaint: Vec<PhysRect>,
    /// Counters.
    pub stats: PaintPassStats,
}

/// How much of the surface a rebuilt node damages.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Nothing,
    Own,
    Subtree,
}

/// What a node inherits from its parent.
#[derive(Clone, Copy)]
struct Above {
    off: [f32; 2],
    clip: Option<PhysRect>,
    /// The nearest scrolling node.
    scroller: u32,
    /// Under the node that scrolled in this frame.
    moved: bool,
}

impl Above {
    /// Above a node painted on its own: the root or an overlay.
    fn top(off: [f32; 2]) -> Self {
        Self {
            off,
            clip: None,
            scroller: NONE,
            moved: false,
        }
    }
}

/// What the exit of a node needs.
#[derive(Clone, Copy)]
struct Change {
    mode: Mode,
    /// Under the scrolled node: what of it is not simply its old pixels moved.
    moved: Option<Mode>,
    /// The scrolling node it was painted under in the last frame.
    old_scroller: u32,
    old_own: Option<PhysRect>,
    old_sub: Option<PhysRect>,
}

enum Item {
    Enter {
        slot: u32,
        above: Above,
        overlay_root: bool,
    },
    Exit {
        slot: u32,
        change: Change,
    },
}

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325; // fixed: the FNV-1a offset basis
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3; // fixed: the FNV-1a prime

fn scrolls(kind: NodeKind) -> bool {
    matches!(
        kind,
        NodeKind::Scroll | NodeKind::List | NodeKind::Tree | NodeKind::Table
    )
}

fn overlay(kind: NodeKind) -> bool {
    matches!(kind, NodeKind::Popup | NodeKind::Tooltip)
}

/// The pass-wide values the walk shares.
struct Walk<'a> {
    state: &'a mut PaintState,
    out: &'a mut PaintFrame,
    full: bool,
    size: PhysRect,
    scale: f32,
    acc: Vec<Option<PhysRect>>,
    overlays: Vec<(u32, [f32; 2])>,
    scrolled: Option<Scrolled>,
}

impl Walk<'_> {
    fn damage(&mut self, r: Option<PhysRect>) {
        if self.full {
            return;
        }
        if let Some(r) = r.and_then(|r| intersect(r, self.size)) {
            add_damage(&mut self.out.damage, r);
        }
    }

    /// Appends the commands of node `i` that come before its children.
    fn open(&mut self, i: usize) {
        let (e, list) = (&self.state.entries[i], &mut self.out.list);
        let base = u32::try_from(list.points.len()).unwrap_or(u32::MAX);
        list.points.extend_from_slice(&e.points);
        let before = e.cmds[..e.pre].iter();
        list.cmds.extend(before.map(|c| c.moved_points(base)));
        self.acc.push(None);
    }

    /// Marks what a changed or gone node covered: under the scrolled node, where those pixels
    /// would go; anywhere else, where they are.
    fn mark_old(&mut self, r: Option<PhysRect>, scroller: u32) {
        match &self.scrolled {
            Some(s) if s.slot == scroller => {
                let to = r.map(|r| s.goes_to(r));
                self.state.marks.content.extend(to);
            }
            _ => self.state.marks.fixed.extend(r),
        }
    }
}

impl UiTree {
    /// Builds the frame list and the damage since the previous pass with this `state`.
    pub fn paint_pass(
        &mut self,
        state: &mut PaintState,
        hooks: &mut dyn PaintHooks,
        out: &mut PaintFrame,
    ) {
        out.list.clear();
        out.damage.clear();
        out.stats = PaintPassStats::default();
        let surface = self.lay.surface;
        let scale = surface.scale;
        let size = PhysRect {
            x: 0,
            y: 0,
            w: snap_len(surface.width, scale),
            h: snap_len(surface.height, scale),
        };
        let full = !state.primed || state.scale_bits != scale.to_bits() || state.size != size;
        if full {
            state.entries.clear();
            state.primed = true;
            state.scale_bits = scale.to_bits();
            state.size = size;
        }
        state.epoch += 1;
        state.marks.clear();
        if state.entries.len() < self.generation.len() {
            state
                .entries
                .resize_with(self.generation.len(), Entry::default);
        }
        let mut walk = Walk {
            state,
            out,
            full,
            size,
            scale,
            acc: Vec::new(),
            overlays: Vec::new(),
            scrolled: None,
        };
        if self.root != NONE {
            self.walk_from(&mut walk, hooks, self.root, [0.0; 2], false);
            let mut next = 0;
            while next < walk.overlays.len() {
                let (slot, off) = walk.overlays[next];
                next += 1;
                self.walk_from(&mut walk, hooks, slot, off, true);
            }
        }
        let epoch = walk.state.epoch;
        for i in 0..walk.state.entries.len() {
            let e = &mut walk.state.entries[i];
            if e.occupied && e.epoch != epoch {
                e.occupied = false;
                (e.cmds, e.points) = (Vec::new(), Vec::new());
                let (old, scroller) = (e.sub, e.scroller);
                walk.damage(old);
                walk.mark_old(old, scroller);
            }
        }
        if full && !is_empty(size) {
            walk.out.damage.push(size);
        }
        let scrolled = walk.scrolled.take();
        let (state, out) = (walk.state, walk.out);
        let plan = scrolled.and_then(|s| s.plan(&out.list, &state.marks, size, &out.damage));
        out.shift = plan.as_ref().map(|(shift, _)| *shift);
        match plan {
            Some((_, paint)) => out.repaint = paint,
            None => out.repaint.clone_from(&out.damage),
        }
    }

    fn walk_from(
        &mut self,
        w: &mut Walk<'_>,
        hooks: &mut dyn PaintHooks,
        root: u32,
        off: [f32; 2],
        overlay_root: bool,
    ) {
        let mut stack = vec![Item::Enter {
            slot: root,
            above: Above::top(off),
            overlay_root,
        }];
        let mut flow: Vec<u32> = Vec::new();
        let mut absolute: Vec<u32> = Vec::new();
        while let Some(item) = stack.pop() {
            match item {
                Item::Exit { slot, change } => Self::exit(w, slot, change),
                Item::Enter {
                    slot,
                    above,
                    overlay_root,
                } => {
                    let i = slot as usize;
                    if !self.visible[i] {
                        continue;
                    }
                    if overlay(self.kind[i]) && !overlay_root {
                        w.overlays.push((slot, above.off));
                        continue;
                    }
                    let (change, below) = self.enter(w, hooks, i, above);
                    stack.push(Item::Exit { slot, change });
                    flow.clear();
                    absolute.clear();
                    let mut c = self.first_child[i];
                    while c != NONE {
                        if matches!(self.lay.style[c as usize].position, Position::Flow) {
                            flow.push(c);
                        } else {
                            absolute.push(c);
                        }
                        c = self.next[c as usize];
                    }
                    for c in absolute.iter().rev().chain(flow.iter().rev()) {
                        stack.push(Item::Enter {
                            slot: *c,
                            above: below,
                            overlay_root: false,
                        });
                    }
                }
            }
        }
    }

    /// Decides whether node `i` is rebuilt, appends its first commands to the frame and
    /// returns what its exit needs and what its children inherit.
    fn enter(
        &mut self,
        w: &mut Walk<'_>,
        hooks: &mut dyn PaintHooks,
        i: usize,
        above: Above,
    ) -> (Change, Above) {
        let Above { off, clip, .. } = above;
        w.out.stats.visited += 1;
        let abs = self.lay.abs[i];
        let rect = snap_rect(
            Rect {
                x: abs.x - off[0],
                y: abs.y - off[1],
                w: abs.w,
                h: abs.h,
            },
            w.scale,
        );
        let bits = self.dirty[i];
        let sig = self.children_signature(i);
        let e = &w.state.entries[i];
        let had = e.occupied && e.generation == self.generation[i];
        let fresh = had
            && e.rect == rect
            && e.clip == clip
            && e.style_version == self.style_version[i]
            && !bits.contains(Dirty::PAINT);
        // What a slot held whose node went in an earlier pass was damaged in that pass.
        let (old_own, old_sub) = if e.occupied {
            (e.own, e.sub)
        } else {
            (None, None)
        };
        let still = had && e.rect == rect && e.clip == clip;
        let (old_off, old_scroller) = (e.child_off, e.scroller);
        // Children added or removed damage their own bounds (a new node is emitted, a gone one
        // damages where it was); only kept children painted in another order repaint the subtree.
        let kids_changed = !had || e.kids_sig != sig;
        let structure = had && kids_changed && self.reordered(&w.state.entries, i);
        let mut mode = Mode::Nothing;
        // A node of the content that stayed where it was did not move with it.
        let scrolled = w.scrolled.as_ref().filter(|_| above.moved && fresh);
        let mut moved = scrolled.map(|s| match (s.follows(e.cmds(), e.cmds()), e.grouped()) {
            (true, _) => Mode::Nothing,
            (false, true) => Mode::Subtree,
            (false, false) => Mode::Own,
        });
        if !fresh {
            (mode, moved) = self.rebuild(w, hooks, i, rect, above, had);
        }
        if structure {
            mode = Mode::Subtree;
            moved = moved.map(|_| Mode::Subtree);
        }
        self.dirty[i] = self.dirty[i].without(Dirty::PAINT);
        if kids_changed {
            self.record_order(&mut w.state.entries, i);
        }
        let e = &mut w.state.entries[i];
        e.epoch = w.state.epoch;
        e.kids_sig = sig;
        e.scroller = above.scroller;
        w.open(i);
        let below = self.below(
            w,
            i,
            above,
            (still && mode == Mode::Nothing).then_some(old_off),
        );
        let change = Change {
            mode,
            moved,
            old_scroller,
            old_own,
            old_sub,
        };
        (change, below)
    }

    /// Whether node `i` clips its children: a see-through node keeps its marks inside the
    /// picture it shows; a stack of the dock keeps its panels inside its corners (a rounded
    /// card).
    fn clips_children(&self, i: usize) -> bool {
        let kind = self.kind[i];
        scrolls(kind) || self.see_through[i] || kind == NodeKind::TabGroup
    }

    /// Builds the commands of node `i` again and says what that damages: in the frame and, for
    /// a node under the scrolled one, against its old pixels moved. `had`: the entry is of this
    /// node.
    fn rebuild(
        &self,
        w: &mut Walk<'_>,
        hooks: &mut dyn PaintHooks,
        i: usize,
        rect: PhysRect,
        above: Above,
        had: bool,
    ) -> (Mode, Option<Mode>) {
        w.out.stats.emitted += 1;
        let clips_children = self.clips_children(i);
        let inp = NodeIn {
            node: self.handle(i as u32),
            kind: self.kind[i],
            text: &self.text[i],
            style: self.style[i].as_ref(),
            rect,
            clip: above.clip,
            scale: w.scale,
            clips_children,
            see_through: self.see_through[i],
        };
        emit(&inp, hooks, &mut w.state.scratch);
        let sc = &w.state.scratch;
        let e = &mut w.state.entries[i];
        let changed = if sc.group || (had && e.grouped()) {
            Mode::Subtree
        } else {
            Mode::Own
        };
        let moved = w.scrolled.as_ref().filter(|_| above.moved).map(|s| {
            if had && s.follows(e.cmds(), sc.cmds()) {
                Mode::Nothing
            } else {
                changed
            }
        });
        let same = had && e.cmds == sc.cmds && e.points == sc.points && e.own == sc.own;
        // The marks of a canvas lie apart: what is between them stays.
        let canvas = matches!(self.kind[i], NodeKind::Canvas | NodeKind::GraphCanvas);
        let still = had && canvas && moved.is_none() && e.rect == rect && e.clip == above.clip;
        let spots = (still && !same)
            .then(|| differing(e.cmds(), sc.cmds()))
            .flatten();
        e.occupied = true;
        e.generation = self.generation[i];
        e.rect = rect;
        e.clip = above.clip;
        e.style_version = self.style_version[i];
        e.pre = sc.pre;
        e.own = sc.own;
        e.clips = clips_children;
        if same {
            return (Mode::Nothing, moved);
        }
        if !had {
            // The room is the new node's, not that of the largest one the slot ever held.
            (e.cmds, e.points) = (Vec::new(), Vec::new());
        }
        e.cmds.clear();
        e.cmds.extend_from_slice(&sc.cmds);
        e.points.clear();
        e.points.extend_from_slice(&sc.points);
        let Some(spots) = spots else {
            return (changed, moved);
        };
        for spot in spots {
            let seen = above.clip.map_or(Some(spot), |c| intersect(spot, c));
            w.damage(seen);
            w.state.marks.fixed.extend(seen);
        }
        (Mode::Nothing, moved)
    }

    /// What the children of node `i` inherit. `steady`: the node itself is painted as in the
    /// last frame, its children then at this offset, so it may be the one that scrolled.
    fn below(&self, w: &mut Walk<'_>, i: usize, above: Above, steady: Option<[f32; 2]>) -> Above {
        let mut below = above;
        let e = &mut w.state.entries[i];
        if e.clips {
            if let Some(s) = self.scroll_offset(self.handle(i as u32)) {
                below.off = [above.off[0] + s[0], above.off[1] + s[1]];
            }
            let rect = e.rect;
            let clip = above.clip;
            below.clip = Some(clip.map_or(rect, |c| intersect(c, rect).unwrap_or_default()));
        }
        e.child_off = below.off;
        if scrolls(self.kind[i]) {
            below.scroller = i as u32;
            // One scrolled node a frame; a second one is painted as any other change.
            if let (Some(old), None) = (steady, &w.scrolled) {
                let by = [0, 1].map(|k| snap_len(old[k] - below.off[k], w.scale));
                let first = w.out.list.cmds.len();
                w.scrolled = below
                    .clip
                    .and_then(|c| intersect(c, w.size))
                    .and_then(|view| Scrolled::new(i as u32, by, view, first));
                below.moved = w.scrolled.is_some();
            }
        }
        below
    }

    /// A hash of the children (slot, generation and whether in flow, in order): a change means the children
    /// were added, removed or reordered, whatever the dirty bits say.
    fn children_signature(&self, i: usize) -> u64 {
        let mut sig = FNV_OFFSET;
        let mut c = self.first_child[i];
        while c != NONE {
            let word = (u64::from(c) << 32) | u64::from(self.generation[c as usize]);
            let out_of_flow = !matches!(self.lay.style[c as usize].position, Position::Flow);
            sig = (sig ^ word ^ (u64::from(out_of_flow) << 63)).wrapping_mul(FNV_PRIME);
            c = self.next[c as usize];
        }
        sig
    }

    /// Whether the children of `i` that were already its children on the last pass are painted
    /// in another order now: moved among themselves, into or out of the flow (out-of-flow
    /// children paint after the flow), or come from another parent.
    fn reordered(&self, entries: &[Entry], i: usize) -> bool {
        let mut last: Option<u32> = None;
        let mut c = self.first_child[i];
        while c != NONE {
            let k = c as usize;
            let kept = entries
                .get(k)
                .filter(|e| e.occupied && e.generation == self.generation[k]);
            if let Some(e) = kept {
                let out_of_flow = !matches!(self.lay.style[k].position, Position::Flow);
                let after = last.is_none_or(|l| e.order > l);
                if e.parent != i as u32 || e.out_of_flow != out_of_flow || !after {
                    return true;
                }
                last = Some(e.order);
            }
            c = self.next[k];
        }
        false
    }

    /// Remembers the place of each child of `i` for [`Self::reordered`].
    fn record_order(&self, entries: &mut [Entry], i: usize) {
        let mut order = 0u32;
        let mut c = self.first_child[i];
        while c != NONE {
            let k = c as usize;
            if let Some(e) = entries.get_mut(k) {
                e.parent = i as u32;
                e.order = order;
                e.out_of_flow = !matches!(self.lay.style[k].position, Position::Flow);
            }
            order = order.saturating_add(1);
            c = self.next[k];
        }
    }

    fn exit(w: &mut Walk<'_>, slot: u32, change: Change) {
        let i = slot as usize;
        if let Some(s) = w.scrolled.as_mut().filter(|s| s.slot == slot) {
            s.cmds.end = w.out.list.cmds.len();
        }
        let kids = w.acc.pop().flatten();
        let e = &mut w.state.entries[i];
        let kids = if e.clips {
            kids.and_then(|k| intersect(k, e.rect))
        } else {
            kids
        };
        let sub = union_opt(e.own, kids);
        e.sub = sub;
        let new_own = e.own;
        w.out.list.cmds.extend_from_slice(&e.cmds[e.pre..]);
        if let Some(top) = w.acc.last_mut() {
            *top = union_opt(*top, sub);
        }
        let bounds = |mode| match mode {
            Mode::Nothing => (None, None),
            Mode::Own => (change.old_own, new_own),
            Mode::Subtree => (change.old_sub, sub),
        };
        let (old, new) = bounds(change.mode);
        w.damage(old);
        w.damage(new);
        if let Some(moved) = change.moved {
            let (old, new) = bounds(moved);
            w.mark_old(old, change.old_scroller);
            w.state.marks.content.extend(new);
        } else {
            w.state.marks.fixed.extend(old.into_iter().chain(new));
        }
    }
}

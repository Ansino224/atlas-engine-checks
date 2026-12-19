//! The scroll shift: a scrolled list moves the pixels it has and paints the strip that came in.
//!
//! The pass looks for one scrolled node a frame (`Scrolled`): same place, same commands, a new
//! offset. Every command then belongs to its **content** (between its clip and the end of it)
//! or is **fixed** (what is behind it and what is over it). A pixel depends only on the
//! commands that cover it and on where it lies in them, so the pixel `q` of the new frame
//! equals the pixel `q - by` of the last one when
//! - the content commands over the two are the same ones, moved (`Scrolled::follows`), and
//! - every fixed command over them paints both alike: it fills the whole view with one colour,
//!   or draws nothing there (the inside of a border).
//!
//! Whatever breaks one of the two is painted again: a content node that changed, where it is
//! and where its old pixels would have gone; a fixed mark over the list (a scroll bar) and a
//! fixed change, at the same two places; the strip that came in. When that is most of the
//! damage, nothing moves and the frame is painted as any other.

use std::ops::Range;

use crate::layout::PhysRect;
use crate::paint::damage::add_apart;
use crate::paint::geom::{area, clamp_radii, intersect, is_empty};
use crate::paint::list::{DrawCmd, DrawList, Fill, Radii};

/// A shift runs when it leaves at most this part (of 4) of the damage to paint.
const WORTH_IN_FOUR: i64 = 3; // fixed: moving a pixel costs a small part of painting it

/// The edge of the list, or of what holds it, narrows what moves when it leaves at least this
/// part (of 4) of it.
const NARROW_IN_FOUR: i64 = 3; // fixed: with less than that left the shift does not pay anyway

/// Drawn pixels that move: the pixels of `to` are those that were `by` away in the last frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shift {
    /// Where they go.
    pub to: PhysRect,
    /// How far they move, in physical pixels (right and down).
    pub by: [i32; 2],
}

/// What changed in a pass, apart: the fixed nodes, and the content of the scrolled node (where
/// it is now and where its old pixels would have gone).
#[derive(Debug, Default)]
pub(crate) struct Marks {
    pub fixed: Vec<PhysRect>,
    pub content: Vec<PhysRect>,
}

impl Marks {
    pub(crate) fn clear(&mut self) {
        self.fixed.clear();
        self.content.clear();
    }
}

/// The commands of a node, its points and how many commands come before its children.
#[derive(Clone, Copy)]
pub(crate) struct NodeCmds<'a> {
    pub cmds: &'a [DrawCmd],
    pub points: &'a [[i32; 2]],
    pub pre: usize,
}

/// The node that scrolled in this frame.
#[derive(Debug)]
pub(crate) struct Scrolled {
    /// Its slot.
    pub slot: u32,
    /// How far its content moved.
    by: [i32; 2],
    /// Where its content shows.
    view: PhysRect,
    /// The pixels of `view` whose source is in `view` too.
    reach: PhysRect,
    /// The commands of its content in the frame list.
    pub cmds: Range<usize>,
}

/// A rectangle moved by `by`.
pub(crate) fn moved(r: PhysRect, by: [i32; 2]) -> PhysRect {
    PhysRect {
        x: r.x.saturating_add(by[0]),
        y: r.y.saturating_add(by[1]),
        ..r
    }
}

fn moved_point(p: [i32; 2], by: [i32; 2]) -> [i32; 2] {
    [p[0].saturating_add(by[0]), p[1].saturating_add(by[1])]
}

/// A command moved by `by` (a polyline keeps its points: they are compared apart).
fn moved_cmd(cmd: &DrawCmd, by: [i32; 2]) -> DrawCmd {
    let mut cmd = *cmd;
    match &mut cmd {
        DrawCmd::Rect { rect, .. }
        | DrawCmd::Border { rect, .. }
        | DrawCmd::Shadow { rect, .. }
        | DrawCmd::Image { rect, .. }
        | DrawCmd::Clear { rect }
        | DrawCmd::PushClip { rect, .. } => *rect = moved(*rect, by),
        DrawCmd::GlyphRun { origin, clip, .. } => {
            *origin = moved_point(*origin, by);
            *clip = moved(*clip, by);
        }
        DrawCmd::Line { a, b, .. } => {
            *a = moved_point(*a, by);
            *b = moved_point(*b, by);
        }
        DrawCmd::Polyline { .. }
        | DrawCmd::PopClip
        | DrawCmd::PushOpacity { .. }
        | DrawCmd::PopOpacity => {}
    }
    cmd
}

/// Whether the command `new` is `old` moved by `by`, the points of a polyline included.
fn same_moved(
    (old, old_points): (&DrawCmd, &[[i32; 2]]),
    (new, new_points): (&DrawCmd, &[[i32; 2]]),
    by: [i32; 2],
) -> bool {
    if moved_cmd(old, by) != *new {
        return false;
    }
    let DrawCmd::Polyline { first, len, .. } = *new else {
        return true;
    };
    let line = first as usize..(first as usize).saturating_add(len as usize);
    match (old_points.get(line.clone()), new_points.get(line)) {
        (Some(a), Some(b)) => a.iter().zip(b).all(|(a, b)| moved_point(*a, by) == *b),
        _ => false,
    }
}

/// Whether the command draws nothing in `within`.
fn misses(cmd: &DrawCmd, points: &[[i32; 2]], within: PhysRect) -> bool {
    cmd.draws()
        && cmd
            .bounds(points)
            .and_then(|b| intersect(b, within))
            .is_none()
}

impl Scrolled {
    /// The node `slot`, whose content shows in `view`, moved by `by` and starts at the command
    /// `first` of the frame list; `None` when no pixel of it stays in view.
    pub(crate) fn new(slot: u32, by: [i32; 2], view: PhysRect, first: usize) -> Option<Self> {
        if by == [0, 0] {
            return None;
        }
        Some(Self {
            slot,
            by,
            view,
            reach: intersect(view, moved(view, by))?,
            cmds: first..first,
        })
    }

    /// Where the pixels of `r` (of the last frame) go.
    pub(crate) fn goes_to(&self, r: PhysRect) -> PhysRect {
        moved(r, self.by)
    }

    /// Whether the new commands of a content node are its old ones moved with the content. A
    /// command culled in one of the two frames counts only when it draws on pixels that move.
    pub(crate) fn follows(&self, old: NodeCmds<'_>, new: NodeCmds<'_>) -> bool {
        let source = moved(self.reach, self.by.map(|v| -v));
        let part = |a: &[DrawCmd], b: &[DrawCmd]| {
            let (mut i, mut j) = (0, 0);
            loop {
                match (a.get(i), b.get(j)) {
                    (None, None) => return true,
                    (Some(o), Some(n)) if same_moved((o, old.points), (n, new.points), self.by) => {
                        i += 1;
                        j += 1;
                    }
                    (_, Some(n)) if misses(n, new.points, self.reach) => j += 1,
                    (Some(o), _) if misses(o, old.points, source) => i += 1,
                    _ => return false,
                }
            }
        };
        part(&old.cmds[..old.pre], &new.cmds[..new.pre])
            && part(&old.cmds[old.pre..], &new.cmds[new.pre..])
    }

    /// The shift of this frame and what to paint after it, or `None` when painting `damage` is
    /// as good.
    pub(crate) fn plan(
        &self,
        list: &DrawList,
        marks: &Marks,
        size: PhysRect,
        damage: &[PhysRect],
    ) -> Option<(Shift, Vec<PhysRect>)> {
        let (fixed, clip) = self.fixed(list, size);
        let mut view = intersect(self.view, clip)?;
        for f in fixed.iter().filter(|f| f.narrows) {
            let even = f.even.and_then(|e| intersect(e, view));
            if let Some(even) = even.filter(|e| area(*e) * 4 >= area(view) * NARROW_IN_FOUR) {
                view = even;
            }
        }
        let to = intersect(view, self.goes_to(view))?;
        let uneven = fixed
            .iter()
            .filter(|f| f.even.is_none_or(|e| intersect(e, view) != Some(view)))
            .map(|f| f.seen);
        let mut paint = Vec::new();
        let mut add = |r: Option<PhysRect>| {
            if let Some(r) = r {
                add_apart(&mut paint, r);
            }
        };
        for r in marks.fixed.iter().copied().chain(uneven) {
            add(intersect(r, to));
            add(intersect(r, view).and_then(|r| intersect(self.goes_to(r), to)));
        }
        for r in &marks.fixed {
            add(intersect(*r, size));
        }
        for r in &marks.content {
            add(intersect(*r, to));
        }
        for r in around(self.view, to) {
            add(Some(r));
        }
        let sum = |rects: &[PhysRect]| rects.iter().map(|r| area(*r)).sum::<i64>();
        (sum(&paint) * 4 <= sum(damage) * WORTH_IN_FOUR)
            .then_some((Shift { to, by: self.by }, paint))
    }

    /// The fixed commands that draw in the view, and where the clips around the content let it
    /// through whole.
    fn fixed(&self, list: &DrawList, size: PhysRect) -> (Vec<Fixed>, PhysRect) {
        // A rounded edge is whole between its corners: the rows between them for a scroll up
        // or down, the columns for one sideways.
        let wide = self.by[1] == 0;
        let mut out = Vec::new();
        // The clip stack: what each level lets through, and where it lets it through whole.
        let mut stack: Vec<(PhysRect, PhysRect)> = Vec::new();
        let mut open = size;
        for (i, cmd) in list.cmds.iter().enumerate() {
            let (clip, whole) = stack.last().copied().unwrap_or((size, size));
            if i == self.cmds.start {
                open = whole;
            }
            if self.cmds.contains(&i) {
                continue;
            }
            match cmd {
                DrawCmd::PushClip { rect, radii } => stack.push((
                    intersect(clip, *rect).unwrap_or_default(),
                    intersect(whole, core(*rect, *radii, wide)).unwrap_or_default(),
                )),
                DrawCmd::PopClip => {
                    stack.pop();
                }
                _ => {
                    let seen = cmd
                        .bounds(&list.points)
                        .and_then(|b| intersect(b, clip))
                        .and_then(|b| intersect(b, self.view));
                    if let Some(seen) = seen {
                        out.push(Fixed {
                            seen,
                            even: even(cmd, wide).and_then(|e| intersect(e, whole)),
                            narrows: i < self.cmds.start,
                        });
                    }
                }
            }
        }
        (out, open)
    }
}

/// A fixed command that draws in the view.
struct Fixed {
    /// Where.
    seen: PhysRect,
    /// Where it paints every pixel alike, or none.
    even: Option<PhysRect>,
    /// It is behind the content: the edge of the list or of what holds it, so what moves may
    /// narrow to `even`.
    narrows: bool,
}

/// A rectangle without its sides (left, top, right, bottom).
fn inset(r: PhysRect, [left, top, right, bottom]: [i32; 4]) -> PhysRect {
    PhysRect {
        x: r.x + left,
        y: r.y + top,
        w: r.w - left - right,
        h: r.h - top - bottom,
    }
}

/// The largest corner of a rounded rectangle.
fn corner(rect: PhysRect, radii: Radii) -> i32 {
    clamp_radii(radii, rect)
        .into_iter()
        .max()
        .map_or(0, i32::from)
}

/// The rows (or, `wide`, the columns) of a rounded rectangle that no corner touches.
fn core(rect: PhysRect, radii: Radii, wide: bool) -> PhysRect {
    let r = corner(rect, radii);
    inset(rect, if wide { [r, 0, r, 0] } else { [0, r, 0, r] })
}

/// Where a command paints every pixel alike or paints none.
fn even(cmd: &DrawCmd, wide: bool) -> Option<PhysRect> {
    let even = match cmd {
        // A shadow is never drawn under what casts it.
        DrawCmd::Rect {
            rect,
            radii,
            fill: Fill::Solid(_),
        }
        | DrawCmd::Shadow { rect, radii, .. } => core(*rect, *radii, wide),
        DrawCmd::Border {
            rect,
            widths,
            radii,
            ..
        } => {
            let r = corner(*rect, *radii);
            let [left, top, right, bottom] = widths.map(i32::from);
            let sides = if wide {
                [left.max(r), top, right.max(r), bottom]
            } else {
                [left, top.max(r), right, bottom.max(r)]
            };
            inset(*rect, sides)
        }
        DrawCmd::Clear { rect } => *rect,
        _ => return None,
    };
    (!is_empty(even)).then_some(even)
}

/// The pixels of `outer` around `inner`, which lies in it: at most four rectangles.
fn around(outer: PhysRect, inner: PhysRect) -> impl Iterator<Item = PhysRect> {
    let (below, after) = (inner.y + inner.h, inner.x + inner.w);
    [
        PhysRect {
            h: inner.y - outer.y,
            ..outer
        },
        PhysRect {
            y: below,
            h: outer.y + outer.h - below,
            ..outer
        },
        PhysRect {
            x: outer.x,
            w: inner.x - outer.x,
            ..inner
        },
        PhysRect {
            x: after,
            w: outer.x + outer.w - after,
            ..inner
        },
    ]
    .into_iter()
    .filter(|r| !is_empty(*r))
}

#[cfg(test)]
mod tests {
    use atlas_ui_style::Rgba;

    use super::*;

    const VIEW: PhysRect = r(0, 0, 100, 100); // fixed: the view of every case
    const UP: [i32; 2] = [0, -10]; // fixed: a scroll down, the content goes up
    const INK: Rgba = Rgba::rgb(10, 20, 30); // fixed: any colour

    const fn r(x: i32, y: i32, w: i32, h: i32) -> PhysRect {
        PhysRect { x, y, w, h }
    }

    fn solid(rect: PhysRect, radius: u16) -> DrawCmd {
        DrawCmd::Rect {
            rect,
            radii: [radius; 4],
            fill: Fill::Solid(INK),
        }
    }

    fn node(cmds: &[DrawCmd]) -> NodeCmds<'_> {
        NodeCmds {
            cmds,
            points: &[],
            pre: cmds.len(),
        }
    }

    fn scrolled(by: [i32; 2], cmds: Range<usize>) -> Option<Scrolled> {
        Scrolled::new(1, by, VIEW, 0).map(|s| Scrolled { cmds, ..s })
    }

    /// The shift of a frame of `behind`, one row of content and `over`, all the view damaged.
    fn plan(
        by: [i32; 2],
        behind: &[DrawCmd],
        over: &[DrawCmd],
    ) -> Option<(Shift, Vec<PhysRect>)> {
        let mut list = DrawList::new();
        list.cmds.extend_from_slice(behind);
        list.push(solid(r(0, 40, 100, 20), 0));
        list.cmds.extend_from_slice(over);
        let at = behind.len();
        scrolled(by, at..at + 1)?.plan(&list, &Marks::default(), r(0, 0, 200, 200), &[VIEW])
    }

    fn target(plan: Option<(Shift, Vec<PhysRect>)>) -> Option<PhysRect> {
        plan.map(|(shift, _)| shift.to)
    }

    #[test]
    fn a_polyline_follows_only_when_every_point_moved() {
        let line = DrawCmd::Polyline {
            first: 0,
            len: 2,
            width: 1,
            color: INK,
            centred: false,
        };
        let old = [[0, 20], [10, 25]];
        let same = |new: &[[i32; 2]]| same_moved((&line, &old), (&line, new), UP);
        assert!(same(&[[0, 10], [10, 15]]));
        assert!(!same(&[[0, 10], [10, 16]]));
        assert!(!same(&old));
        assert!(!same(&[[0, 10]]));
    }

    #[test]
    fn a_command_culled_in_one_frame_counts_only_on_pixels_that_move() {
        let s = scrolled(UP, 0..1).expect("the view keeps pixels");
        let follows = |old: &[DrawCmd], new: &[DrawCmd]| s.follows(node(old), node(new));
        let row = solid(r(0, 50, 10, 8), 0);
        let row_up = solid(r(0, 40, 10, 8), 0);
        assert!(follows(&[row], &[row_up]));
        assert!(!follows(&[row], &[row]));
        // Only in the strip that came in, and only in the one that went out.
        assert!(follows(&[row], &[row_up, solid(r(0, 92, 10, 8), 0)]));
        assert!(follows(&[solid(r(0, 0, 10, 8), 0), row], &[row_up]));
        // One pixel row of it moves.
        assert!(!follows(&[row], &[row_up, solid(r(0, 89, 10, 8), 0)]));
        assert!(!follows(&[solid(r(0, 3, 10, 8), 0), row], &[row_up]));
    }

    #[test]
    fn rounded_corners_behind_the_list_narrow_it_while_most_of_it_is_left() {
        let (shift, paint) = plan(UP, &[solid(VIEW, 10)], &[]).expect("a shift");
        assert_eq!(shift.to, r(0, 10, 100, 70));
        assert_eq!(shift.by, UP);
        assert_eq!(paint, [r(0, 0, 100, 10), r(0, 80, 100, 20)]);
        assert_eq!(plan(UP, &[solid(VIEW, 20)], &[]), None);
        // Sideways the columns between the corners move.
        let side = plan([-10, 0], &[solid(VIEW, 10)], &[]);
        assert_eq!(target(side), Some(r(10, 0, 70, 100)));
    }

    #[test]
    fn only_the_clips_open_around_the_content_narrow_it() {
        let clip = |rect, radius| DrawCmd::PushClip {
            rect,
            radii: [radius; 4],
        };
        let far = solid(r(150, 150, 10, 10), 0);
        let inside = plan(UP, &[clip(VIEW, 10)], &[DrawCmd::PopClip, far]);
        assert_eq!(target(inside), Some(r(0, 10, 100, 70)));
        let closed = plan(UP, &[clip(r(0, 0, 100, 20), 0), DrawCmd::PopClip], &[]);
        assert_eq!(target(closed), Some(r(0, 0, 100, 90)));
    }

    #[test]
    fn a_cleared_box_behind_the_list_moves_with_it() {
        let clear = plan(UP, &[DrawCmd::Clear { rect: VIEW }], &[]);
        assert_eq!(target(clear), Some(r(0, 0, 100, 90)));
    }
}

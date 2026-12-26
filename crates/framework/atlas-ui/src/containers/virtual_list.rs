//! Virtualised lists (design 6.4). The data stays with the host behind [`ListSource`]; the list
//! keeps only the row extents (a Fenwick tree in 1/64 pixel, or one number for rows of the same
//! height) and answers which rows to declare for a scroll offset. Rows are declared as children
//! of the list node between spacer nodes that stand for the rows left out, so the content has
//! its full height and the scroll viewport needs nothing special; the node count is the window,
//! never the data. Row nodes are recycled by key through the ordinary reconcile.
//!
//! A frame of a host: `window`, `decl` (inside the declaration of the frame), `reconcile`,
//! `style_children`, `layout_pass`. A tree is a list over its flattened expanded rows: the
//! flattening belongs to the source.

use atlas_core::err;

use crate::containers::fenwick::Fenwick;
use crate::errors::INVALID_CONSTRAINT;
use crate::layout::{LayoutInputError, LayoutStyle, Len};
use crate::{Decl, LocalKey, NodeKind, UiNode, UiTree};

/// Extents are kept in this many units per logical pixel.
const UNITS: f32 = 64.0; // fixed: 1/64 px keeps sums exact and finer than a physical pixel
/// The most rows one window declares, whatever the viewport says.
const MAX_WINDOW: usize = 1024; // fixed: a bound on nodes for a viewport with tiny rows; a per-list setting is a later need
/// The most rows kept alive outside the window.
const MAX_KEEP: usize = 16; // fixed: the focused, edited and dragged rows; a per-list setting is a later need
/// The first of the keys of spacer nodes, counting down from the top of the key space.
const SPACER_KEY: u64 = u64::MAX; // fixed: row keys are ids of data and never reach the top

/// The rows of a list, owned by the host.
pub trait ListSource {
    /// How many rows there are.
    fn item_count(&self) -> usize;

    /// The stable key of a row: the id of the data, never the index.
    fn key(&self, index: usize) -> LocalKey;

    /// The height of a row in logical pixels (asked once per row by `reset`, and never when
    /// `fixed_extent` answers).
    fn item_extent(&self, index: usize) -> f32;

    /// The height every row has, if they all have the same: no per-row cache is then built.
    fn fixed_extent(&self) -> Option<f32> {
        None
    }
}

fn quantize(extent: f32) -> i64 {
    if extent.is_finite() {
        ((extent * UNITS).round() as i64).max(1)
    } else {
        1
    }
}

fn pixels(units: i64) -> f32 {
    units as f32 / UNITS
}

/// One child of the list node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Segment {
    /// A spacer standing for rows left out.
    Gap(i64),
    /// A row.
    Row(usize, i64),
}

/// The rows to declare for one frame.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Window {
    first: usize,
    end: usize,
    keep: Vec<usize>,
    segments: Vec<Segment>,
}

impl Window {
    /// The first row of the window (overscan included).
    #[must_use]
    pub fn first(&self) -> usize {
        self.first
    }

    /// One past the last row of the window (overscan included).
    #[must_use]
    pub fn end(&self) -> usize {
        self.end
    }

    /// The rows kept alive outside the window, in order.
    #[must_use]
    pub fn keep(&self) -> &[usize] {
        &self.keep
    }
}

/// The extents of a list and the window logic.
#[derive(Clone, Debug)]
pub struct VirtualList {
    overscan: usize,
    count: usize,
    fixed: Option<i64>,
    extents: Vec<i64>,
    sums: Fenwick,
}

impl VirtualList {
    /// An empty list that declares `overscan` rows beyond the viewport on each side.
    #[must_use]
    pub fn new(overscan: usize) -> Self {
        Self {
            overscan,
            count: 0,
            fixed: None,
            extents: Vec::new(),
            sums: Fenwick::default(),
        }
    }

    /// Reads the row count and the extents from the source: O(n) once for rows of different
    /// heights, nothing for rows of one height. Call it when the data changes.
    pub fn reset(&mut self, source: &dyn ListSource) {
        self.count = source.item_count();
        self.fixed = source.fixed_extent().map(quantize);
        self.extents.clear();
        if self.fixed.is_none() {
            self.extents
                .extend((0..self.count).map(|i| quantize(source.item_extent(i))));
            self.sums = Fenwick::build(&self.extents);
        } else {
            self.sums = Fenwick::default();
        }
    }

    /// Records the measured height of one row in O(log n). Ignored for rows of one height.
    pub fn set_extent(&mut self, index: usize, extent: f32) {
        if self.fixed.is_some() || index >= self.count {
            return;
        }
        let new = quantize(extent);
        self.sums.add(index, new - self.extents[index]);
        self.extents[index] = new;
    }

    /// The number of rows.
    #[must_use]
    pub fn len(&self) -> usize {
        self.count
    }

    /// True when there are no rows.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    fn start_units(&self, index: usize) -> i64 {
        let index = index.min(self.count);
        match self.fixed {
            Some(f) => f * i64::try_from(index).unwrap_or(i64::MAX),
            None => self.sums.prefix(index),
        }
    }

    fn extent_units(&self, index: usize) -> i64 {
        self.fixed.unwrap_or_else(|| self.extents[index])
    }

    /// The height of all the rows.
    #[must_use]
    pub fn total_extent(&self) -> f32 {
        pixels(self.start_units(self.count))
    }

    /// Where a row starts (the end of the content for `index == len`).
    #[must_use]
    pub fn offset_of(&self, index: usize) -> f32 {
        pixels(self.start_units(index))
    }

    /// The height of a row, zero for no such row.
    #[must_use]
    pub fn extent_of(&self, index: usize) -> f32 {
        if index < self.count {
            pixels(self.extent_units(index))
        } else {
            0.0
        }
    }

    /// The largest `c` in `0..=count` whose start is at most `units`.
    fn rows_starting_at_most(&self, units: i64) -> usize {
        match self.fixed {
            Some(f) if units >= 0 => usize::try_from(units / f)
                .unwrap_or(usize::MAX)
                .min(self.count),
            Some(_) => 0,
            None => self.sums.find_at_most(units).min(self.count),
        }
    }

    /// The row that contains an offset: the last row for an offset past the content.
    #[must_use]
    pub fn index_at(&self, offset: f32) -> usize {
        let units = (offset * UNITS).floor() as i64;
        self.rows_starting_at_most(units)
            .min(self.count.saturating_sub(1))
    }

    /// The rows to declare for a viewport of `viewport` pixels at `offset`: the rows that show,
    /// `overscan` more on each side, and the rows of `keep_alive` that lie outside (a focused
    /// or edited row keeps its node and its state).
    #[must_use]
    pub fn window(&self, offset: f32, viewport: f32, keep_alive: &[usize]) -> Window {
        let mut window = Window::default();
        if self.count == 0 {
            return window;
        }
        let (start, stop) = (
            (offset * UNITS).floor() as i64,
            ((offset + viewport) * UNITS).floor() as i64,
        );
        let (first, end) = if start >= self.start_units(self.count) {
            (self.count, self.count)
        } else {
            let first = self.rows_starting_at_most(start.max(0));
            // The rows that start before the end of the viewport.
            let end = if stop <= 0 {
                first
            } else {
                (self.rows_starting_at_most(stop - 1) + 1)
                    .min(self.count)
                    .max(first)
            };
            (first, end)
        };
        window.first = first.saturating_sub(self.overscan);
        window.end = (end + self.overscan).min(self.count);
        window.end = window.end.min(window.first + MAX_WINDOW);
        window.keep = keep_alive
            .iter()
            .copied()
            .filter(|k| *k < self.count && (*k < window.first || *k >= window.end))
            .collect();
        window.keep.sort_unstable();
        window.keep.dedup();
        window.keep.truncate(MAX_KEEP);
        self.segments(&mut window);
        window
    }

    fn segments(&self, window: &mut Window) {
        let before = window.keep.iter().copied().filter(|k| *k < window.first);
        let after = window.keep.iter().copied().filter(|k| *k >= window.end);
        let rows = before.chain(window.first..window.end).chain(after);
        let mut segments =
            Vec::with_capacity(window.end - window.first + 2 * window.keep.len() + 2);
        let mut cursor = 0;
        for index in rows.collect::<Vec<_>>() {
            let start = self.start_units(index);
            if start > cursor {
                segments.push(Segment::Gap(start - cursor));
            }
            let extent = self.extent_units(index);
            segments.push(Segment::Row(index, extent));
            cursor = start + extent;
        }
        let total = self.start_units(self.count);
        if total > cursor {
            segments.push(Segment::Gap(total - cursor));
        }
        window.segments = segments;
    }

    /// Adds the children of the window to the declaration of the list node: rows in index
    /// order, a spacer for every run of rows left out. `row` declares the content of a row; its
    /// key is always the one of the source.
    #[must_use]
    pub fn decl(
        &self,
        mut list: Decl,
        source: &dyn ListSource,
        window: &Window,
        mut row: impl FnMut(usize) -> Decl,
    ) -> Decl {
        let mut gaps = 0;
        for segment in &window.segments {
            match *segment {
                Segment::Gap(_) => {
                    list.children.push(Decl::new(
                        LocalKey::from_id(SPACER_KEY - gaps),
                        NodeKind::Container,
                    ));
                    gaps += 1;
                }
                Segment::Row(index, _) => {
                    let mut decl = row(index);
                    decl.local = source.key(index);
                    list.children.push(decl);
                }
            }
        }
        list
    }

    /// Gives the children of the list node (after the reconcile of a frame declared with
    /// `decl`) their heights: spacers and rows are fixed in height and do not shrink or grow.
    /// A row keeps the rest of the style it has.
    ///
    /// # Errors
    /// The children are not the ones of this window (`ATL-UI-0004`).
    pub fn style_children(
        &self,
        tree: &mut UiTree,
        list: UiNode,
        window: &Window,
    ) -> Result<(), LayoutInputError> {
        let kids: Vec<UiNode> = tree.children(list).collect();
        if kids.len() != window.segments.len() {
            return Err(LayoutInputError::Invalid(err!(
                INVALID_CONSTRAINT,
                reason = "the children of the list are not the rows of the window"
            )));
        }
        for (node, segment) in kids.into_iter().zip(&window.segments) {
            let (units, mut style) = match *segment {
                Segment::Gap(units) => (units, LayoutStyle::column()),
                Segment::Row(_, units) => {
                    (units, tree.layout_style(node).cloned().unwrap_or_default())
                }
            };
            style.height = Len::Px(pixels(units));
            style.shrink = 0.0;
            style.grow = 0.0;
            tree.set_layout_style(node, style)?;
        }
        Ok(())
    }
}

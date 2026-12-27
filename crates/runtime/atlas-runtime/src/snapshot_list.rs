//! The items of a snapshot in **blocks** that several snapshots share: one block for each chunk
//! of the world an extracted picture reads, or one for all the items pushed by hand. A picture
//! made after nothing changed in a chunk holds the block of the picture before, so nothing is
//! copied, and the two are known to be equal without a look at the items.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use atlas_math::Transform;
use atlas_render::DrawItem;

use crate::SnapshotItem;

/// What an item is blended from: the item of the earlier picture and its pose.
pub(crate) type Old<'a> = (&'a DrawItem, Option<Transform>);

/// Items, each with the translation, rotation and scale of its matrix (`None`: it has a shear).
#[derive(Clone, Debug, Default)]
pub(crate) struct Block {
    pub(crate) items: Vec<SnapshotItem>,
    pub(crate) poses: Vec<Option<Transform>>,
}

impl Block {
    pub(crate) fn with_capacity(len: usize) -> Self {
        Self {
            items: Vec::with_capacity(len),
            poses: Vec::with_capacity(len),
        }
    }

    pub(crate) fn push(&mut self, item: SnapshotItem, pose: Option<Transform>) {
        self.items.push(item);
        self.poses.push(pose);
    }

    fn iter(&self) -> impl Iterator<Item = (&SnapshotItem, Option<Transform>)> {
        self.items.iter().zip(self.poses.iter().copied())
    }

    fn at(&self, row: u32) -> Option<(&SnapshotItem, Option<Transform>)> {
        let row = row as usize;
        Some((self.items.get(row)?, *self.poses.get(row)?))
    }
}

/// The order of the items of an extracted picture. Pictures that share one have the same keys and
/// parts at the same block and row.
#[derive(Debug, Default)]
pub(crate) struct Order {
    /// The block and the row of each item (empty: the blocks one after another).
    rows: Vec<(u32, u32)>,
}

impl Order {
    /// The order by key and part of the items of `blocks`, each in that order itself and none
    /// empty, given by their first item.
    #[cfg(feature = "ecs-extract")]
    pub(crate) fn of(blocks: &[Arc<Block>]) -> Self {
        let key = |i: &SnapshotItem| (i.key, i.part);
        let apart = blocks
            .windows(2)
            .all(|w| w[0].items.last().map(key) < w[1].items.first().map(key));
        if apart {
            return Self::default();
        }
        let mut keyed: Vec<((u64, u32), (u32, u32))> = Vec::new();
        for (b, block) in (0_u32..).zip(blocks) {
            keyed.extend((0_u32..).zip(&block.items).map(|(r, i)| (key(i), (b, r))));
        }
        // Runs in order: the stable sort merges them.
        keyed.sort_by_key(|(key, _)| *key);
        Self {
            rows: keyed.into_iter().map(|(_, place)| place).collect(),
        }
    }
}

/// The items of one picture: blocks and their order.
#[derive(Clone, Debug)]
pub(crate) struct List {
    blocks: Vec<Arc<Block>>,
    /// `None`: pushed by hand, at most one block.
    order: Option<Arc<Order>>,
    /// Whether the items are in strictly increasing (key, part) order.
    pub(crate) sorted: bool,
}

impl Default for List {
    fn default() -> Self {
        Self {
            blocks: Vec::new(),
            order: None,
            sorted: true,
        }
    }
}

impl List {
    /// The items of an extracted picture, `order` that of `blocks` ([`Order::of`]).
    #[cfg(feature = "ecs-extract")]
    pub(crate) fn extracted(blocks: Vec<Arc<Block>>, order: Arc<Order>) -> Self {
        Self {
            blocks,
            order: Some(order),
            sorted: true,
        }
    }

    /// The items of `block` in its order.
    pub(crate) fn flat(block: Arc<Block>, sorted: bool) -> Self {
        Self {
            blocks: vec![block],
            order: None,
            sorted,
        }
    }

    pub(crate) fn is_extracted(&self) -> bool {
        self.order.is_some()
    }

    /// The items pushed by hand.
    pub(crate) fn pushed(&self) -> &[SnapshotItem] {
        self.blocks.first().map_or(&[], |b| &b.items)
    }

    /// Adds an item to a list that is not extracted.
    pub(crate) fn push(&mut self, item: SnapshotItem, pose: Option<Transform>) {
        if self.blocks.is_empty() {
            self.blocks.push(Arc::default());
        }
        if let Some(block) = self.blocks.first_mut() {
            let block = Arc::make_mut(block);
            if let Some(last) = block.items.last() {
                self.sorted &= (last.key, last.part) < (item.key, item.part);
            }
            block.push(item, pose);
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.blocks.iter().map(|b| b.items.len()).sum()
    }

    /// The block and row of each item (empty: the blocks one after another).
    fn rows(&self) -> &[(u32, u32)] {
        self.order.as_ref().map_or(&[], |o| &o.rows)
    }

    /// Every item with its pose, in order.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (&SnapshotItem, Option<Transform>)> {
        self.iter_blocks().map(|(_, item, pose)| (item, pose))
    }

    /// Every item with its block and its pose, in order.
    fn iter_blocks(&self) -> impl Iterator<Item = (usize, &SnapshotItem, Option<Transform>)> {
        let rows = self.rows();
        let in_turn = if rows.is_empty() {
            self.blocks.as_slice()
        } else {
            &[]
        };
        let by_row = rows.iter().filter_map(|&(b, r)| {
            let (item, pose) = self.blocks.get(b as usize)?.at(r)?;
            Some((b as usize, item, pose))
        });
        let in_turn = in_turn.iter().enumerate();
        in_turn
            .flat_map(|(b, block)| block.iter().map(move |(item, pose)| (b, item, pose)))
            .chain(by_row)
    }

    /// The blocks of an extracted picture, in no order that says anything; none of another.
    #[cfg(any(
        all(test, feature = "ecs-extract"),
        feature = "window",
        feature = "capture"
    ))]
    pub(crate) fn chunks(&self) -> &[Arc<Block>] {
        if self.is_extracted() {
            &self.blocks
        } else {
            &[]
        }
    }

    /// The block of each item, in their order.
    #[cfg(any(feature = "window", feature = "capture"))]
    pub(crate) fn block_of_each(&self) -> impl Iterator<Item = usize> + '_ {
        self.iter_blocks().map(|(b, _, _)| b)
    }

    /// Calls `f` with every item in order: what of `earlier` it is blended from, the item and its
    /// pose, after its place in the order; those of a block that is true in `out` are left out. It
    /// is blended from the item of the same key and part when that has the same mesh and
    /// texture and the key is not in `cuts`; an item of a block both share is drawn as it is.
    ///
    /// Two lists of one order are matched row by row, two in key order in one walk over both, the
    /// others through a map of the earlier items.
    pub(crate) fn each_pair<'a>(
        &'a self,
        earlier: Option<&'a Self>,
        (cuts, out): (&BTreeSet<u64>, &[bool]),
        mut f: impl FnMut(usize, Option<Old<'a>>, &'a SnapshotItem, Option<Transform>),
    ) {
        let is_out = |block: usize| out.get(block).copied().unwrap_or(false);
        let kept = || {
            let all = self.iter_blocks().enumerate();
            all.filter(|(_, (b, _, _))| !is_out(*b))
                .map(|(at, (_, new, pose))| (at, new, pose))
        };
        let Some(earlier) = earlier else {
            kept().for_each(|(at, new, pose)| f(at, None, new, pose));
            return;
        };
        let mut pair = |at: usize, old: Option<Old<'a>>, new: &'a SnapshotItem, pose| {
            let old = old.filter(|(old, _)| {
                old.mesh == new.item.mesh
                    && old.texture == new.item.texture
                    && !cuts.contains(&new.key)
            });
            f(at, old, new, pose);
        };
        let one_order = match (&self.order, &earlier.order) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        };
        if one_order {
            let blocks = self.blocks.iter().zip(&earlier.blocks);
            if self.rows().is_empty() {
                let mut first = 0;
                for (b, (new, old)) in blocks.enumerate() {
                    let at = first..;
                    first += new.items.len();
                    if is_out(b) {
                        continue;
                    }
                    if Arc::ptr_eq(new, old) {
                        for (at, (i, pose)) in at.zip(new.iter()) {
                            pair(at, None, i, pose);
                        }
                        continue;
                    }
                    for (at, ((i, pose), (o, old_pose))) in at.zip(new.iter().zip(old.iter())) {
                        pair(at, Some((&o.item, old_pose)), i, pose);
                    }
                }
                return;
            }
            let blocks: Vec<_> = blocks.map(|(n, o)| (n, o, Arc::ptr_eq(n, o))).collect();
            for (at, &(b, r)) in self.rows().iter().enumerate() {
                if is_out(b as usize) {
                    continue;
                }
                let Some(&(new, old, shared)) = blocks.get(b as usize) else {
                    continue;
                };
                let Some((i, pose)) = new.at(r) else {
                    continue;
                };
                let old = if shared { None } else { old.at(r) };
                pair(at, old.map(|(o, pose)| (&o.item, pose)), i, pose);
            }
        } else if self.sorted && earlier.sorted {
            let mut old = earlier.iter().peekable();
            for (at, new, pose) in kept() {
                let key = (new.key, new.part);
                while old.next_if(|(o, _)| (o.key, o.part) < key).is_some() {}
                let matched = old.next_if(|(o, _)| (o.key, o.part) == key);
                pair(at, matched.map(|(o, pose)| (&o.item, pose)), new, pose);
            }
        } else {
            let before: BTreeMap<(u64, u32), Old<'a>> = earlier
                .iter()
                .map(|(i, pose)| ((i.key, i.part), (&i.item, pose)))
                .collect();
            for (at, new, pose) in kept() {
                pair(at, before.get(&(new.key, new.part)).copied(), new, pose);
            }
        }
    }
}

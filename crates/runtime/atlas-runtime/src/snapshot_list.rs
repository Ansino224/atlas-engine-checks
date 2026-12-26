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
        let rows = self.rows();
        let in_turn = if rows.is_empty() {
            self.blocks.as_slice()
        } else {
            &[]
        };
        let by_row = rows
            .iter()
            .filter_map(|&(b, r)| self.blocks.get(b as usize)?.at(r));
        in_turn.iter().flat_map(|b| b.iter()).chain(by_row)
    }

    /// Calls `f` with every item in order: what of `earlier` it is blended from, the item and its
    /// pose. It is blended from the item of the same key and part when that has the same mesh and
    /// texture and the key is not in `cuts`; an item of a block both share is drawn as it is.
    ///
    /// Two lists of one order are matched row by row, two in key order in one walk over both, the
    /// others through a map of the earlier items.
    pub(crate) fn each_pair<'a>(
        &'a self,
        earlier: Option<&'a Self>,
        cuts: &BTreeSet<u64>,
        mut f: impl FnMut(Option<Old<'a>>, &'a SnapshotItem, Option<Transform>),
    ) {
        let Some(earlier) = earlier else {
            self.iter().for_each(|(new, pose)| f(None, new, pose));
            return;
        };
        let mut pair = |old: Option<Old<'a>>, new: &'a SnapshotItem, pose| {
            let old = old.filter(|(old, _)| {
                old.mesh == new.item.mesh
                    && old.texture == new.item.texture
                    && !cuts.contains(&new.key)
            });
            f(old, new, pose);
        };
        let one_order = match (&self.order, &earlier.order) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        };
        if one_order {
            let blocks = self.blocks.iter().zip(&earlier.blocks);
            if self.rows().is_empty() {
                for (new, old) in blocks {
                    if Arc::ptr_eq(new, old) {
                        new.iter().for_each(|(i, pose)| pair(None, i, pose));
                        continue;
                    }
                    for ((i, pose), (o, old_pose)) in new.iter().zip(old.iter()) {
                        pair(Some((&o.item, old_pose)), i, pose);
                    }
                }
                return;
            }
            let blocks: Vec<_> = blocks.map(|(n, o)| (n, o, Arc::ptr_eq(n, o))).collect();
            for &(b, r) in self.rows() {
                let Some(&(new, old, shared)) = blocks.get(b as usize) else {
                    continue;
                };
                let Some((i, pose)) = new.at(r) else {
                    continue;
                };
                let old = if shared { None } else { old.at(r) };
                pair(old.map(|(o, pose)| (&o.item, pose)), i, pose);
            }
        } else if self.sorted && earlier.sorted {
            let mut old = earlier.iter().peekable();
            for (new, pose) in self.iter() {
                let at = (new.key, new.part);
                while old.next_if(|(o, _)| (o.key, o.part) < at).is_some() {}
                let matched = old.next_if(|(o, _)| (o.key, o.part) == at);
                pair(matched.map(|(o, pose)| (&o.item, pose)), new, pose);
            }
        } else {
            let before: BTreeMap<(u64, u32), Old<'a>> = earlier
                .iter()
                .map(|(i, pose)| ((i.key, i.part), (&i.item, pose)))
                .collect();
            for (new, pose) in self.iter() {
                pair(before.get(&(new.key, new.part)).copied(), new, pose);
            }
        }
    }
}

//! The pictures of entities that have a turn once in several steps (MV-7b): when the pose of one
//! changes, it goes from the pose the last picture shows to the new one over the period of its
//! level, so it is seen to move in every step. It is state of the picture: nothing reads it back,
//! and it is in no hash and no save. The picture is up to one period late, on purpose: a guess
//! forward would show things past a wall.
//!
//! What a thing carries has no rate of its own: it goes at that of the nearest parent that has
//! one. A cut ([`InterpolationCut`]) ends the way at once.

use std::any::TypeId;
use std::collections::BTreeMap;
use std::sync::Arc;

use atlas_ecs::{ChunkView, Entity, SimLod, World};
use atlas_math::{Mat4, Real, Transform};
use atlas_scene::{Links, Parent};

use crate::extract::{InterpolationCut, MAX_DEPTH};
use crate::snapshot::same_bits;
use crate::snapshot_list::Block;
use crate::SnapshotItem;

/// The way of an item to the pose the world has for it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Way {
    from: Transform,
    /// The step of the picture that shows `from`.
    start: u64,
    /// The step of the first picture that shows it arrived.
    end: u64,
    /// The period it has its turns at.
    period: u32,
}

impl Way {
    /// The way on from the pose `shown` by the picture of step `last`, for a thing that had the
    /// way `before`, went from the first to the second of `poses` in the world and has a turn once
    /// in `period` steps. `None`: it arrives in the next step.
    ///
    /// One that has its turns more often than before makes up what it was late in the time it had,
    /// and then goes at its new rate.
    fn on(
        before: Option<Self>,
        shown: Transform,
        poses: (Option<Transform>, Transform),
        last: u64,
        period: u32,
    ) -> Option<Self> {
        if let (Some(way), (Some(world_had), to)) = (before, poses) {
            if (way.period, period) == (1, 1) && last < way.end {
                // It moves in every step: what is left of its lateness goes along with it.
                let turn = to.rotation * world_had.rotation.inverse();
                return Some(Self {
                    from: Transform {
                        translation: way.from.translation
                            + (to.translation - world_had.translation),
                        rotation: (turn * way.from.rotation).normalize(),
                        scale: way.from.scale + (to.scale - world_had.scale),
                    },
                    ..way
                });
            }
        }
        let steps = before.map_or(period, |b| b.period.max(period));
        let end = last.saturating_add(steps.into());
        let end = before.map_or(end, |b| b.end.max(end));
        (end - last > 1).then_some(Self {
            from: shown,
            start: last,
            end,
            period,
        })
    }

    /// The item and the pose the picture of `step` shows, of one the world has as `item` and `to`.
    fn at(&self, step: u64, item: &SnapshotItem, to: Transform) -> (SnapshotItem, Transform) {
        let t = (step - self.start) as Real / (self.end - self.start) as Real;
        let mut item = *item;
        let same =
            |a: &[Real], b: &[Real]| a.iter().zip(b).all(|(a, b)| a.to_bits() == b.to_bits());
        let turned = !same(&self.from.rotation.to_array(), &to.rotation.to_array())
            || !same(&self.from.scale.to_array(), &to.scale.to_array());
        if turned {
            let pose = between(&self.from, &to, t);
            item.item.matrix = pose.matrix();
            return (item, pose);
        }
        // Most things only change place: no angle to work out.
        let translation = self.from.translation.lerp(to.translation, t);
        item.item.matrix.w_axis = translation.extend(1.0);
        (item, Transform { translation, ..to })
    }
}

/// The pose a fraction `t` of the way from `a` to `b`: place and scale go straight, the rotation
/// the short way. Out of line, and apart from the blend of a frame (`snapshot::blend_parts`): a
/// call shared by the two made that one a quarter slower (bench `road/100000/all`, `interp.all`).
#[inline(never)]
fn between(a: &Transform, b: &Transform, t: Real) -> Transform {
    Transform {
        translation: a.translation.lerp(b.translation, t),
        rotation: a.rotation.slerp(b.rotation, t),
        scale: a.scale.lerp(b.scale, t),
    }
}

/// What the picture of a chunk remembers while things in it are on their way, or were late.
#[derive(Debug)]
pub(crate) struct Slow {
    /// The items as the world has them.
    truth: Arc<Block>,
    /// The way of each item (`None`: it is where the world has it).
    ways: Vec<Option<Way>>,
    /// The step of the first picture in which all have arrived.
    end: u64,
}

impl Slow {
    /// The items as the world has them, for a picture that starts again.
    pub(crate) fn truth(&self) -> &Arc<Block> {
        &self.truth
    }

    /// Whether something was on its way in the picture of `step`.
    pub(crate) fn moves(&self, step: u64) -> bool {
        step < self.end
    }

    /// Adds to `left` the ways of the items that `now` does not have; `shown` is what the last
    /// picture had of this chunk.
    pub(crate) fn leavers(&self, shown: &Block, now: &Block, left: &mut Left) {
        let truth = self.truth.items.iter().zip(&self.truth.poses);
        for (((item, pose), way), old) in shown
            .items
            .iter()
            .zip(&shown.poses)
            .zip(&self.ways)
            .zip(truth)
        {
            if let (Some(way), Some(pose), None) = (way, pose, find(now, item)) {
                let world_had = (old.0.item.matrix, *old.1);
                left.insert((item.key, item.part), (world_had, *pose, *way));
            }
        }
    }

    /// The items as the picture of `step` shows them, written into `out`.
    fn fill(&self, step: u64, out: &mut Block) {
        out.items.clear();
        out.poses.clear();
        out.items.reserve(self.truth.items.len());
        out.poses.reserve(self.truth.items.len());
        let items = self.truth.items.iter().zip(&self.truth.poses);
        for ((item, pose), way) in items.zip(&self.ways) {
            match (way, pose) {
                (Some(way), Some(to)) if step < way.end => {
                    let (item, pose) = way.at(step, item, *to);
                    out.push(item, Some(pose));
                }
                _ => out.push(*item, *pose),
            }
        }
    }
}

/// The things that left a chunk on their way (another level, another component), by key and part:
/// the matrix and the pose the world had for them, the pose the last picture shows and their way.
pub(crate) type Left = BTreeMap<(u64, u32), (Was, Transform, Way)>;

/// The matrix and the pose the world had for an item.
type Was = (Mat4, Option<Transform>);

/// The row of `block` that has the key and part of `item`.
fn find(block: &Block, item: &SnapshotItem) -> Option<usize> {
    let key = |i: &SnapshotItem| (i.key, i.part);
    block.items.binary_search_by_key(&key(item), key).ok()
}

/// How often the entities of a world have a turn, and which a cut moves in this picture.
pub(crate) struct Rates<'w> {
    world: &'w World,
    links: Links<'w>,
    periods: [u32; SimLod::COUNT],
    /// Some entity has a rate.
    any: bool,
    /// Some entity has a cut of this picture.
    cut: bool,
    /// The ticks of the last picture and of this one.
    ticks: (u64, u64),
}

impl<'w> Rates<'w> {
    /// Those of `world`, for the picture of the second of `ticks` after that of the first.
    pub(crate) fn new(world: &'w World, ticks: (u64, u64)) -> Self {
        let mut rates = Self {
            world,
            links: Links::new(world),
            periods: world.lod_periods(),
            any: false,
            cut: false,
            ticks,
        };
        rates.any = world
            .chunk_views()
            .any(|chunk| rates.of_level(chunk.lod()) > 1);
        rates.cut = world.chunk_views().any(|chunk| {
            let cuts = crate::extract::column::<InterpolationCut>(&chunk);
            cuts.is_some_and(|cuts| cuts.iter().any(|cut| rates.is_now(*cut)))
        });
        rates
    }

    /// Whether something drawn of the entities of `chunk` may go slowly.
    pub(crate) fn reaches(&self, chunk: &ChunkView<'_>) -> bool {
        self.of_level(chunk.lod()) > 1 || self.any && has_parents(chunk)
    }

    /// The steps between two turns of a level: one for those that never have one, which move only
    /// when something else writes them.
    fn of_level(&self, level: SimLod) -> u32 {
        self.periods.get(level.index()).map_or(1, |p| (*p).max(1))
    }

    /// Whether the cut is of a tick after the last picture and up to this one.
    fn is_now(&self, cut: InterpolationCut) -> bool {
        self.ticks.0 < cut.0 && cut.0 <= self.ticks.1
    }

    /// The period of `entity`, or that of the nearest parent that has a rate, and whether a cut
    /// moves it or a parent.
    fn of(&self, entity: Entity) -> (u32, bool) {
        let mut period = None;
        let mut next = Some(entity);
        for _ in 0..MAX_DEPTH {
            let Some(entity) = next.filter(|_| period.is_none() || self.cut) else {
                break;
            };
            let level = self.world.lod_of(entity).unwrap_or(SimLod::Active);
            if period.is_none() && level != SimLod::Active {
                period = Some(self.of_level(level));
            }
            let cut = self.world.get::<InterpolationCut>(entity);
            if self.cut && cut.is_some_and(|cut| self.is_now(*cut)) {
                return (period.unwrap_or(1), true);
            }
            next = self.links.parent(entity);
        }
        (period.unwrap_or(1), false)
    }
}

fn has_parents(chunk: &ChunkView<'_>) -> bool {
    chunk.type_ids().contains(&TypeId::of::<Parent>())
}

/// The next picture of one chunk with things that go slowly.
pub(crate) struct Next<'w> {
    /// The chunk, when it was read again.
    pub(crate) chunk: Option<ChunkView<'w>>,
    /// Its place among the chunks kept.
    pub(crate) at: usize,
    /// What the last picture had of it.
    pub(crate) shown: Arc<Block>,
    /// The items as the world has them now.
    pub(crate) truth: Arc<Block>,
    pub(crate) slow: Option<Slow>,
    /// Whether the items are those of `shown`, in the same rows.
    pub(crate) same_keys: bool,
    /// A block to fill; it comes back when nothing is on its way.
    pub(crate) out: Block,
    /// The items the world had at the last picture, when it has others now.
    pub(crate) old: Option<Arc<Block>>,
}

impl Next<'_> {
    /// Works out what the picture of the second of `steps` has of the chunk after that of the
    /// first: `slow` is what to remember and `shown` the items.
    pub(crate) fn run(&mut self, rates: &Rates<'_>, left: &Left, steps: (u64, u64)) {
        if let Some(chunk) = self.chunk {
            self.set_out(&chunk, rates, left, steps);
        }
        match &self.slow {
            Some(slow) if slow.moves(steps.1) => {
                let mut out = std::mem::take(&mut self.out);
                slow.fill(steps.1, &mut out);
                self.shown = Arc::new(out);
            }
            _ => self.shown = Arc::clone(&self.truth),
        }
    }

    /// Finds the ways of the items of a chunk that was read again.
    fn set_out(
        &mut self,
        chunk: &ChunkView<'_>,
        rates: &Rates<'_>,
        left: &Left,
        (last, step): (u64, u64),
    ) {
        let old = self.slow.take();
        let (before, old_ways) = match &old {
            Some(slow) => (&slow.truth, slow.ways.as_slice()),
            None => (&self.shown, &[][..]),
        };
        let level = rates.of_level(chunk.lod());
        let carried = has_parents(chunk);
        let cuts = rates.cut && chunk.type_ids().contains(&TypeId::of::<InterpolationCut>());
        // The parts of one entity follow each other.
        let mut rate: Option<(u64, (u32, bool))> = None;
        let mut rate_of = |key: u64| match rate {
            Some((known, rate)) if known == key => rate,
            _ => {
                let entity = rates.world.live_entity(key as u32, (key >> 32) as u32);
                let found = entity.map_or((1, false), |entity| rates.of(entity));
                rate.insert((key, found)).1
            }
        };
        let mut same = self.same_keys;
        let mut end = step;
        let mut ways = Vec::with_capacity(self.truth.items.len());
        for (row, item) in self.truth.items.iter().enumerate() {
            let old_row = if self.same_keys {
                Some(row)
            } else {
                find(before, item)
            };
            let known = old_row.and_then(|row| {
                let way = old_ways.get(row).copied().flatten();
                let pose = self.shown.poses.get(row).copied().flatten();
                let world_had = before.poses.get(row).copied().flatten();
                Some((before.items.get(row)?, world_had, pose, way))
            });
            same = same && known.is_some_and(|(old, ..)| same_item(old, item));
            let known =
                known.map(|(old, world_had, pose, way)| ((old.item.matrix, world_had), pose, way));
            let known = known.or_else(|| {
                let (world_had, pose, way) = left.get(&(item.key, item.part))?;
                Some((*world_had, Some(*pose), Some(*way)))
            });
            let Some(((matrix, world_had), shown, mut way)) = known else {
                ways.push(None);
                continue;
            };
            let moved = !same_bits(&matrix, &item.item.matrix);
            let (period, cut) = if cuts || carried && moved {
                rate_of(item.key)
            } else {
                (level, false)
            };
            let to = self.truth.poses.get(row).copied().flatten();
            way = match (shown, to) {
                // Nothing to go between, or no step for it to go in: a write in a pause.
                _ if cut => arrived(way, last),
                (None, _) | (_, None) => arrived(way, last),
                _ if moved && step <= last => arrived(way, last),
                (Some(shown), Some(to)) if moved => {
                    Way::on(way, shown, (world_had, to), last, period)
                }
                _ => way,
            };
            end = way.map_or(end, |way| way.end.max(end));
            ways.push(way);
        }
        if same {
            // Written, but with what it had: its pictures share the block.
            self.truth = Arc::clone(before);
        }
        self.old = old.map(|slow| slow.truth);
        if ways.iter().any(Option::is_some) {
            self.slow = Some(Slow {
                truth: Arc::clone(&self.truth),
                ways,
                end,
            });
        }
    }
}

/// The way of one that is where the world has it from the picture of step `last` on; it still
/// knows its period.
fn arrived(way: Option<Way>, last: u64) -> Option<Way> {
    way.map(|way| Way { end: last, ..way })
}

/// Whether the world has the same for both, bit for bit in the matrix.
fn same_item(a: &SnapshotItem, b: &SnapshotItem) -> bool {
    same_bits(&a.item.matrix, &b.item.matrix)
        && (a.key, a.part, a.item.mesh, a.item.color) == (b.key, b.part, b.item.mesh, b.item.color)
        && (a.item.texture, a.item.material) == (b.item.texture, b.item.material)
}

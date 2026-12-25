// fixed-constants: definition of the world hash version 6
//! World hash version 6: typed columns, and the level state.
//!
//! The format (reproduced independently by `reference/world_hash_v6.py`):
//!
//! 1. Every entity has a key `(index << 32) | generation`; `k = finalize(key)`.
//! 2. **Entity column**: each entity contributes `k`, or `finalize(k ^ (LEVEL + level))` when its
//!    simulation level is not `Active` (level 0).
//! 3. **One typed column per registered component type that some entity has**: the type id is
//!    `fnv1a64(registered name)`; each entity that has the component contributes
//!    `finalize(digest + k)`, where `digest` is the word digest of its value seeded with the type
//!    id (floats by canonical bits, no names, no tags, an absent `Option` has a marker word).
//!    A **disabled** component (`World::set_enabled`) contributes `finalize((digest + k) ^
//!    DISABLED)` instead (added 2026-11-30, L-ecs-09): a world with no disabled component hashes
//!    exactly as before, and switching a component off is a different state.
//! 4. A column is summarised by its **count** and two order-independent sums (`sum` of the
//!    contributions and `spread` of `finalize(contribution ^ MIX)`), so neither the chunk,
//!    the archetype nor the row order matters.
//! 5. The result is the version 2 `StateHasher` over: the version number (6), the period of each
//!    level in level order (`World::lod_periods`), the entity column (count, sum, spread), the
//!    number of non-empty columns and, for each in name order, its type id, count, sum and spread.
//!
//! The digests of step 3 come from one loop per column that knows the component type
//! ([`ChunkColumn::digests`]); the value is that of visiting every row.
//!
//! Step 3 is a fold of associative, commutative sums, so the sums of one chunk can be kept and
//! added again: [`hash_world_on`] adds those of several threads, and [`HashCache`] keeps those of
//! the chunks that did not change. Both share step 5 with [`hash_world`], which makes their result
//! the same value (module page, "Merkle layer").

use std::any::TypeId;
use std::collections::BTreeMap;

use atlas_core::{err, AtlasError, Result};
use atlas_ecs::{ChunkKey, ChunkView, Entity, SimLod, Timeline, World};
use atlas_jobs::JobSystem;
use atlas_math::fnv1a64;
use atlas_reflect::{ChunkColumn, TypeRegistration, TypeRegistry};

use crate::errors::{HASH_TYPE_ID_COLLISION, HASH_VERSION_MISMATCH};
use crate::hash::{finalize, hash_world_v4, MIX};
use crate::StateHasher;

/// The version of the world hash this module computes, stored in `Recording::hash_version`.
pub const HASH_VERSION: u32 = 6;

/// Mixed into the contribution of a disabled component ("disabled" in ASCII).
const DISABLED: u64 = 0x6469_7361_626C_6564;

/// Mixed, with the number of the level, into the contribution of an entity that is not `Active`
/// ("simlevel" in ASCII).
const LEVEL: u64 = 0x7369_6D6C_6576_656C;

/// The bytes ([`hashed_bytes`]) from which the job threads are used. Measured on hosted machines
/// (2026-12-20): with 4 threads the two ways take the same time between 1.2 and 1.6 MB, because
/// waking the threads costs what they save; at 3.1 MB the threads take 0.6 of the time, and less
/// from there on. The limit is above the tie, so that no world loses.
const JOBS_FROM_BYTES: usize = 2560 * 1024;

/// A job system and the bytes from which a hash uses its threads; `None` is the calling thread.
type Share<'a> = Option<(&'a JobSystem, usize)>;

/// Runs `map(part, parts)` for every part and merges the results: one part on the calling thread,
/// or one per thread of the job system when the work has at least its bytes.
fn in_parts<T: Send>(
    share: Share<'_>,
    bytes: usize,
    identity: T,
    map: impl Fn(usize, usize) -> T + Sync,
    merge: impl Fn(T, T) -> T,
) -> T {
    match share {
        Some((jobs, from)) if bytes >= from => {
            let parts = jobs.threads();
            jobs.parallel_reduce(parts, 1, identity, |part| map(part.start, parts), merge)
        }
        _ => map(0, 1),
    }
}

/// The bytes of a chunk that the hash reads: its identifiers and its registered components,
/// without what the values own elsewhere.
fn chunk_bytes(chunk: &ChunkView<'_>, registry: &TypeRegistry) -> usize {
    let registered = |id: &&TypeId| {
        registry
            .get_by_type_id(**id)
            .is_some_and(TypeRegistration::is_component)
    };
    let columns = chunk.type_ids().iter().filter(registered);
    std::mem::size_of_val(chunk.entities())
        + columns
            .filter_map(|id| chunk.column_bytes(*id))
            .sum::<usize>()
}

/// [`chunk_bytes`] of the whole world.
fn hashed_bytes(world: &World, registry: &TypeRegistry) -> usize {
    let mut bytes = 0;
    world.for_each_chunk_view(|chunk| bytes += chunk_bytes(&chunk, registry));
    bytes
}

/// Sums that summarise one column independently of the order of its rows.
#[derive(Clone, Copy, Default)]
struct Column {
    count: u64,
    sum: u64,
    spread: u64,
}

impl Column {
    fn add(&mut self, contribution: u64) {
        self.count += 1;
        self.sum = self.sum.wrapping_add(contribution);
        self.spread = self.spread.wrapping_add(finalize(contribution ^ MIX));
    }

    fn merge(&mut self, other: Column) {
        self.count += other.count;
        self.sum = self.sum.wrapping_add(other.sum);
        self.spread = self.spread.wrapping_add(other.spread);
    }
}

/// The sums of one chunk: the entity column and each registered component column with its place
/// in the registry's name order.
struct ChunkSums {
    entities: Column,
    columns: Vec<(usize, Column)>,
}

/// Memory reused from one chunk to the next.
#[derive(Default)]
struct Scratch {
    keys: Vec<u64>,
    digests: Vec<u64>,
}

impl ChunkSums {
    /// Steps 1 to 4 for one chunk.
    fn of(
        world: &World,
        names: &[&'static str],
        entities: &[Entity],
        columns: &[ChunkColumn<'_>],
        scratch: &mut Scratch,
    ) -> Self {
        let Scratch { keys, digests } = scratch;
        keys.clear();
        keys.extend(
            entities
                .iter()
                .map(|e| finalize((u64::from(e.index()) << 32) + u64::from(e.generation()))),
        );
        let mut sums = Self {
            entities: Column::default(),
            columns: Vec::with_capacity(columns.len()),
        };
        // The entities of a chunk are all of one level.
        let lod = entities.first().and_then(|e| world.lod_of(*e));
        let mark = lod
            .filter(|lod| *lod != SimLod::Active)
            .map(|lod| LEVEL + lod.index() as u64);
        for &k in keys.iter() {
            sums.entities.add(mark.map_or(k, |mark| finalize(k ^ mark)));
        }
        let any_disabled = columns.first().is_some_and(ChunkColumn::chunk_has_disabled);
        for column in columns {
            let Ok(slot) = names.binary_search(&column.name) else {
                continue;
            };
            column.digests(type_id_of(column.name), digests);
            let mut target = Column::default();
            for (row, (&digest, &k)) in digests.iter().zip(keys.iter()).enumerate() {
                let mut z = digest.wrapping_add(k);
                if any_disabled && !column.is_enabled(row) {
                    z ^= DISABLED;
                }
                target.add(finalize(z));
            }
            sums.columns.push((slot, target));
        }
        sums
    }
}

/// The sums of a whole world.
struct Totals {
    entities: Column,
    columns: Vec<Column>,
}

impl Totals {
    fn new(names: usize) -> Self {
        Self {
            entities: Column::default(),
            columns: vec![Column::default(); names],
        }
    }

    fn add(&mut self, chunk: &ChunkSums) {
        self.entities.merge(chunk.entities);
        for &(slot, column) in &chunk.columns {
            self.columns[slot].merge(column);
        }
    }

    /// Adds the chunks of one part of the world (`TypeRegistry::for_each_chunk_of_part`).
    fn of_part(
        world: &World,
        registry: &TypeRegistry,
        names: &[&'static str],
        part: usize,
        parts: usize,
    ) -> Self {
        let mut totals = Self::new(names.len());
        let mut scratch = Scratch::default();
        registry.for_each_chunk_of_part(world, part, parts, |entities, columns| {
            totals.add(&ChunkSums::of(
                world,
                names,
                entities,
                columns,
                &mut scratch,
            ));
        });
        totals
    }

    fn merge(mut self, other: Self) -> Self {
        self.entities.merge(other.entities);
        for (column, more) in self.columns.iter_mut().zip(other.columns) {
            column.merge(more);
        }
        self
    }

    /// Step 5.
    fn finish(&self, names: &[&'static str], world: &World) -> u64 {
        let mut hasher = StateHasher::new();
        hasher.write_u64(u64::from(HASH_VERSION));
        for period in world.lod_periods() {
            hasher.write_u64(u64::from(period));
        }
        for value in [self.entities.count, self.entities.sum, self.entities.spread] {
            hasher.write_u64(value);
        }
        let present = || names.iter().zip(&self.columns).filter(|(_, c)| c.count > 0);
        hasher.write_u64(present().count() as u64);
        for (name, column) in present() {
            for value in [type_id_of(name), column.count, column.sum, column.spread] {
                hasher.write_u64(value);
            }
        }
        hasher.finish()
    }
}

/// The stable id of a component type in the hash.
fn type_id_of(name: &str) -> u64 {
    fnv1a64(name.as_bytes())
}

/// Fails if two of the (name, id) pairs share an id.
///
/// # Errors
/// `ATL-REPLAY-0009` naming the first two components with the same id.
pub fn check_distinct_type_ids(pairs: &[(&str, u64)]) -> Result<()> {
    let mut seen: BTreeMap<u64, &str> = BTreeMap::new();
    for &(name, id) in pairs {
        if let Some(first) = seen.insert(id, name) {
            return Err(err!(
                HASH_TYPE_ID_COLLISION,
                first = first,
                second = name,
                id = format!("{id:#018x}")
            ));
        }
    }
    Ok(())
}

/// Checks that the registered components have distinct hash type ids, so the typed columns of
/// the world hash cannot be confused. Cheap; call it once after registering the components.
///
/// # Errors
/// `ATL-REPLAY-0009` naming the two components.
pub fn check_hash_registry(registry: &TypeRegistry) -> Result<()> {
    let pairs: Vec<(&str, u64)> = registry.names().map(|n| (n, type_id_of(n))).collect();
    check_distinct_type_ids(&pairs)
}

/// Returns the hash of a world's state in the format of **world hash version 6** (typed
/// columns, see the module documentation): one order-independent column per registered component
/// type plus the column of entity identities and levels, and the periods of the levels. It does not
/// depend on how entities are stored (archetypes, chunks, rows, creation order) nor on threads. Only **registered** components
/// count; [`hash_coverage`] reports what is left out. It does not check for type id collisions:
/// call [`check_hash_registry`] once.
#[must_use]
pub fn hash_world(world: &World, registry: &TypeRegistry) -> u64 {
    hash_world_from(None, world, registry)
}

/// [`hash_world`] with the chunks shared out between the threads of `jobs`: the same value on any
/// number of threads, because the sums of the columns can be added in any order. A world too small
/// for the threads to pay is hashed on the calling one.
#[must_use]
pub fn hash_world_on(jobs: &JobSystem, world: &World, registry: &TypeRegistry) -> u64 {
    hash_world_from(Some((jobs, JOBS_FROM_BYTES)), world, registry)
}

fn hash_world_from(share: Share<'_>, world: &World, registry: &TypeRegistry) -> u64 {
    let names: Vec<&'static str> = registry.names().collect();
    in_parts(
        share,
        share.map_or(0, |_| hashed_bytes(world, registry)),
        Totals::new(names.len()),
        |part, parts| Totals::of_part(world, registry, &names, part, parts),
        Totals::merge,
    )
    .finish(&names, world)
}

/// What the last call of [`HashCache::hash`] did, in chunks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HashCacheStats {
    /// Chunks whose entities were hashed.
    pub rehashed: usize,
    /// Chunks whose cached sums were reused.
    pub reused: usize,
}

/// The sums of a chunk and the state of the chunk they were computed from.
struct Partial {
    /// The world tick of the computation.
    tick: u64,
    change_ticks: Vec<u64>,
    disabled: Vec<(TypeId, usize)>,
    sums: ChunkSums,
}

impl Partial {
    /// Whether the chunk is certainly as it was. A column written in the tick of the computation
    /// may have been written again after it, so it does not count as known; neither does a chunk
    /// without columns, which has no change tick at all.
    fn is_current(&self, chunk: &ChunkView<'_>) -> bool {
        let ticks = chunk.change_ticks();
        !ticks.is_empty()
            && ticks == self.change_ticks
            && ticks.iter().all(|tick| *tick < self.tick)
            && chunk.disabled_rows() == self.disabled
    }
}

/// [`hash_world`] for a world that is hashed again and again: it keeps the sums of every chunk
/// and hashes only the chunks that changed since the last call, so the cost follows the changed
/// chunks and not the size of the world. The value is always that of [`hash_world`].
///
/// Keep one cache per host. It starts again by itself when the world is another one or its tick
/// went back ([`World::timeline`]: a restore, a world put over another one in any way, a rewind)
/// and when the registered components are others. It cannot see a component that changes through
/// a shared reference (an atomic, a lock): such a write has no change tick.
/// [`hash_compared`](Self::hash_compared) catches it when the value it hashes to differs.
#[derive(Default)]
pub struct HashCache {
    /// The run of ticks of the world the partials were read from.
    timeline: Option<Timeline>,
    /// The registered names in order, with the type of those that are components.
    registered: Vec<(&'static str, Option<TypeId>)>,
    partials: BTreeMap<ChunkKey, Partial>,
    stats: HashCacheStats,
}

impl HashCache {
    /// An empty cache: its first hash reads the whole world.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The value of [`hash_world`] for this world and registry.
    pub fn hash(&mut self, world: &World, registry: &TypeRegistry) -> u64 {
        self.hash_from(None, world, registry)
    }

    /// [`hash`](Self::hash) with the changed chunks shared out between the threads of `jobs`, when
    /// they are enough for the threads to pay.
    pub fn hash_on(&mut self, jobs: &JobSystem, world: &World, registry: &TypeRegistry) -> u64 {
        self.hash_from(Some((jobs, JOBS_FROM_BYTES)), world, registry)
    }

    fn hash_from(&mut self, share: Share<'_>, world: &World, registry: &TypeRegistry) -> u64 {
        let names: Vec<&'static str> = registry.names().collect();
        let registered: Vec<_> = names
            .iter()
            .map(|name| {
                let component = registry.get(name).filter(|r| r.is_component());
                (*name, component.map(|r| r.type_id))
            })
            .collect();
        let timeline = Some(world.timeline());
        if self.timeline != timeline || self.registered != registered {
            self.clear();
        }
        self.timeline = timeline;
        self.registered = registered;

        // Keeps the partials of unchanged chunks; those of changed and gone chunks are dropped.
        let mut old = std::mem::take(&mut self.partials);
        let mut stale = Vec::new();
        let mut stale_bytes = 0;
        world.for_each_chunk_view(|chunk| {
            let key = chunk.key();
            let kept = old.remove(&key);
            if let Some(partial) = kept.filter(|partial| partial.is_current(&chunk)) {
                self.partials.insert(key, partial);
                stale.push(None);
            } else {
                stale_bytes += chunk_bytes(&chunk, registry);
                let read_from = (chunk.change_ticks().to_vec(), chunk.disabled_rows());
                stale.push(Some((key, read_from)));
            }
        });
        self.stats = HashCacheStats {
            rehashed: stale.iter().flatten().count(),
            reused: self.partials.len(),
        };
        if self.stats.rehashed != 0 {
            let of_part = |part, parts| {
                let mut scratch = Scratch::default();
                let mut sums = Vec::new();
                // The registry visits the same chunks in the same order as the pass above, and a
                // part takes every `parts`-th of them.
                let mut place = part;
                registry.for_each_chunk_of_part(world, part, parts, |entities, columns| {
                    if stale.get(place).is_some_and(Option::is_some) {
                        let of = ChunkSums::of(world, &names, entities, columns, &mut scratch);
                        sums.push((place, of));
                    }
                    place += parts;
                });
                sums
            };
            let join = |mut all: Vec<_>, more| {
                all.extend(more);
                all
            };
            let hashed = in_parts(share, stale_bytes, Vec::new(), of_part, join);
            for (place, sums) in hashed {
                if let Some((key, (change_ticks, disabled))) = stale[place].take() {
                    let partial = Partial {
                        tick: world.tick(),
                        change_ticks,
                        disabled,
                        sums,
                    };
                    self.partials.insert(key, partial);
                }
            }
        }
        let mut totals = Totals::new(names.len());
        for partial in self.partials.values() {
            totals.add(&partial.sums);
        }
        totals.finish(&names, world)
    }

    /// [`hash`](Self::hash) compared with [`hash_world`]: the cost of both, for a debug build and
    /// for a check that must not trust the cache.
    ///
    /// # Errors
    /// `ATL-CORE-0007` when they differ; the cache is cleared, so the next hash is right.
    pub fn hash_compared(&mut self, world: &World, registry: &TypeRegistry) -> Result<u64> {
        self.compared_from(None, world, registry)
    }

    /// [`hash_compared`](Self::hash_compared) on the threads of `jobs`, as
    /// [`hash_on`](Self::hash_on).
    ///
    /// # Errors
    /// As [`hash_compared`](Self::hash_compared).
    pub fn hash_compared_on(
        &mut self,
        jobs: &JobSystem,
        world: &World,
        registry: &TypeRegistry,
    ) -> Result<u64> {
        self.compared_from(Some((jobs, JOBS_FROM_BYTES)), world, registry)
    }

    fn compared_from(
        &mut self,
        share: Share<'_>,
        world: &World,
        registry: &TypeRegistry,
    ) -> Result<u64> {
        let cached = self.hash_from(share, world, registry);
        let full = hash_world_from(share, world, registry);
        if cached != full {
            self.clear();
            return Err(AtlasError::Internal(format!(
                "at tick {} the kept world hash {cached:#018x} is not the hash of the world \
                 {full:#018x}: a component changed without a change tick (an atomic, a lock or a \
                 cell written through a shared reference)",
                world.tick()
            )));
        }
        Ok(cached)
    }

    /// Forgets every chunk: the next hash reads the whole world.
    pub fn clear(&mut self) {
        self.partials.clear();
    }

    /// Chunks rehashed and reused by the last call of [`hash`](Self::hash).
    #[must_use]
    pub fn stats(&self) -> HashCacheStats {
        self.stats
    }
}

/// Computes the world hash of the given version, so a replay can verify a recording with the
/// version the recording declares.
///
/// # Errors
/// `ATL-REPLAY-0008` for a version this build cannot compute (4 and 6 are supported).
pub fn hash_world_versioned(world: &World, registry: &TypeRegistry, version: u32) -> Result<u64> {
    match version {
        4 => Ok(hash_world_v4(world, registry)),
        HASH_VERSION => Ok(hash_world(world, registry)),
        other => Err(err!(
            HASH_VERSION_MISMATCH,
            recorded = other,
            actual = HASH_VERSION
        )),
    }
}

/// A registered component type that the hash covers, with the number of entities that have it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CoveredColumn {
    /// Registered name.
    pub name: &'static str,
    /// Entities that have the component.
    pub entities: usize,
}

/// A component type present in the world but not registered, so **not part of the hash**.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnregisteredColumn {
    /// The type (the world stores no names; use it with `TypeId::of::<T>()`).
    pub type_id: TypeId,
    /// Entities that have it.
    pub entities: usize,
}

/// What the world hash sees of a world.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HashCoverage {
    /// Entities in the world.
    pub entities: usize,
    /// Registered components present, in name order.
    pub covered: Vec<CoveredColumn>,
    /// Components present but not registered: a state change there is invisible to the hash.
    pub unregistered: Vec<UnregisteredColumn>,
}

impl HashCoverage {
    /// Returns whether every component in the world is covered by the hash.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.unregistered.is_empty()
    }
}

/// Reports which components the world hash covers and which it cannot see (present in the world,
/// not registered in `registry`). The hash covers only registered components by design; this is
/// the check that surfaces the rest.
#[must_use]
pub fn hash_coverage(world: &World, registry: &TypeRegistry) -> HashCoverage {
    let mut entities = 0;
    let mut covered: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut unregistered: BTreeMap<TypeId, usize> = BTreeMap::new();
    world.for_each_chunk_view(|view| {
        let rows = view.entities().len();
        entities += rows;
        for &id in view.type_ids() {
            let is_component = registry
                .get_by_type_id(id)
                .filter(|r| r.is_component())
                .map(|r| r.info.name);
            match is_component {
                Some(name) => *covered.entry(name).or_default() += rows,
                None => *unregistered.entry(id).or_default() += rows,
            }
        }
    });
    HashCoverage {
        entities,
        covered: covered
            .into_iter()
            .map(|(name, entities)| CoveredColumn { name, entities })
            .collect(),
        unregistered: unregistered
            .into_iter()
            .map(|(type_id, entities)| UnregisteredColumn { type_id, entities })
            .collect(),
    }
}

#[cfg(test)]
#[path = "world_hash_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "world_hash_jobs_tests.rs"]
mod jobs_tests;

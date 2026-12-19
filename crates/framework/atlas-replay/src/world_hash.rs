// fixed-constants: definition of the world hash version 5
//! World hash version 5: typed columns.
//!
//! The format (reproduced independently by `reference/world_hash_v5.py`):
//!
//! 1. Every entity has a key `(index << 32) | generation`; `k = finalize(key)`.
//! 2. **Entity column**: each entity contributes `k`.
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
//! 5. The result is the version 2 `StateHasher` over: the version number (5), the entity column
//!    (count, sum, spread), the number of non-empty columns and, for each in name order, its type
//!    id, count, sum and spread.
//!
//! Step 3 is a fold of associative, commutative sums, so the sums of one chunk can be kept and
//! added again: [`HashCache`] does that for the chunks that did not change and shares step 5 with
//! [`hash_world`], which makes its result the same value (module page, "Merkle layer").

use std::any::TypeId;
use std::collections::BTreeMap;

use atlas_core::{err, AtlasError, Result};
use atlas_ecs::{ChunkKey, ChunkView, Entity, Timeline, World};
use atlas_math::fnv1a64;
use atlas_reflect::{ChunkColumn, TypeRegistry};

use crate::errors::{HASH_TYPE_ID_COLLISION, HASH_VERSION_MISMATCH};
use crate::hash::{finalize, hash_world_v4, FastDigest, MIX};
use crate::StateHasher;

/// The version of the world hash this module computes, stored in `Recording::hash_version`.
pub const HASH_VERSION: u32 = 5;

/// Mixed into the contribution of a disabled component ("disabled" in ASCII).
const DISABLED: u64 = 0x6469_7361_626C_6564;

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

impl ChunkSums {
    /// Steps 1 to 4 for one chunk; `keys` is scratch memory.
    fn of(
        names: &[&'static str],
        entities: &[Entity],
        columns: &[ChunkColumn<'_>],
        keys: &mut Vec<u64>,
    ) -> Self {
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
        for &k in keys.iter() {
            sums.entities.add(k);
        }
        for column in columns {
            let Ok(slot) = names.binary_search(&column.name) else {
                continue;
            };
            let id = type_id_of(column.name);
            let mut target = Column::default();
            for (row, &k) in keys.iter().enumerate() {
                if let Some(component) = column.get(row) {
                    let mut digest = FastDigest { state: id };
                    component.visit(&mut digest);
                    let mut z = digest.state.wrapping_add(k);
                    if !column.is_enabled(row) {
                        z ^= DISABLED;
                    }
                    target.add(finalize(z));
                }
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

    /// Step 5.
    fn finish(&self, names: &[&'static str]) -> u64 {
        let mut hasher = StateHasher::new();
        hasher.write_u64(u64::from(HASH_VERSION));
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

/// Returns the hash of a world's state in the format of **world hash version 5** (typed
/// columns, see the module documentation): one order-independent column per registered component
/// type plus the column of entity identities. It does not depend on how entities are stored
/// (archetypes, chunks, rows, creation order) nor on threads. Only **registered** components
/// count; [`hash_coverage`] reports what is left out. It does not check for type id collisions:
/// call [`check_hash_registry`] once.
#[must_use]
pub fn hash_world(world: &World, registry: &TypeRegistry) -> u64 {
    let names: Vec<&'static str> = registry.names().collect();
    let mut totals = Totals::new(names.len());
    let mut keys = Vec::new();
    registry.for_each_chunk(world, |entities, columns| {
        totals.add(&ChunkSums::of(&names, entities, columns, &mut keys));
    });
    totals.finish(&names)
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
        world.for_each_chunk_view(|chunk| {
            let key = chunk.key();
            match old
                .remove(&key)
                .filter(|partial| partial.is_current(&chunk))
            {
                Some(partial) => {
                    self.partials.insert(key, partial);
                    stale.push(None);
                }
                None => stale.push(Some((
                    key,
                    chunk.change_ticks().to_vec(),
                    chunk.disabled_rows(),
                ))),
            }
        });
        self.stats = HashCacheStats {
            rehashed: stale.iter().flatten().count(),
            reused: self.partials.len(),
        };
        if self.stats.rehashed != 0 {
            let mut keys = Vec::new();
            let mut stale = stale.into_iter();
            // The registry visits the same chunks in the same order as the pass above.
            registry.for_each_chunk(world, |entities, columns| {
                if let Some((key, change_ticks, disabled)) = stale.next().flatten() {
                    let partial = Partial {
                        tick: world.tick(),
                        change_ticks,
                        disabled,
                        sums: ChunkSums::of(&names, entities, columns, &mut keys),
                    };
                    self.partials.insert(key, partial);
                }
            });
        }
        let mut totals = Totals::new(names.len());
        for partial in self.partials.values() {
            totals.add(&partial.sums);
        }
        totals.finish(&names)
    }

    /// [`hash`](Self::hash) compared with [`hash_world`]: the cost of both, for a debug build and
    /// for a check that must not trust the cache.
    ///
    /// # Errors
    /// `ATL-CORE-0007` when they differ; the cache is cleared, so the next hash is right.
    pub fn hash_compared(&mut self, world: &World, registry: &TypeRegistry) -> Result<u64> {
        let cached = self.hash(world, registry);
        let full = hash_world(world, registry);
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
/// `ATL-REPLAY-0008` for a version this build cannot compute (4 and 5 are supported).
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

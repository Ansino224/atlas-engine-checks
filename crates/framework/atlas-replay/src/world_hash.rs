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
//! Extension point for an incremental (Merkle) layer: step 3 already is a per-chunk fold of
//! associative, commutative sums, so a per-chunk partial `(count, sum, spread)` per column can be
//! cached against the chunk's change tick and re-summed without touching unchanged chunks; the
//! final step then does not change, which keeps the incremental result equal to this full one
//! (see the module page, "Merkle layer").

use std::any::TypeId;
use std::collections::BTreeMap;

use atlas_core::{err, Result};
use atlas_ecs::World;
use atlas_math::fnv1a64;
use atlas_reflect::TypeRegistry;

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
    let mut columns = vec![Column::default(); names.len()];
    let mut entities = Column::default();
    let mut keys: Vec<u64> = Vec::new();
    registry.for_each_chunk(world, |chunk_entities, chunk_columns| {
        keys.clear();
        keys.extend(
            chunk_entities
                .iter()
                .map(|e| finalize((u64::from(e.index()) << 32) + u64::from(e.generation()))),
        );
        for &k in &keys {
            entities.add(k);
        }
        for column in chunk_columns {
            let Ok(slot) = names.binary_search(&column.name) else {
                continue;
            };
            let id = type_id_of(column.name);
            let target = &mut columns[slot];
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
        }
    });
    let mut hasher = StateHasher::new();
    hasher.write_u64(u64::from(HASH_VERSION));
    for value in [entities.count, entities.sum, entities.spread] {
        hasher.write_u64(value);
    }
    hasher.write_u64(columns.iter().filter(|c| c.count > 0).count() as u64);
    for (name, column) in names.iter().zip(&columns).filter(|(_, c)| c.count > 0) {
        for value in [type_id_of(name), column.count, column.sum, column.spread] {
            hasher.write_u64(value);
        }
    }
    hasher.finish()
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

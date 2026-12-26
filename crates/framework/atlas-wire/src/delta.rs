//! Delta between two snapshots: what changed from a base tick to a later one.
//!
//! A delta applies only to the snapshot it was computed from (same schema, same tick). Applying
//! the delta chain reproduces every snapshot exactly, which is what networking, journals and
//! incremental saves need.

use std::collections::{BTreeMap, BTreeSet};

use atlas_core::{err, Result};
use atlas_ecs::{AllocatorState, SimLod};
use atlas_reflect::Value;

use crate::codec::{begin_list, begin_struct, check_size, put_name, put_uint, room, write_value};
use crate::errors::{DELTA_MISMATCH, SCHEMA_MISMATCH};
use crate::snapshot::{
    allocator_from_value, allocator_to_value, components_from, entity_from_value, entity_to_value,
    invalid, list, lod_from, names_from, names_to_value, periods_from, periods_to_value, small,
    uint, write_allocator, write_entity, write_names, write_periods, EntitySnapshot, ENTITY_DEPTH,
    PART_DEPTH, VALUE_DEPTH,
};
use crate::{decode, encode, Limits, Snapshot};

/// Changes to one entity that exists in both snapshots.
#[derive(Clone, Debug, PartialEq)]
pub struct EntityChange {
    /// Slot index.
    pub index: u32,
    /// Slot generation.
    pub generation: u32,
    /// New level of detail, if it changed.
    pub lod: Option<SimLod>,
    /// Components added or changed, with their new values.
    pub set: Vec<(String, Value)>,
    /// Names of the components removed.
    pub removed: Vec<String>,
    /// The new list of disabled components, if it changed.
    pub disabled: Option<Vec<String>>,
}

/// Difference between a base snapshot and a later one.
#[derive(Clone, Debug, PartialEq)]
pub struct Delta {
    /// Schema hash both snapshots share.
    pub schema: u64,
    /// Tick of the snapshot the delta applies to.
    pub base_tick: u64,
    /// Tick of the snapshot the delta produces.
    pub tick: u64,
    /// The new periods of the levels of detail, only when one changed.
    pub periods: Option<[u32; SimLod::COUNT]>,
    /// New allocator state, only when it changed (spawns or despawns happened).
    pub allocator: Option<AllocatorState>,
    /// Entities that no longer exist, as `(index, generation)`.
    pub removed: Vec<(u32, u32)>,
    /// Entities that did not exist in the base, complete.
    pub added: Vec<EntitySnapshot>,
    /// Entities that changed.
    pub changed: Vec<EntityChange>,
}

type Key = (u32, u32);

fn key(e: &EntitySnapshot) -> Key {
    (e.index, e.generation)
}

fn mismatch(reason: &str) -> atlas_core::AtlasError {
    err!(DELTA_MISMATCH, reason = reason)
}

/// Canonical bytes of a value: equal values (including `NaN`) give equal bytes.
fn same(a: &Value, b: &Value) -> bool {
    match (encode(a), encode(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

fn diff_entity(base: &EntitySnapshot, new: &EntitySnapshot) -> Option<EntityChange> {
    let before: BTreeMap<&str, &Value> = base
        .components
        .iter()
        .map(|(n, v)| (n.as_str(), v))
        .collect();
    let mut set = Vec::new();
    for (name, value) in &new.components {
        if before
            .get(name.as_str())
            .is_none_or(|old| !same(old, value))
        {
            set.push((name.clone(), value.clone()));
        }
    }
    let kept: BTreeSet<&str> = new.components.iter().map(|(n, _)| n.as_str()).collect();
    let removed: Vec<String> = base
        .components
        .iter()
        .filter(|(n, _)| !kept.contains(n.as_str()))
        .map(|(n, _)| n.clone())
        .collect();
    let lod = (base.lod != new.lod).then_some(new.lod);
    let disabled = (base.disabled != new.disabled).then(|| new.disabled.clone());
    (lod.is_some() || !set.is_empty() || !removed.is_empty() || disabled.is_some()).then_some(
        EntityChange {
            index: new.index,
            generation: new.generation,
            lod,
            set,
            removed,
            disabled,
        },
    )
}

/// Bytes reserved per changed entity before writing: a change of one small component
/// takes about 80, so most deltas are written without the buffer growing.
const ENTRY_GUESS: usize = 96; // fixed: first reservation only, the buffer still grows past it

/// One change as `to_value` lists it.
fn write_change(c: &EntityChange, out: &mut Vec<u8>, limits: &Limits) -> Result<()> {
    let fields = 4 + usize::from(c.lod.is_some()) + usize::from(c.disabled.is_some());
    begin_struct(fields, out, ENTITY_DEPTH, limits)?;
    put_name("index", out);
    put_uint(u64::from(c.index), out);
    put_name("generation", out);
    put_uint(u64::from(c.generation), out);
    if let Some(lod) = c.lod {
        put_name("lod", out);
        put_uint(lod.index() as u64, out);
    }
    put_name("set", out);
    begin_struct(c.set.len(), out, PART_DEPTH, limits)?;
    for (name, value) in &c.set {
        put_name(name, out);
        write_value(value, out, VALUE_DEPTH, limits)?;
    }
    put_name("removed", out);
    write_names(&c.removed, out, limits)?;
    if let Some(disabled) = &c.disabled {
        put_name("disabled", out);
        write_names(disabled, out, limits)?;
    }
    Ok(())
}

impl Delta {
    /// Computes the delta from `base` to `new`.
    ///
    /// # Errors
    /// `ATL-WIRE-0009` if the snapshots were made with different schemas.
    pub fn between(base: &Snapshot, new: &Snapshot) -> Result<Self> {
        if base.schema != new.schema {
            return Err(err!(
                SCHEMA_MISMATCH,
                found = format!("{:016x}", new.schema),
                expected = format!("{:016x}", base.schema)
            ));
        }
        let mut removed = Vec::new();
        let mut added = Vec::new();
        let mut changed = Vec::new();
        let (mut i, mut j) = (0, 0);
        while i < base.entities.len() || j < new.entities.len() {
            match (base.entities.get(i), new.entities.get(j)) {
                (Some(old), Some(now)) if key(old) == key(now) => {
                    changed.extend(diff_entity(old, now));
                    i += 1;
                    j += 1;
                }
                (Some(old), Some(now)) if key(old) < key(now) => {
                    removed.push(key(old));
                    i += 1;
                }
                (Some(old), None) => {
                    removed.push(key(old));
                    i += 1;
                }
                (_, Some(now)) => {
                    added.push(now.clone());
                    j += 1;
                }
                (None, None) => break,
            }
        }
        Ok(Self {
            schema: base.schema,
            base_tick: base.tick,
            tick: new.tick,
            periods: (base.periods != new.periods).then_some(new.periods),
            allocator: (base.allocator != new.allocator).then(|| new.allocator.clone()),
            removed,
            added,
            changed,
        })
    }

    /// Applies the delta to the snapshot it was computed from.
    ///
    /// # Errors
    /// `ATL-WIRE-0009` on another schema; `ATL-WIRE-0010` if the base tick differs or the delta
    /// refers to entities the base does not have (or adds ones it already has).
    pub fn apply(&self, base: &Snapshot) -> Result<Snapshot> {
        if base.schema != self.schema {
            return Err(err!(
                SCHEMA_MISMATCH,
                found = format!("{:016x}", self.schema),
                expected = format!("{:016x}", base.schema)
            ));
        }
        if base.tick != self.base_tick {
            return Err(mismatch("the base snapshot is at a different tick"));
        }
        let mut entities: BTreeMap<Key, EntitySnapshot> =
            base.entities.iter().map(|e| (key(e), e.clone())).collect();
        for k in &self.removed {
            entities
                .remove(k)
                .ok_or_else(|| mismatch("it removes an entity the base does not have"))?;
        }
        for change in &self.changed {
            let entity = entities
                .get_mut(&(change.index, change.generation))
                .ok_or_else(|| mismatch("it changes an entity the base does not have"))?;
            if let Some(lod) = change.lod {
                entity.lod = lod;
            }
            entity
                .components
                .retain(|(name, _)| !change.removed.contains(name));
            for (name, value) in &change.set {
                match entity.components.iter_mut().find(|(n, _)| n == name) {
                    Some(slot) => slot.1 = value.clone(),
                    None => entity.components.push((name.clone(), value.clone())),
                }
            }
            entity.components.sort_by(|a, b| a.0.cmp(&b.0));
            if let Some(disabled) = &change.disabled {
                entity.disabled.clone_from(disabled);
            }
        }
        for e in &self.added {
            if entities.insert(key(e), e.clone()).is_some() {
                return Err(mismatch("it adds an entity the base already has"));
            }
        }
        Ok(Snapshot {
            tick: self.tick,
            schema: self.schema,
            periods: self.periods.unwrap_or(base.periods),
            allocator: self
                .allocator
                .clone()
                .unwrap_or_else(|| base.allocator.clone()),
            entities: entities.into_values().collect(),
        })
    }

    /// Representation as a dynamic value.
    #[must_use]
    pub fn to_value(&self) -> Value {
        let pairs = |items: &[Key]| {
            Value::List(
                items
                    .iter()
                    .flat_map(|(i, g)| [Value::UInt(u64::from(*i)), Value::UInt(u64::from(*g))])
                    .collect(),
            )
        };
        let changed = self
            .changed
            .iter()
            .map(|c| {
                let mut fields = vec![
                    ("index".to_owned(), Value::UInt(u64::from(c.index))),
                    (
                        "generation".to_owned(),
                        Value::UInt(u64::from(c.generation)),
                    ),
                ];
                if let Some(lod) = c.lod {
                    fields.push(("lod".to_owned(), Value::UInt(lod.index() as u64)));
                }
                fields.push(("set".to_owned(), Value::Struct(c.set.clone())));
                fields.push(("removed".to_owned(), names_to_value(&c.removed)));
                if let Some(disabled) = &c.disabled {
                    fields.push(("disabled".to_owned(), names_to_value(disabled)));
                }
                Value::Struct(fields)
            })
            .collect();
        let mut fields = vec![
            ("schema".to_owned(), Value::UInt(self.schema)),
            ("base_tick".to_owned(), Value::UInt(self.base_tick)),
            ("tick".to_owned(), Value::UInt(self.tick)),
        ];
        if let Some(periods) = &self.periods {
            fields.push(("periods".to_owned(), periods_to_value(periods)));
        }
        if let Some(allocator) = &self.allocator {
            fields.push(("allocator".to_owned(), allocator_to_value(allocator)));
        }
        fields.push(("removed".to_owned(), pairs(&self.removed)));
        fields.push((
            "added".to_owned(),
            Value::List(self.added.iter().map(entity_to_value).collect()),
        ));
        fields.push(("changed".to_owned(), Value::List(changed)));
        Value::Struct(fields)
    }

    /// Reads the representation of [`Delta::to_value`], checking its shape.
    ///
    /// # Errors
    /// `ATL-WIRE-0008` if a field is missing or has another type.
    pub fn from_value(value: &Value) -> Result<Self> {
        let numbers = list(value.field("removed"), "removed")?;
        if numbers.len() % 2 != 0 {
            return Err(invalid("`removed` must hold index and generation pairs"));
        }
        let removed = numbers
            .chunks_exact(2)
            .map(|pair| {
                Ok((
                    small(pair.first(), "removed")?,
                    small(pair.get(1), "removed")?,
                ))
            })
            .collect::<Result<Vec<Key>>>()?;
        let changed = list(value.field("changed"), "changed")?
            .iter()
            .map(|item| {
                let names = names_from(item.field("removed"), "removed")?;
                Ok(EntityChange {
                    index: small(item.field("index"), "index")?,
                    generation: small(item.field("generation"), "generation")?,
                    lod: item.field("lod").map(|v| lod_from(Some(v))).transpose()?,
                    set: components_from(item.field("set"), "set")?,
                    removed: names,
                    disabled: item
                        .field("disabled")
                        .map(|v| names_from(Some(v), "disabled"))
                        .transpose()?,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            schema: uint(value.field("schema"), "schema")?,
            base_tick: uint(value.field("base_tick"), "base_tick")?,
            tick: uint(value.field("tick"), "tick")?,
            periods: value.field("periods").map(periods_from).transpose()?,
            allocator: value
                .field("allocator")
                .map(allocator_from_value)
                .transpose()?,
            removed,
            added: list(value.field("added"), "added")?
                .iter()
                .map(entity_from_value)
                .collect::<Result<_>>()?,
            changed,
        })
    }

    /// Encodes the delta in the canonical format, with the default [`Limits`].
    ///
    /// # Errors
    /// `ATL-WIRE-0005` if a value is nested too deeply or the message is too large.
    pub fn encode(&self) -> Result<Vec<u8>> {
        self.encode_with(&Limits::default())
    }

    /// Encodes the delta respecting `limits`. The bytes are those of
    /// `encode_with(&self.to_value(), limits)`, written straight from the delta (TG-4: no value
    /// tree, no owned key per field).
    ///
    /// # Errors
    /// `ATL-WIRE-0005` if the depth or the size is exceeded.
    pub fn encode_with(&self, limits: &Limits) -> Result<Vec<u8>> {
        let out = &mut Vec::with_capacity(room(self.changed.len(), ENTRY_GUESS));
        // The depths are those `write_value` gives the tree of `to_value`: the delta at 0, its
        // fields at 1, an entity or a change at 2, their parts at 3, a component value at 4.
        let fields =
            6 + usize::from(self.periods.is_some()) + usize::from(self.allocator.is_some());
        begin_struct(fields, out, 0, limits)?;
        put_name("schema", out);
        put_uint(self.schema, out);
        put_name("base_tick", out);
        put_uint(self.base_tick, out);
        put_name("tick", out);
        put_uint(self.tick, out);
        if let Some(periods) = &self.periods {
            write_periods(periods, out, limits)?;
        }
        if let Some(allocator) = &self.allocator {
            put_name("allocator", out);
            write_allocator(allocator, out, limits)?;
        }
        put_name("removed", out);
        begin_list(self.removed.len() * 2, out, 1, limits)?;
        for (index, generation) in &self.removed {
            put_uint(u64::from(*index), out);
            put_uint(u64::from(*generation), out);
        }
        put_name("added", out);
        begin_list(self.added.len(), out, 1, limits)?;
        for e in &self.added {
            write_entity(e, out, limits)?;
        }
        put_name("changed", out);
        begin_list(self.changed.len(), out, 1, limits)?;
        for c in &self.changed {
            write_change(c, out, limits)?;
        }
        check_size(out.len(), limits)?;
        Ok(std::mem::take(out))
    }

    /// Decodes a delta.
    ///
    /// # Errors
    /// Those of [`decode`], and `ATL-WIRE-0008` if the shape is not that of a delta.
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        Self::from_value(&decode(bytes)?)
    }
}

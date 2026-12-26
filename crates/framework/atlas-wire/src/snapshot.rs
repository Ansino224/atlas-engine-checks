//! World snapshot: the complete state of the entities and of their components **registered** in
//! reflection, plus the identifier allocator state, to rebuild an identical world (same
//! identifiers and same slot reuse).
//!
//! A snapshot is a [`Value`] and is encoded with the canonical `atlas-wire` format: the same world
//! always produces the same bytes.

use atlas_core::{err, Result};
use atlas_ecs::{AllocatorState, Entity, LevelWriter, SimLod, World};
use atlas_jobs::JobSystem;
use atlas_reflect::{Reflect, TypeRegistry, Value};

use crate::codec::{
    begin_list, begin_struct, check_size, put_bool, put_name, put_str, put_uint, room, write_value,
    SinkWriter,
};
use crate::errors::{INVALID_SNAPSHOT, SCHEMA_MISMATCH};
use crate::schema::schema_hash;
use crate::{decode_with, Limits};

/// An entity with its registered components.
#[derive(Clone, Debug, PartialEq)]
pub struct EntitySnapshot {
    /// Slot index.
    pub index: u32,
    /// Slot generation.
    pub generation: u32,
    /// Simulation level of detail.
    pub lod: SimLod,
    /// Components `(type name, value)`, sorted by name.
    pub components: Vec<(String, Value)>,
    /// Names of the components that are disabled (`World::set_enabled`), sorted. Written only
    /// when not empty, so a world without disabled components keeps its bytes.
    pub disabled: Vec<String>,
}

/// Complete state of a world at a tick.
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    /// World tick.
    pub tick: u64,
    /// Hash of the type schema the snapshot was made with ([`schema_hash`]).
    pub schema: u64,
    /// The period of each level of detail, in steps ([`World::lod_periods`]). Written only when
    /// they are not the default ones, which a snapshot without them has.
    pub periods: [u32; SimLod::COUNT],
    /// Identifier allocator state.
    pub allocator: AllocatorState,
    /// Live entities, sorted by identifier.
    pub entities: Vec<EntitySnapshot>,
}

pub(crate) fn invalid(reason: &str) -> atlas_core::AtlasError {
    err!(INVALID_SNAPSHOT, reason = reason)
}

pub(crate) fn uint(value: Option<&Value>, what: &str) -> Result<u64> {
    match value {
        Some(Value::UInt(u)) => Ok(*u),
        _ => Err(invalid(&format!("`{what}` must be an unsigned integer"))),
    }
}

pub(crate) fn small(value: Option<&Value>, what: &str) -> Result<u32> {
    u32::try_from(uint(value, what)?).map_err(|_| invalid(&format!("`{what}` is too large")))
}

pub(crate) fn list<'a>(value: Option<&'a Value>, what: &str) -> Result<&'a [Value]> {
    match value {
        Some(Value::List(items)) => Ok(items),
        _ => Err(invalid(&format!("`{what}` must be a list"))),
    }
}

pub(crate) fn lod_from(value: Option<&Value>) -> Result<SimLod> {
    usize::try_from(uint(value, "lod")?)
        .ok()
        .and_then(|i| SimLod::ALL.get(i).copied())
        .ok_or_else(|| invalid("unknown level of detail"))
}

pub(crate) fn periods_to_value(periods: &[u32; SimLod::COUNT]) -> Value {
    Value::List(periods.iter().map(|p| Value::UInt(u64::from(*p))).collect())
}

pub(crate) fn periods_from(value: &Value) -> Result<[u32; SimLod::COUNT]> {
    list(Some(value), "periods")?
        .iter()
        .map(|p| small(Some(p), "periods"))
        .collect::<Result<Vec<_>>>()?
        .try_into()
        .map_err(|_| invalid("`periods` must have one number for each level"))
}

pub(crate) fn components_from(value: Option<&Value>, what: &str) -> Result<Vec<(String, Value)>> {
    match value {
        Some(Value::Struct(fields)) => Ok(fields.clone()),
        _ => Err(invalid(&format!("`{what}` must be a struct"))),
    }
}

pub(crate) fn names_to_value(names: &[String]) -> Value {
    Value::List(names.iter().map(|n| Value::Str(n.clone())).collect())
}

pub(crate) fn names_from(value: Option<&Value>, what: &str) -> Result<Vec<String>> {
    list(value, what)?
        .iter()
        .map(|n| match n {
            Value::Str(s) => Ok(s.clone()),
            _ => Err(invalid(&format!("`{what}` must contain names"))),
        })
        .collect()
}

pub(crate) fn entity_to_value(e: &EntitySnapshot) -> Value {
    let mut fields = vec![
        ("index".into(), Value::UInt(u64::from(e.index))),
        ("generation".into(), Value::UInt(u64::from(e.generation))),
        ("lod".into(), Value::UInt(e.lod.index() as u64)),
        ("components".into(), Value::Struct(e.components.clone())),
    ];
    if !e.disabled.is_empty() {
        fields.push(("disabled".into(), names_to_value(&e.disabled)));
    }
    Value::Struct(fields)
}

pub(crate) fn entity_from_value(item: &Value) -> Result<EntitySnapshot> {
    Ok(EntitySnapshot {
        index: small(item.field("index"), "index")?,
        generation: small(item.field("generation"), "generation")?,
        lod: lod_from(item.field("lod"))?,
        components: components_from(item.field("components"), "components")?,
        disabled: match item.field("disabled") {
            Some(names) => names_from(Some(names), "disabled")?,
            None => Vec::new(),
        },
    })
}

pub(crate) fn allocator_to_value(a: &AllocatorState) -> Value {
    let uints =
        |items: &[u32]| Value::List(items.iter().map(|v| Value::UInt(u64::from(*v))).collect());
    Value::Struct(vec![
        ("generations".into(), uints(&a.generations)),
        (
            "alive".into(),
            Value::List(a.alive.iter().map(|v| Value::Bool(*v)).collect()),
        ),
        ("free".into(), uints(&a.free)),
    ])
}

pub(crate) fn allocator_from_value(value: &Value) -> Result<AllocatorState> {
    let numbers = |name: &str| -> Result<Vec<u32>> {
        list(value.field(name), name)?
            .iter()
            .map(|v| small(Some(v), name))
            .collect()
    };
    let alive = list(value.field("alive"), "alive")?
        .iter()
        .map(|v| match v {
            Value::Bool(b) => Ok(*b),
            _ => Err(invalid("`alive` must contain booleans")),
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(AllocatorState {
        generations: numbers("generations")?,
        alive,
        free: numbers("free")?,
    })
}

impl Snapshot {
    /// Captures the world. Only the components registered in `registry` are included.
    #[must_use]
    pub fn capture(world: &World, registry: &TypeRegistry) -> Self {
        atlas_profile::zone!("wire.snapshot_capture");
        let mut ids: Vec<Entity> = world.iter_entities().collect();
        ids.sort_unstable();
        let entities = ids
            .into_iter()
            .map(|entity| {
                let mut components = Vec::new();
                let mut disabled = Vec::new();
                registry.for_each_component(world, entity, |name, value| {
                    components.push((name.to_owned(), value.to_value()));
                    if matches!(
                        registry.is_component_enabled(world, entity, name),
                        Ok(false)
                    ) {
                        disabled.push(name.to_owned());
                    }
                });
                EntitySnapshot {
                    index: entity.index(),
                    generation: entity.generation(),
                    lod: world.lod_of(entity).unwrap_or(SimLod::Active),
                    components,
                    disabled,
                }
            })
            .collect();
        Self {
            tick: world.tick(),
            schema: schema_hash(registry),
            periods: world.lod_periods(),
            allocator: world.allocator_state(),
            entities,
        }
    }

    /// Rebuilds a world identical to the captured one.
    ///
    /// # Errors
    /// `ATL-WIRE-0009` if the registry's schema differs from the snapshot's; `ATL-WIRE-0008` if
    /// the entities do not match the identifier allocator state (repeated, dead or missing); the
    /// reflection error if a component is not registered or its value does not fit; the
    /// `atlas-ecs` error if the allocator state is inconsistent or a level cannot have its period.
    pub fn restore(&self, registry: &TypeRegistry) -> Result<World> {
        atlas_profile::zone!("wire.snapshot_restore");
        let expected = schema_hash(registry);
        if self.schema != expected {
            return Err(err!(
                SCHEMA_MISMATCH,
                found = format!("{:016x}", self.schema),
                expected = format!("{expected:016x}")
            ));
        }
        let mut world = World::new();
        world.set_tick(self.tick);
        // Before the entities: the turn of each comes from the period of its level.
        for (lod, period) in SimLod::ALL.into_iter().zip(self.periods) {
            world.set_lod_period(lod, period)?;
        }
        // In index order, one generation per index: a binary search per entity (AP-27: a
        // linear find per entity was quadratic).
        let placed = world.restore_allocator(self.allocator.clone())?;
        let mut seen = vec![false; placed.len()];
        for snap in &self.entities {
            let at = placed
                .binary_search_by_key(&(snap.index, snap.generation), |e| {
                    (e.index(), e.generation())
                })
                .map_err(|_| invalid("an entity is not alive in the identifier state"))?;
            if std::mem::replace(&mut seen[at], true) {
                return Err(invalid("an entity appears twice"));
            }
            let entity = placed[at];
            for (name, value) in &snap.components {
                registry.add_component_default(&mut world, entity, name)?;
                registry.apply_component(&mut world, entity, name, value)?;
            }
            for name in &snap.disabled {
                registry.set_component_enabled(&mut world, entity, name, false)?;
            }
            if snap.lod != SimLod::Active {
                world.set_lod(&LevelWriter::claim(), entity, snap.lod);
            }
        }
        if seen.contains(&false) {
            return Err(invalid("a live entity is missing from the snapshot"));
        }
        Ok(world)
    }

    /// Representation as a dynamic value.
    #[must_use]
    pub fn to_value(&self) -> Value {
        let mut fields = vec![
            ("tick".into(), Value::UInt(self.tick)),
            ("schema".into(), Value::UInt(self.schema)),
        ];
        if self.periods != SimLod::default_periods() {
            fields.push(("periods".into(), periods_to_value(&self.periods)));
        }
        fields.push(("allocator".into(), allocator_to_value(&self.allocator)));
        fields.push((
            "entities".into(),
            Value::List(self.entities.iter().map(entity_to_value).collect()),
        ));
        Value::Struct(fields)
    }

    /// Reads the representation of [`Snapshot::to_value`], checking its shape.
    ///
    /// # Errors
    /// `ATL-WIRE-0008` if a field is missing or has another type.
    pub fn from_value(value: &Value) -> Result<Self> {
        let allocator = value
            .field("allocator")
            .ok_or_else(|| invalid("`allocator` is missing"))?;
        Ok(Self {
            tick: uint(value.field("tick"), "tick")?,
            schema: uint(value.field("schema"), "schema")?,
            periods: match value.field("periods") {
                Some(periods) => periods_from(periods)?,
                None => SimLod::default_periods(),
            },
            allocator: allocator_from_value(allocator)?,
            entities: list(value.field("entities"), "entities")?
                .iter()
                .map(entity_from_value)
                .collect::<Result<_>>()?,
        })
    }

    /// Encodes the snapshot in the canonical format, with the default [`Limits`] (which refuse a
    /// snapshot over 64 MB: a world of 1 000 000 entities needs [`Snapshot::encode_with`]).
    ///
    /// # Errors
    /// `ATL-WIRE-0005` if a value is nested too deeply or the message is too large.
    pub fn encode(&self) -> Result<Vec<u8>> {
        self.encode_with(&Limits::default())
    }

    /// Encodes the snapshot respecting `limits`. The bytes are those of
    /// `encode_with(&self.to_value(), limits)`, written without building the value tree.
    ///
    /// # Errors
    /// `ATL-WIRE-0005` if the depth or the size is exceeded.
    pub fn encode_with(&self, limits: &Limits) -> Result<Vec<u8>> {
        atlas_profile::zone!("wire.snapshot_encode");
        let mut out = Vec::new();
        write_head(
            self.tick,
            self.schema,
            &self.periods,
            &self.allocator,
            self.entities.len(),
            &mut out,
            limits,
        )?;
        for e in &self.entities {
            write_entity(e, &mut out, limits)?;
        }
        check_size(out.len(), limits)?;
        Ok(out)
    }

    /// Encodes the world's snapshot straight from the world: the bytes of
    /// `Snapshot::capture(world, registry).encode_with(limits)`, without the snapshot or a value
    /// tree, on the calling thread.
    ///
    /// # Errors
    /// `ATL-WIRE-0005` if the depth or the size is exceeded.
    pub fn encode_world(
        world: &World,
        registry: &TypeRegistry,
        limits: &Limits,
    ) -> Result<Vec<u8>> {
        encode_world_in(None, world, registry, limits)
    }

    /// Like [`Snapshot::encode_world`], with ranges of identifiers encoded on the threads of
    /// `jobs` into buffers of their own and joined in identifier order: the bytes are the same on
    /// any number of threads.
    ///
    /// # Errors
    /// As [`Snapshot::encode_world`].
    pub fn encode_world_on(
        jobs: &JobSystem,
        world: &World,
        registry: &TypeRegistry,
        limits: &Limits,
    ) -> Result<Vec<u8>> {
        encode_world_in(Some(jobs), world, registry, limits)
    }

    /// Decodes a snapshot with the default [`Limits`].
    ///
    /// # Errors
    /// Those of [`crate::decode`], and `ATL-WIRE-0008` if the shape is not that of a snapshot.
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        Self::decode_with(bytes, &Limits::default())
    }

    /// Decodes a snapshot respecting `limits`.
    ///
    /// # Errors
    /// As [`Snapshot::decode`].
    pub fn decode_with(bytes: &[u8], limits: &Limits) -> Result<Self> {
        atlas_profile::zone!(
            "wire.snapshot_decode",
            Self::from_value(&decode_with(bytes, limits)?)
        )
    }
}

// The direct writer of a snapshot. The depths are those `write_value` gives the value tree of
// `Snapshot::to_value`: the snapshot struct at 0, its allocator and entity list at 1, an entity
// at 2, its component struct and disabled list at 3, a component value at 4.

/// Depth of an entity's struct in a snapshot and in a delta.
pub(crate) const ENTITY_DEPTH: usize = 2; // fixed: snapshot struct, then entity list, then entity
/// Depth of the parts of an entity or a change: its component struct and its lists of names.
pub(crate) const PART_DEPTH: usize = 3; // fixed: one below the entity
/// Depth of a component's value.
pub(crate) const VALUE_DEPTH: usize = 4; // fixed: one below the component struct

/// A list of names, a part of an entity or a change.
pub(crate) fn write_names(names: &[String], out: &mut Vec<u8>, limits: &Limits) -> Result<()> {
    begin_list(names.len(), out, PART_DEPTH, limits)?;
    for name in names {
        put_str(name, out);
    }
    Ok(())
}

/// The periods of the levels, a field of a snapshot and of a delta.
pub(crate) fn write_periods(
    periods: &[u32; SimLod::COUNT],
    out: &mut Vec<u8>,
    limits: &Limits,
) -> Result<()> {
    put_name("periods", out);
    begin_list(periods.len(), out, 1, limits)?;
    for period in periods {
        put_uint(u64::from(*period), out);
    }
    Ok(())
}

pub(crate) fn write_allocator(
    a: &AllocatorState,
    out: &mut Vec<u8>,
    limits: &Limits,
) -> Result<()> {
    begin_struct(3, out, 1, limits)?;
    // A slot takes 3 bytes, a generation under 128 and its flag: a million-slot state fits.
    out.reserve(room(a.generations.len(), 3));
    put_name("generations", out);
    begin_list(a.generations.len(), out, 2, limits)?;
    for g in &a.generations {
        put_uint(u64::from(*g), out);
    }
    put_name("alive", out);
    begin_list(a.alive.len(), out, 2, limits)?;
    for alive in &a.alive {
        put_bool(*alive, out);
    }
    put_name("free", out);
    begin_list(a.free.len(), out, 2, limits)?;
    for f in &a.free {
        put_uint(u64::from(*f), out);
    }
    Ok(())
}

/// The fields of an entity before its components: struct head, index, generation, level.
fn write_entity_head(
    index: u32,
    generation: u32,
    lod: SimLod,
    disabled: bool,
    out: &mut Vec<u8>,
    limits: &Limits,
) -> Result<()> {
    begin_struct(if disabled { 5 } else { 4 }, out, ENTITY_DEPTH, limits)?;
    put_name("index", out);
    put_uint(u64::from(index), out);
    put_name("generation", out);
    put_uint(u64::from(generation), out);
    put_name("lod", out);
    put_uint(lod.index() as u64, out);
    put_name("components", out);
    Ok(())
}

pub(crate) fn write_entity(e: &EntitySnapshot, out: &mut Vec<u8>, limits: &Limits) -> Result<()> {
    let disabled = !e.disabled.is_empty();
    write_entity_head(e.index, e.generation, e.lod, disabled, out, limits)?;
    begin_struct(e.components.len(), out, PART_DEPTH, limits)?;
    for (name, value) in &e.components {
        put_name(name, out);
        write_value(value, out, VALUE_DEPTH, limits)?;
    }
    if disabled {
        put_name("disabled", out);
        write_names(&e.disabled, out, limits)?;
    }
    Ok(())
}

/// The snapshot struct up to the head of its entity list.
fn write_head(
    tick: u64,
    schema: u64,
    periods: &[u32; SimLod::COUNT],
    allocator: &AllocatorState,
    entities: usize,
    out: &mut Vec<u8>,
    limits: &Limits,
) -> Result<()> {
    let own_periods = *periods != SimLod::default_periods();
    begin_struct(if own_periods { 5 } else { 4 }, out, 0, limits)?;
    put_name("tick", out);
    put_uint(tick, out);
    put_name("schema", out);
    put_uint(schema, out);
    if own_periods {
        write_periods(periods, out, limits)?;
    }
    put_name("allocator", out);
    write_allocator(allocator, out, limits)?;
    put_name("entities", out);
    begin_list(entities, out, 1, limits)
}

/// Ranges per thread of the world writer, so a slow range does not leave threads idle.
const RANGES_PER_THREAD: usize = 4; // fixed: load balance against per-range cost
/// The fewest entities in a range: below it a range costs more to schedule than to write.
const MIN_RANGE: usize = 256; // fixed: a few microseconds of work per range

/// Writes entities of one world into one buffer, as `capture` lists them.
struct WorldWriter<'w, 'o> {
    world: &'w World,
    registry: &'w TypeRegistry,
    limits: &'o Limits,
    sink: SinkWriter<'o>,
    /// The components of the entity being written: name, value, disabled.
    found: Vec<(&'static str, &'w dyn Reflect, bool)>,
    /// Most worlds disable nothing: then no component needs its own enabled lookup.
    any_off: bool,
}

impl WorldWriter<'_, '_> {
    fn entity(&mut self, entity: Entity) -> Result<()> {
        let (world, limits, any_off) = (self.world, self.limits, self.any_off);
        let found = &mut self.found;
        found.clear();
        self.registry
            .for_each_component(world, entity, |name, component| {
                // The test `capture` makes with `is_component_enabled`, by the component's type.
                let id = component.as_any().type_id();
                let off = any_off && world.is_enabled_id(entity, id) == Some(false);
                found.push((name, component, off));
            });
        let disabled = found.iter().filter(|c| c.2).count();
        let lod = world.lod_of(entity).unwrap_or(SimLod::Active);
        write_entity_head(
            entity.index(),
            entity.generation(),
            lod,
            disabled != 0,
            self.sink.out(),
            limits,
        )?;
        begin_struct(found.len(), self.sink.out(), PART_DEPTH, limits)?;
        for (name, component, _) in found.iter() {
            put_name(name, self.sink.out());
            self.sink.write(*component, VALUE_DEPTH)?;
        }
        if disabled != 0 {
            put_name("disabled", self.sink.out());
            begin_list(disabled, self.sink.out(), PART_DEPTH, limits)?;
            for (name, _, _) in found.iter().filter(|c| c.2) {
                put_str(name, self.sink.out());
            }
        }
        Ok(())
    }
}

/// Appends the entities `ids` (in that order) of the world to `out`.
fn write_world_entities(
    world: &World,
    registry: &TypeRegistry,
    ids: &[Entity],
    limits: &Limits,
    out: &mut Vec<u8>,
) -> Result<()> {
    let Some((first, rest)) = ids.split_first() else {
        return Ok(());
    };
    let start = out.len();
    let mut writer = WorldWriter {
        world,
        registry,
        limits,
        sink: SinkWriter::new(out, limits),
        found: Vec::new(),
        any_off: world.disabled_count() != 0,
    };
    writer.entity(*first)?;
    // Room for the rest at the size of the first.
    let buffer = writer.sink.out();
    let each = buffer.get(start..).map_or(0, <[u8]>::len);
    buffer.reserve(room(rest.len(), each));
    for entity in rest {
        writer.entity(*entity)?;
    }
    Ok(())
}

/// Entities in each range when `threads` threads write `count` entities.
pub(crate) fn range_size(count: usize, threads: usize) -> usize {
    count.div_ceil(threads * RANGES_PER_THREAD).max(MIN_RANGE)
}

fn encode_world_in(
    jobs: Option<&JobSystem>,
    world: &World,
    registry: &TypeRegistry,
    limits: &Limits,
) -> Result<Vec<u8>> {
    atlas_profile::zone!("wire.snapshot_encode_world");
    let mut ids: Vec<Entity> = world.iter_entities().collect();
    // A world spawned in batches is usually stored in identifier order already.
    if !ids.is_sorted() {
        match jobs {
            Some(jobs) => jobs.parallel_sort_by_key(&mut ids, |e| *e),
            None => ids.sort_unstable(),
        }
    }
    let head = |out: &mut Vec<u8>| {
        let schema = schema_hash(registry);
        let allocator = world.allocator_state();
        let periods = world.lod_periods();
        write_head(
            world.tick(),
            schema,
            &periods,
            &allocator,
            ids.len(),
            out,
            limits,
        )
    };
    let mut out = Vec::new();
    let range = range_size(ids.len(), jobs.map_or(1, JobSystem::threads));
    let ranges: Vec<&[Entity]> = ids.chunks(range).collect();
    // One range, or no threads: written in place.
    let (Some(jobs), [_, _, ..]) = (jobs, ranges.as_slice()) else {
        head(&mut out)?;
        write_world_entities(world, registry, &ids, limits, &mut out)?;
        check_size(out.len(), limits)?;
        return Ok(out);
    };
    let mut parts: Vec<Result<Vec<u8>>> = ranges.iter().map(|_| Ok(Vec::new())).collect();
    // The head (the allocator state is a million slots in a large world) is written while the
    // ranges are.
    let (written, ()) = jobs.join(
        || head(&mut out),
        || {
            jobs.parallel_map_into(&ranges, &mut parts, 1, |_, ids| {
                let mut part = Vec::new();
                write_world_entities(world, registry, ids, limits, &mut part).map(|()| part)
            });
        },
    );
    written?;
    // The first error in identifier order, as the one-thread writer meets it.
    let parts = parts.into_iter().collect::<Result<Vec<_>>>()?;
    let total = out.len() + parts.iter().map(Vec::len).sum::<usize>();
    check_size(total, limits)?;
    // Joined on the threads too: a zeroed buffer costs nothing until its pages are written, and
    // each thread copies (and faults in) its own pieces.
    let mut joined = vec![0_u8; total];
    let mut pieces: Vec<(&mut [u8], &[u8])> = Vec::with_capacity(parts.len() + 1);
    let mut rest = joined.as_mut_slice();
    for part in std::iter::once(&out).chain(&parts) {
        let (piece, tail) = rest.split_at_mut(part.len());
        pieces.push((piece, part));
        rest = tail;
    }
    jobs.parallel_for_each_mut(&mut pieces, |(to, from)| to.copy_from_slice(from));
    Ok(joined)
}

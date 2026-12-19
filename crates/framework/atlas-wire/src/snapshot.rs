//! World snapshot: the complete state of the entities and of their components **registered** in
//! reflection, plus the identifier allocator state, to rebuild an identical world (same
//! identifiers and same slot reuse).
//!
//! A snapshot is a [`Value`] and is encoded with the canonical `atlas-wire` format: the same world
//! always produces the same bytes.

use atlas_core::{err, Result};
use atlas_ecs::{AllocatorState, Entity, SimLod, World};
use atlas_reflect::{TypeRegistry, Value};

use crate::errors::{INVALID_SNAPSHOT, SCHEMA_MISMATCH};
use crate::schema::schema_hash;
use crate::{decode, encode};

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
    /// `atlas-ecs` error if the allocator state is inconsistent.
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
                world.set_lod(entity, snap.lod);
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
        Value::Struct(vec![
            ("tick".into(), Value::UInt(self.tick)),
            ("schema".into(), Value::UInt(self.schema)),
            ("allocator".into(), allocator_to_value(&self.allocator)),
            (
                "entities".into(),
                Value::List(self.entities.iter().map(entity_to_value).collect()),
            ),
        ])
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
            allocator: allocator_from_value(allocator)?,
            entities: list(value.field("entities"), "entities")?
                .iter()
                .map(entity_from_value)
                .collect::<Result<_>>()?,
        })
    }

    /// Encodes the snapshot in the canonical format.
    ///
    /// # Errors
    /// `ATL-WIRE-0005` if a value is nested too deeply.
    pub fn encode(&self) -> Result<Vec<u8>> {
        atlas_profile::zone!("wire.snapshot_encode", encode(&self.to_value()))
    }

    /// Decodes a snapshot.
    ///
    /// # Errors
    /// Those of [`decode`], and `ATL-WIRE-0008` if the shape is not that of a snapshot.
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        atlas_profile::zone!("wire.snapshot_decode", Self::from_value(&decode(bytes)?))
    }
}

//! The world section of a save (save-games design, sections 3, 4 and 12): the entities with
//! their exact identifiers and the allocator state, the persisted components of a reflection
//! registry, and the entity references a game declares.
//!
//! Capture keeps every registered component whose type is not marked `Derived`
//! ([`Persistence`](atlas_reflect::Persistence)); derived data (world matrices, physics bodies,
//! caches) is rebuilt by the game's load step. A component that holds an entity is not reflected
//! (an `Entity` has no meaning outside its world): it is declared as an [`EntityRef`] and saved
//! as the identifier of its target, which a load points at the same entity again. The bytes are
//! the canonical `atlas-wire` encoding, so the same world always gives the same bytes.
//! Disabled components (`World::set_enabled`) are listed by name per entity and disabled again
//! by a load; the list is written only when not empty, so a world without them keeps its bytes.
//! The periods of the levels of detail (`World::lod_periods`) are written only when they are not
//! the default ones, which a save without them has.

use std::any::TypeId;

use atlas_core::{err, AtlasError, Result};
use atlas_ecs::{AllocatorState, Component, Entity, LevelWriter, SimLod, World};
use atlas_reflect::{TypeRegistry, Value};
use atlas_wire::Limits;

use crate::errors::BAD_WORLD;

/// Nesting allowed in the world value: the world, the entity list, an entity, its components,
/// and the components' own values.
const MAX_DEPTH: usize = 64; // fixed: the default of atlas-wire, deep enough for nested component values

type GetRef = Box<dyn Fn(&World, Entity) -> Option<Entity> + Send + Sync>;
type SetRef = Box<dyn Fn(&mut World, Entity, Entity) + Send + Sync>;

/// The bounds of a section of `bytes` bytes, which bound what is in it.
pub(crate) fn limits(bytes: usize) -> Limits {
    Limits {
        max_depth: MAX_DEPTH,
        max_items: bytes,
        max_str: bytes,
        max_bytes: bytes,
    }
}

/// A component that refers to another entity (a parent, a target), declared so a save keeps
/// the reference and a load points it at the same entity.
pub struct EntityRef {
    name: &'static str,
    type_id: TypeId,
    get: GetRef,
    set: SetRef,
}

impl std::fmt::Debug for EntityRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EntityRef")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

impl EntityRef {
    /// The component `T`, saved under `name`: `get` reads its target, `make` builds it again.
    #[must_use]
    pub fn new<T: Component>(
        name: &'static str,
        get: fn(&T) -> Entity,
        make: fn(Entity) -> T,
    ) -> Self {
        Self {
            name,
            type_id: TypeId::of::<T>(),
            get: Box::new(move |world, entity| world.get::<T>(entity).map(get)),
            set: Box::new(move |world, entity, target| {
                world.insert(entity, make(target));
            }),
        }
    }

    /// The name the reference is saved under.
    #[must_use]
    pub fn name(&self) -> &'static str {
        self.name
    }
}

/// A restored world and the references whose target was gone when the world was saved (they
/// are left out, and the caller reports them).
pub struct Restored {
    /// The world, with the saved identifiers, tick and allocator state.
    pub world: World,
    /// The entities whose reference of that name pointed at no live entity.
    pub dangling: Vec<(Entity, &'static str)>,
}

impl std::fmt::Debug for Restored {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Restored")
            .field("entities", &self.world.len())
            .field("dangling", &self.dangling)
            .finish()
    }
}

fn entity_value(entity: Entity) -> Value {
    Value::Struct(vec![
        ("index".into(), Value::UInt(u64::from(entity.index()))),
        (
            "generation".into(),
            Value::UInt(u64::from(entity.generation())),
        ),
    ])
}

fn numbers(items: &[u32]) -> Value {
    Value::List(items.iter().map(|v| Value::UInt(u64::from(*v))).collect())
}

/// The bytes of the world section: every entity in identifier order with its saved components
/// in name order and its references, the tick, the periods of the levels and the allocator state.
///
/// # Errors
/// `ATL-WIRE-0005` if a component value is nested too deeply to encode.
pub fn capture_world(
    world: &World,
    registry: &TypeRegistry,
    refs: &[EntityRef],
) -> Result<Vec<u8>> {
    let mut ids: Vec<Entity> = world.iter_entities().collect();
    ids.sort_unstable();
    let entities = ids
        .into_iter()
        .map(|entity| {
            let mut components = Vec::new();
            let mut disabled = Vec::new();
            registry.for_each_component(world, entity, |name, value| {
                if registry.get(name).is_some_and(|r| r.persistence.is_saved()) {
                    components.push((name.to_owned(), value.to_value()));
                    if matches!(
                        registry.is_component_enabled(world, entity, name),
                        Ok(false)
                    ) {
                        disabled.push(name);
                    }
                }
            });
            disabled.extend(
                refs.iter()
                    .filter(|r| world.is_enabled_id(entity, r.type_id) == Some(false))
                    .map(|r| r.name),
            );
            disabled.sort_unstable();
            let links = refs
                .iter()
                .filter_map(|r| {
                    (r.get)(world, entity).map(|t| (r.name.to_owned(), entity_value(t)))
                })
                .collect();
            let lod = world.lod_of(entity).unwrap_or(SimLod::Active).index() as u64;
            let mut fields = vec![
                ("index".into(), Value::UInt(u64::from(entity.index()))),
                (
                    "generation".into(),
                    Value::UInt(u64::from(entity.generation())),
                ),
                ("lod".into(), Value::UInt(lod)),
                ("components".into(), Value::Struct(components)),
                ("refs".into(), Value::Struct(links)),
            ];
            if !disabled.is_empty() {
                let names = disabled.iter().map(|n| Value::Str((*n).to_owned()));
                fields.push(("disabled".into(), Value::List(names.collect())));
            }
            Value::Struct(fields)
        })
        .collect();
    let allocator = world.allocator_state();
    let mut fields = vec![("tick".into(), Value::UInt(world.tick()))];
    let periods = world.lod_periods();
    if periods != SimLod::default_periods() {
        fields.push(("periods".into(), numbers(&periods)));
    }
    fields.extend([
        (
            "allocator".into(),
            Value::Struct(vec![
                ("generations".into(), numbers(&allocator.generations)),
                (
                    "alive".into(),
                    Value::List(allocator.alive.iter().map(|v| Value::Bool(*v)).collect()),
                ),
                ("free".into(), numbers(&allocator.free)),
            ]),
        ),
        ("entities".into(), Value::List(entities)),
    ]);
    // Whatever its size: the ceiling of the slot is the one bound of a save.
    atlas_wire::encode_with(&Value::Struct(fields), &limits(usize::MAX))
}

/// Reads world values with `file` named in every error.
struct Reader<'a> {
    file: &'a str,
}

impl Reader<'_> {
    fn bad(&self, reason: &str) -> AtlasError {
        err!(BAD_WORLD, file = self.file, reason = reason)
    }

    fn uint(&self, value: Option<&Value>, what: &str) -> Result<u64> {
        match value {
            Some(Value::UInt(n)) => Ok(*n),
            _ => Err(self.bad(&format!("`{what}` is not a whole number"))),
        }
    }

    fn small(&self, value: Option<&Value>, what: &str) -> Result<u32> {
        u32::try_from(self.uint(value, what)?)
            .map_err(|_| self.bad(&format!("`{what}` is too large")))
    }

    fn list<'v>(&self, value: Option<&'v Value>, what: &str) -> Result<&'v [Value]> {
        match value {
            Some(Value::List(items)) => Ok(items),
            _ => Err(self.bad(&format!("`{what}` is not a list"))),
        }
    }

    fn fields<'v>(&self, value: Option<&'v Value>, what: &str) -> Result<&'v [(String, Value)]> {
        match value {
            Some(Value::Struct(fields)) => Ok(fields),
            _ => Err(self.bad(&format!("`{what}` is not a struct"))),
        }
    }

    fn entity(&self, value: Option<&Value>, what: &str) -> Result<(u32, u32)> {
        let value = value.ok_or_else(|| self.bad(&format!("`{what}` is missing")))?;
        Ok((
            self.small(value.field("index"), what)?,
            self.small(value.field("generation"), what)?,
        ))
    }

    /// The periods of the levels, checked by the world that takes them.
    fn set_periods(&self, value: &Value, world: &mut World) -> Result<()> {
        let periods = self.list(Some(value), "periods")?;
        if periods.len() != SimLod::COUNT {
            return Err(self.bad("`periods` has not one number for each level"));
        }
        for (lod, period) in SimLod::ALL.into_iter().zip(periods) {
            world
                .set_lod_period(lod, self.small(Some(period), "periods")?)
                .map_err(|e| self.bad(&e.to_string()))?;
        }
        Ok(())
    }

    fn allocator(&self, value: Option<&Value>) -> Result<AllocatorState> {
        let value = value.ok_or_else(|| self.bad("`allocator` is missing"))?;
        let numbers = |name: &str| -> Result<Vec<u32>> {
            self.list(value.field(name), name)?
                .iter()
                .map(|v| self.small(Some(v), name))
                .collect()
        };
        let alive = self
            .list(value.field("alive"), "alive")?
            .iter()
            .map(|v| match v {
                Value::Bool(b) => Ok(*b),
                _ => Err(self.bad("`alive` holds something else than true and false")),
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(AllocatorState {
            generations: numbers("generations")?,
            alive,
            free: numbers("free")?,
        })
    }
}

/// Rebuilds the world of a world section: the same identifiers, tick, periods and allocator state,
/// every saved component applied over its default (a field the build added keeps its default) and
/// every reference pointed at its entity. `file` names the save in errors.
///
/// # Errors
/// `ATL-SAVE-0010` when the bytes are not a world section, name a component `registry` does not
/// register or a reference `refs` does not declare, hold a value that does not fit its
/// component, do not match the allocator state, or give a level a period it cannot have.
pub fn restore_world(
    file: &str,
    bytes: &[u8],
    registry: &TypeRegistry,
    refs: &[EntityRef],
) -> Result<Restored> {
    let read = Reader { file };
    let value = atlas_wire::decode_with(bytes, &limits(bytes.len()))
        .map_err(|e| read.bad(&e.to_string()))?;
    let mut world = World::new();
    world.set_tick(read.uint(value.field("tick"), "tick")?);
    // Before the entities: the turn of each comes from the period of its level.
    if let Some(periods) = value.field("periods") {
        read.set_periods(periods, &mut world)?;
    }
    let allocator = read.allocator(value.field("allocator"))?;
    let placed = world
        .restore_allocator(allocator)
        .map_err(|e| read.bad(&e.to_string()))?;
    let find = |key: (u32, u32)| {
        placed
            .binary_search_by_key(&key, |e| (e.index(), e.generation()))
            .ok()
    };
    let mut seen = vec![false; placed.len()];
    let mut links: Vec<(Entity, &EntityRef, (u32, u32))> = Vec::new();
    let mut marks: Vec<(Entity, &str)> = Vec::new();
    for item in read.list(value.field("entities"), "entities")? {
        let at = find(read.entity(Some(item), "entity")?)
            .ok_or_else(|| read.bad("an entity is not alive in the identifier state"))?;
        if std::mem::replace(&mut seen[at], true) {
            return Err(read.bad("an entity appears twice"));
        }
        let entity = placed[at];
        for (name, component) in read.fields(item.field("components"), "components")? {
            if !registry
                .get(name)
                .is_some_and(atlas_reflect::TypeRegistration::is_component)
            {
                return Err(read.bad(&format!("the component `{name}` is not registered")));
            }
            registry
                .add_component_default(&mut world, entity, name)
                .and_then(|()| registry.apply_component(&mut world, entity, name, component))
                .map_err(|e| read.bad(&format!("`{name}`: {e}")))?;
        }
        for (name, target) in read.fields(item.field("refs"), "refs")? {
            let declared = refs
                .iter()
                .find(|r| r.name == name)
                .ok_or_else(|| read.bad(&format!("the reference `{name}` is not declared")))?;
            links.push((entity, declared, read.entity(Some(target), name)?));
        }
        if let Some(names) = item.field("disabled") {
            for name in read.list(Some(names), "disabled")? {
                let Value::Str(name) = name else {
                    return Err(read.bad("`disabled` holds something else than names"));
                };
                marks.push((entity, name));
            }
        }
        let lod = usize::try_from(read.uint(item.field("lod"), "lod")?)
            .ok()
            .and_then(|i| SimLod::ALL.get(i).copied())
            .ok_or_else(|| read.bad("unknown level of detail"))?;
        if lod != SimLod::Active {
            world.set_lod(&LevelWriter::claim(), entity, lod);
        }
    }
    if seen.contains(&false) {
        return Err(read.bad("a live entity is missing from the entity list"));
    }
    let mut dangling = Vec::new();
    for (entity, declared, target) in links {
        match find(target) {
            Some(at) => (declared.set)(&mut world, entity, placed[at]),
            None => dangling.push((entity, declared.name)),
        }
    }
    for (entity, name) in marks {
        let placed = match refs.iter().find(|r| r.name == name) {
            Some(declared) => {
                world.set_enabled_id(entity, declared.type_id, false)
                    || dangling.contains(&(entity, declared.name))
            }
            None => registry
                .set_component_enabled(&mut world, entity, name, false)
                .is_ok(),
        };
        if !placed {
            return Err(read.bad(&format!(
                "the disabled component `{name}` is not on its entity"
            )));
        }
    }
    Ok(Restored { world, dangling })
}

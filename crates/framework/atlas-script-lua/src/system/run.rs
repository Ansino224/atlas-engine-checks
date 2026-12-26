//! Running a loaded Lua script over a world: the entity tables, the host calls of the tick, and
//! the writes applied when a call ends well.

use std::any::TypeId;
use std::cell::RefCell;

use atlas_core::{AtlasError, Diagnostic, Result};
use atlas_ecs::{Entity, Timeline, World};
use atlas_lang::{Type, Value as Given};
use atlas_reflect::{Reflect, TypeRegistration, TypeRegistry, Value as Data};
use atlas_script::{
    one_nan, AnimParams, Behaviours, BoundField, EntitySinks, Frame, GamePause, Running,
    ScriptFailure,
};
use mlua::{Function, Lua, LuaString, Table, Value};

use super::calls::set_calls;
use super::{LuaSystem, View};
use crate::errors::BAD_VALUE;
use crate::fields::text_bytes;
use crate::sandbox::call_refusal;

/// A reflected value as a Lua value (`None` for a value Lua cannot hold exactly).
fn to_lua(data: &Data) -> Option<Value> {
    Some(match data {
        Data::Bool(b) => Value::Boolean(*b),
        Data::Int(i) => Value::Integer(*i),
        Data::UInt(u) => Value::Integer(i64::try_from(*u).ok()?),
        Data::Float(f) => Value::Number(*f),
        _ => return None,
    })
}

/// The integer a Lua value holds exactly: an integer, or a float with no fraction in range.
#[expect(
    clippy::float_cmp,
    reason = "an exact round trip through the integer is the test"
)]
pub(super) fn integral(value: &Value) -> Option<i64> {
    match value {
        Value::Integer(i) => Some(*i),
        // fixed: -2^63 and 2^63, the range of a Lua integer as doubles
        Value::Number(f)
            if *f >= -9_223_372_036_854_775_808.0 && *f < 9_223_372_036_854_775_808.0 =>
        {
            let i = *f as i64;
            (i as f64 == *f).then_some(i)
        }
        _ => None,
    }
}

/// A Lua value as the reflected value of a field of type `ty`.
pub(crate) fn from_lua(value: &Value, ty: Type) -> Option<Data> {
    match ty {
        Type::Bool => match value {
            Value::Boolean(b) => Some(Data::Bool(*b)),
            _ => None,
        },
        Type::I32 => integral(value)
            .filter(|i| i32::try_from(*i).is_ok())
            .map(Data::Int),
        Type::I64 => integral(value).map(Data::Int),
        Type::U32 => integral(value)
            .and_then(|i| u32::try_from(i).ok())
            .map(|u| Data::UInt(u64::from(u))),
        Type::U64 => integral(value)
            .and_then(|i| u64::try_from(i).ok())
            .map(Data::UInt),
        Type::F32 | Type::F64 => match value {
            Value::Integer(i) => Some(Data::Float(*i as f64)),
            Value::Number(f) => Some(Data::Float(one_nan(*f))),
            _ => None,
        },
        Type::Str => value
            .as_string()
            .and_then(|text| text.to_str().ok().map(|text| Data::Str(text.to_owned()))),
    }
}

/// What a field of type `ty` takes, for a refusal.
pub(crate) fn expected(ty: Type) -> String {
    match ty {
        Type::Bool => "a boolean".to_owned(),
        Type::F32 | Type::F64 => "a number".to_owned(),
        Type::Str => "a text in a string".to_owned(),
        _ => format!("an integer that fits {}", ty.name()),
    }
}

/// A Lua value as a refusal shows it.
pub(crate) fn found(value: &Value) -> String {
    match value {
        Value::Nil => "nil".to_owned(),
        Value::Boolean(b) => b.to_string(),
        Value::Integer(i) => i.to_string(),
        Value::Number(f) => f.to_string(),
        other => format!("a {}", other.type_name()),
    }
}

/// A name of a component's table: a field, or a struct with names of its own. In the order of
/// the fields, so a walk of the tree meets them one by one.
pub(super) enum Step {
    Leaf(LuaString),
    Group(LuaString, Vec<Step>),
}

/// The tree of the dotted `paths` (in declaration order, so a struct's fields are together).
pub(super) fn steps(lua: &Lua, paths: &[&str]) -> mlua::Result<Vec<Step>> {
    let head = |path: &str| path.split_once('.').map(|(head, _)| head.to_owned());
    let together = |a: &&str, b: &&str| head(a).is_some() && head(a) == head(b);
    let mut out = Vec::new();
    for group in paths.chunk_by(together) {
        let inside: Vec<_> = group.iter().filter_map(|p| p.split_once('.')).collect();
        if let Some((head, _)) = inside.first() {
            let paths: Vec<&str> = inside.iter().map(|(_, path)| *path).collect();
            out.push(Step::Group(lua.create_string(head)?, steps(lua, &paths)?));
        } else {
            for name in group {
                out.push(Step::Leaf(lua.create_string(name)?));
            }
        }
    }
    Ok(out)
}

/// The tables of `steps` with the next of `values`, each behind a read-only proxy when `refuse`
/// is given.
fn node(
    lua: &Lua,
    steps: &[Step],
    values: &mut impl Iterator<Item = Value>,
    refuse: Option<&Function>,
) -> mlua::Result<Table> {
    let data = lua.create_table_with_capacity(0, steps.len())?;
    for step in steps {
        match step {
            Step::Leaf(name) => data.raw_set(name, values.next())?,
            Step::Group(name, steps) => data.raw_set(name, node(lua, steps, values, refuse)?)?,
        }
    }
    let Some(refuse) = refuse else {
        return Ok(data);
    };
    let meta = lua.create_table_with_capacity(0, 3)?;
    meta.raw_set("__index", data)?;
    meta.raw_set("__newindex", refuse)?;
    meta.raw_set("__metatable", false)?;
    let proxy = lua.create_table()?;
    proxy.set_metatable(Some(meta))?;
    Ok(proxy)
}

/// Reads the fields of `steps` out of `table` into `out` (nil where it is not a table).
fn leaves(table: &Value, steps: &[Step], out: &mut Vec<Value>) -> mlua::Result<()> {
    let at = |name: &LuaString| match table {
        Value::Table(table) => table.raw_get(name),
        _ => Ok(Value::Nil),
    };
    for step in steps {
        match step {
            Step::Leaf(name) => out.push(at(name)?),
            Step::Group(name, steps) => leaves(&at(name)?, steps, out)?,
        }
    }
    Ok(())
}

/// The number or flag of type `ty` that `bits` is.
fn from_bits(ty: Type, bits: u64) -> Data {
    match Given::from_bits(ty, bits) {
        Given::Bool(b) => Data::Bool(b),
        Given::I32(i) => Data::Int(i64::from(i)),
        Given::I64(i) => Data::Int(i),
        Given::U32(u) => Data::UInt(u64::from(u)),
        Given::U64(u) => Data::UInt(u),
        Given::F32(f) => Data::Float(f64::from(f)),
        Given::F64(f) => Data::Float(f),
        Given::Str(s) => Data::Str(s.to_string()),
    }
}

/// The bits of `data`, which [`from_lua`] made for the type `ty`.
fn to_bits(data: &Data, ty: Type) -> u64 {
    match data {
        Data::Bool(b) => u64::from(*b),
        Data::Int(i) => i.cast_unsigned(),
        Data::UInt(u) => *u,
        Data::Float(f) if ty == Type::F32 => u64::from((*f as f32).to_bits()),
        Data::Float(f) => f.to_bits(),
        _ => 0,
    }
}

/// Whether a field that holds `old` need not be written: the same value, for a number to the bit.
fn same(new: &Data, old: &Data) -> bool {
    match (new, old) {
        (Data::Float(new), Data::Float(old)) => new.to_bits() == old.to_bits(),
        _ => new == old,
    }
}

/// The Rust type a script type is.
fn type_id(ty: Type) -> TypeId {
    match ty {
        Type::Bool => TypeId::of::<bool>(),
        Type::I32 => TypeId::of::<i32>(),
        Type::I64 => TypeId::of::<i64>(),
        Type::U32 => TypeId::of::<u32>(),
        Type::U64 => TypeId::of::<u64>(),
        Type::F32 => TypeId::of::<f32>(),
        Type::F64 => TypeId::of::<f64>(),
        Type::Str => TypeId::of::<String>(),
    }
}

/// The path of each field of a component for one call that knows its type
/// ([`TypeRegistration::bits_path`]); `None` for a field reached by name.
type Paths = Vec<Option<Vec<usize>>>;

/// What a script finds once and keeps from run to run.
#[derive(Default)]
pub(super) struct Kept {
    /// The components asked for: what follows was found for them.
    types: Vec<TypeId>,
    /// By component.
    paths: Vec<Paths>,
    /// The entities with every component, and with [`Behaviours`] when the script is one, in entity
    /// order (`[None]` for a system without components), while no
    /// entity of the world appears, leaves or changes its components.
    entities: Vec<Option<Entity>>,
    /// The world of `entities` and the version of its structure.
    from: Option<(Timeline, u64)>,
}

impl Kept {
    /// Finds again what is not of these components in this world.
    fn look(&mut self, world: &World, views: &[Linked<'_>], carries: bool) {
        let types = || views.iter().map(|v| v.component.type_id);
        let asked = || types().chain(carries.then(TypeId::of::<Behaviours>));
        if !types().eq(self.types.iter().copied()) {
            self.types = types().collect();
            self.paths = views.iter().map(Linked::paths).collect();
            self.from = None;
        }
        let from = Some((world.timeline(), world.structure()));
        if self.from == from {
            return;
        }
        self.from = from;
        self.entities.clear();
        if asked().next().is_none() {
            self.entities.push(None);
            return;
        }
        world.for_each_chunk_view(|chunk| {
            let stored = chunk.type_ids();
            if asked().all(|id| stored.binary_search(&id).is_ok()) {
                self.entities
                    .extend(chunk.entities().iter().copied().map(Some));
            }
        });
        self.entities.sort_unstable();
    }
}

/// A declared component with its registration, found once for a run.
struct Linked<'a> {
    view: &'a View,
    component: &'a TypeRegistration,
}

impl<'a> Linked<'a> {
    /// `None` when `types` lacks the component.
    fn of(view: &'a View, types: &'a TypeRegistry) -> Option<Self> {
        let component = types.get(&view.name).filter(|r| r.is_component())?;
        Some(Self { view, component })
    }

    /// The paths of the fields, for [`Kept::paths`].
    fn paths(&self) -> Paths {
        let path = |field: &BoundField| {
            let steps: Vec<&str> = field.path.split('.').collect();
            let (path, of) = self.component.bits_path(&steps)?;
            (of == type_id(field.ty)).then_some(path)
        };
        self.view.fields.iter().map(path).collect()
    }

    fn missing(&self, field: &BoundField) -> AtlasError {
        AtlasError::Internal(format!("{} has no field {}", self.view.name, field.path))
    }

    /// The value of `field` of `entity`, by its `path` when it has one.
    fn read(
        &self,
        world: &World,
        entity: Entity,
        (field, path): (&BoundField, &Option<Vec<usize>>),
    ) -> Result<Data> {
        let data = if let Some(path) = path {
            let bits = self.component.component_bits(world, entity, path);
            bits.map(|bits| from_bits(field.ty, bits))
        } else {
            let component = self.component.component(world, entity);
            let mut steps = field.path.split('.');
            let at = component.and_then(|of| steps.try_fold(of, |at, step| at.field(step)));
            at.map(Reflect::to_value)
        };
        data.ok_or_else(|| self.missing(field))
    }
}

/// The room of a call, kept for the next.
#[derive(Default)]
struct Room {
    /// The values of the fields before the call, those of the components it writes.
    before: Vec<Data>,
    /// The fields after it.
    after: Vec<Value>,
    /// What it changed: the component, the field and the value.
    writes: Vec<(usize, usize, Data)>,
    /// The entity's values of the exported fields before it.
    own: Vec<Given>,
    /// What it left in them, by the place of the field.
    left: Vec<(usize, Given)>,
}

impl LuaSystem {
    /// Collects the garbage of the script now. Lua does it by itself a little per allocation;
    /// this is for a moment when nobody waits, and for a check of what a script really keeps.
    ///
    /// # Errors
    /// The refusal of a finaliser that failed.
    pub fn collect_garbage(&self) -> Result<()> {
        self.lua.gc_collect().map_err(|e| self.refusal(&e))
    }

    /// The file the script was loaded from.
    #[must_use]
    pub fn file(&self) -> &str {
        &self.file
    }

    /// The components the script declares read-only, in `access.reads` order.
    #[must_use]
    pub fn reads(&self) -> Vec<&str> {
        self.views
            .iter()
            .filter(|v| !v.write)
            .map(|v| v.name.as_str())
            .collect()
    }

    /// The components the script declares for writing, in `access.writes` order.
    #[must_use]
    pub fn writes(&self) -> Vec<&str> {
        self.views
            .iter()
            .filter(|v| v.write)
            .map(|v| v.name.as_str())
            .collect()
    }

    /// Runs `tick` over `world`; returns the calls that failed, in entity order. The animation
    /// calls are dropped ([`run_animated`](Self::run_animated) sends them).
    pub fn run(
        &mut self,
        world: &mut World,
        types: &TypeRegistry,
        frame: &Frame<'_>,
    ) -> Vec<ScriptFailure> {
        self.run_with(world, types, frame, EntitySinks::default())
    }

    /// [`run`](Self::run), with the animation calls of each call that ended well sent to
    /// `anims` with the entity it ran for, as `ScriptSystem::run_animated` does for `.as`.
    pub fn run_animated(
        &mut self,
        world: &mut World,
        types: &TypeRegistry,
        frame: &Frame<'_>,
        anims: &dyn AnimParams,
    ) -> Vec<ScriptFailure> {
        let sinks = EntitySinks {
            anims: Some(anims),
            ..EntitySinks::default()
        };
        self.run_with(world, types, frame, sinks)
    }

    /// [`run`](Self::run), with the requests about the entity of each call that ended well
    /// (its animation graph, its physics body) sent to `sinks`, as
    /// `ScriptSystem::run_with_sinks` does for `.as`; a sink left out drops them.
    pub fn run_with_sinks(
        &mut self,
        world: &mut World,
        types: &TypeRegistry,
        frame: &Frame<'_>,
        sinks: EntitySinks<'_>,
    ) -> Vec<ScriptFailure> {
        self.run_with(world, types, frame, sinks)
    }

    fn run_with(
        &mut self,
        world: &mut World,
        types: &TypeRegistry,
        frame: &Frame<'_>,
        sinks: EntitySinks<'_>,
    ) -> Vec<ScriptFailure> {
        let paused = sinks.game.is_some_and(GamePause::paused);
        if (if paused { &self.paused } else { &self.tick }).is_none() {
            return Vec::new();
        }
        let mut kept = std::mem::take(&mut self.kept);
        let failures = self.run_kept(world, types, frame, sinks, (&mut kept, paused));
        self.kept = kept;
        failures
    }

    fn run_kept(
        &self,
        world: &mut World,
        types: &TypeRegistry,
        frame: &Frame<'_>,
        sinks: EntitySinks<'_>,
        (kept, paused): (&mut Kept, bool),
    ) -> Vec<ScriptFailure> {
        // A component that `types` lacks is on no entity.
        let (Some(entry), Some(views)) = (
            if paused { &self.paused } else { &self.tick },
            self.views
                .iter()
                .map(|v| Linked::of(v, types))
                .collect::<Option<Vec<_>>>(),
        ) else {
            return Vec::new();
        };
        let fields = self.fields();
        kept.look(world, &views, fields.is_some());
        let kept = &*kept;
        let mut room = Room::default();
        let mut failures = Vec::new();
        let running = RefCell::new(Running::new(frame, sinks));
        let scoped = self.lua.scope(|scope| {
            let calls = (self.calls, self.allowed);
            set_calls(scope, &self.host, &self.file, calls, &running, &self.budget)?;
            for &entity in &kept.entities {
                // An entity a call before despawned (SPN-4) has no call.
                if entity.is_some_and(|e| !world.is_alive(e)) {
                    continue;
                }
                if let (Some(fields), Some(entity)) = (fields, entity) {
                    room.own.clear();
                    let carries = Behaviours::visit_own(world, entity, &fields.exports, |own| {
                        room.own.extend(own.all());
                        false
                    });
                    if !carries {
                        continue;
                    }
                }
                {
                    let mut running = running.borrow_mut();
                    running.begin(entity);
                    // The scoped calls cannot read the world.
                    running.meet(world);
                }
                let result = self
                    .call(
                        world,
                        types,
                        (&views, &kept.paths),
                        entity,
                        entry,
                        &mut room,
                    )
                    .and_then(|()| running.borrow_mut().end(world));
                match (result, fields, entity) {
                    (Err(error), ..) => failures.push(ScriptFailure { entity, error }),
                    (Ok(()), Some(fields), Some(entity)) => {
                        // Nothing for an entity that its call removed.
                        Behaviours::visit_own(world, entity, &fields.exports, |own| {
                            let left = room.left.drain(..);
                            left.fold(false, |changed, (at, new)| own.set(at, &new) || changed)
                        });
                    }
                    _ => {}
                }
            }
            Ok(())
        });
        self.clear_calls(&mut failures);
        if let Some(Err(error)) = fields.map(|fields| fields.reset(&self.lua)) {
            failures.push(ScriptFailure {
                entity: None,
                error: self.refusal(&error),
            });
        }
        if let Err(error) = scoped {
            failures.push(ScriptFailure {
                entity: None,
                error: self.refusal(&error),
            });
        }
        failures
    }

    /// Takes the calls of a tick out of the host table again: outside a tick they are nil.
    fn clear_calls(&self, failures: &mut Vec<ScriptFailure>) {
        for call in self.calls {
            if let Err(error) = self.host.raw_set(call.flat, Value::Nil) {
                failures.push(ScriptFailure {
                    entity: None,
                    error: self.refusal(&error),
                });
            }
        }
    }

    pub(crate) fn refusal(&self, error: &mlua::Error) -> AtlasError {
        call_refusal(error, &self.file, &self.budget, self.limits.memory)
    }

    /// One call of `entry` (`tick` or `tick_paused`) for `entity`; its writes reach the world
    /// only when it ends well.
    fn call(
        &self,
        world: &mut World,
        types: &TypeRegistry,
        (views, paths): (&[Linked<'_>], &[Paths]),
        entity: Option<Entity>,
        entry: &Function,
        room: &mut Room,
    ) -> Result<()> {
        let lua_error = |e: mlua::Error| self.refusal(&e);
        room.before.clear();
        room.after.clear();
        room.writes.clear();
        room.left.clear();
        self.budget.arm(&self.steps).map_err(lua_error)?;
        if let Some(fields) = self.fields() {
            let bytes = text_bytes(room.own.iter());
            self.budget.charge_bytes(bytes).map_err(lua_error)?;
            fields.put(&self.lua, &room.own).map_err(lua_error)?;
        }
        let e = self.lua.create_table_with_capacity(0, views.len());
        let e = e.map_err(lua_error)?;
        e.set_metatable(Some(self.entity_meta.clone()))
            .map_err(lua_error)?;
        let views = || views.iter().zip(paths);
        if let Some(entity) = entity {
            for (linked, paths) in views() {
                let view = linked.view;
                let mut values = Vec::with_capacity(view.fields.len());
                for (field, path) in view.fields.iter().zip(paths) {
                    let data = linked.read(world, entity, (field, path))?;
                    values.push(to_lua(&data).ok_or_else(|| {
                        AtlasError::Internal(format!(
                            "{}.{} holds a value Lua cannot hold",
                            view.name, field.path
                        ))
                    })?);
                    if view.write {
                        room.before.push(data);
                    }
                }
                let mut values = values.into_iter();
                let table = node(&self.lua, &view.steps, &mut values, view.refuse.as_ref());
                e.raw_set(&view.key, table.map_err(lua_error)?)
                    .map_err(lua_error)?;
            }
        }
        entry.call::<()>(&e).map_err(lua_error)?;
        if let Some(fields) = self.fields() {
            room.left = fields.take((&self.lua, &self.file), &room.own, lua_error)?;
            let bytes = text_bytes(room.left.iter().map(|(_, value)| value));
            self.budget.charge_bytes(bytes).map_err(lua_error)?;
        }
        let Some(entity) = entity else {
            return Ok(());
        };
        let mut before = room.before.iter();
        for (at, (linked, _)) in views().enumerate().filter(|(_, (l, _))| l.view.write) {
            let view = linked.view;
            let table = e.raw_get::<Value>(&view.key).map_err(lua_error)?;
            room.after.clear();
            leaves(&table, &view.steps, &mut room.after).map_err(lua_error)?;
            let fields = view.fields.iter().zip(&room.after).enumerate();
            for ((place, (field, value)), old) in fields.zip(&mut before) {
                let data = from_lua(value, field.ty).ok_or_else(|| {
                    AtlasError::coded(Diagnostic::new(
                        &BAD_VALUE,
                        &[
                            ("script", self.file.clone()),
                            ("field", format!("{}.{}", view.name, field.path)),
                            ("found", found(value)),
                            ("expected", expected(field.ty)),
                        ],
                    ))
                })?;
                if !same(&data, old) {
                    room.writes.push((at, place, data));
                }
            }
        }
        for (at, place, data) in room.writes.drain(..) {
            let Some((linked, paths)) = views().nth(at) else {
                continue;
            };
            let (Some(field), Some(path)) = (linked.view.fields.get(place), paths.get(place))
            else {
                continue;
            };
            if let Some(path) = path {
                let bits = to_bits(&data, field.ty);
                let stored = linked
                    .component
                    .write_component_bits(world, entity, path, bits);
                stored.ok_or_else(|| linked.missing(field))?;
            } else {
                types.set_component_path(world, entity, &linked.view.name, &field.path, &data)?;
            }
        }
        Ok(())
    }
}

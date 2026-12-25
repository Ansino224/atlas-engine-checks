//! Running a loaded Lua script over a world: the entity tables, the host calls of the tick, and
//! the writes applied when a call ends well.

use std::cell::RefCell;

use atlas_core::{AtlasError, Diagnostic, Result};
use atlas_ecs::{Entity, World};
use atlas_lang::Type;
use atlas_reflect::{Reflect, TypeRegistry, Value as Data};
use atlas_script::{AnimParams, EntitySinks, Frame, GamePause, Running, ScriptFailure};
use mlua::{Function, Lua, Table, Value};

use super::calls::set_calls;
use super::LuaSystem;
use crate::errors::BAD_VALUE;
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
fn from_lua(value: &Value, ty: Type) -> Option<Data> {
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
            Value::Number(f) => Some(Data::Float(*f)),
            _ => None,
        },
        Type::Str => value
            .as_string()
            .and_then(|text| text.to_str().ok().map(|text| Data::Str(text.to_owned()))),
    }
}

/// What a field of type `ty` takes, for a refusal.
pub(super) fn expected(ty: Type) -> String {
    match ty {
        Type::Bool => "a boolean".to_owned(),
        Type::F32 | Type::F64 => "a number".to_owned(),
        Type::Str => "a text in a string".to_owned(),
        _ => format!("an integer that fits {}", ty.name()),
    }
}

/// A Lua value as a refusal shows it.
pub(super) fn found(value: &Value) -> String {
    match value {
        Value::Nil => "nil".to_owned(),
        Value::Boolean(b) => b.to_string(),
        Value::Integer(i) => i.to_string(),
        Value::Number(f) => f.to_string(),
        other => format!("a {}", other.type_name()),
    }
}

/// The value at the dotted `path` of `table` (nil when a step is not a table).
fn leaf(table: &Table, path: &str) -> mlua::Result<Value> {
    let mut at = Value::Table(table.clone());
    for segment in path.split('.') {
        at = match at {
            Value::Table(t) => t.raw_get(segment)?,
            _ => Value::Nil,
        };
    }
    Ok(at)
}

/// The tables of `entries` (paths in declaration order, depth first, so a struct's fields are
/// together), each behind a read-only proxy when `refuse` is given.
fn node(lua: &Lua, entries: &[(&str, Value)], refuse: Option<&Function>) -> mlua::Result<Table> {
    let data = lua.create_table()?;
    let mut i = 0;
    while i < entries.len() {
        let (path, value) = &entries[i];
        let Some((head, _)) = path.split_once('.') else {
            data.raw_set(*path, value.clone())?;
            i += 1;
            continue;
        };
        let group: Vec<(&str, Value)> = entries[i..]
            .iter()
            .map_while(|(p, v)| {
                p.split_once('.')
                    .filter(|(h, _)| *h == head)
                    .map(|(_, rest)| (rest, v.clone()))
            })
            .collect();
        i += group.len();
        data.raw_set(head, node(lua, &group, refuse)?)?;
    }
    let Some(refuse) = refuse else {
        return Ok(data);
    };
    let meta = lua.create_table()?;
    meta.raw_set("__index", data)?;
    meta.raw_set("__newindex", refuse.clone())?;
    meta.raw_set("__metatable", false)?;
    let proxy = lua.create_table()?;
    proxy.set_metatable(Some(meta))?;
    Ok(proxy)
}

/// The value of the field `path` of `component` on `entity`.
fn read(
    world: &World,
    types: &TypeRegistry,
    entity: Entity,
    component: &str,
    path: &str,
) -> Result<Data> {
    let mut at: &dyn Reflect = types.component(world, entity, component)?;
    for segment in path.split('.') {
        at = at
            .field(segment)
            .ok_or_else(|| AtlasError::Internal(format!("{component} has no field {path}")))?;
    }
    Ok(at.to_value())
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

    /// The entities that have every declared component, in entity order (`[None]` when the
    /// script declares none).
    fn targets(&self, world: &World, types: &TypeRegistry) -> Vec<Option<Entity>> {
        if self.views.is_empty() {
            return vec![None];
        }
        let mut out = Vec::new();
        types.for_each_chunk(world, |entities, columns| {
            let all = self
                .views
                .iter()
                .all(|v| columns.iter().any(|c| c.name == v.name));
            if all {
                out.extend(entities.iter().copied().map(Some));
            }
        });
        out.sort_unstable();
        out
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
        let Some(entry) = (if paused { &self.paused } else { &self.tick }) else {
            return Vec::new();
        };
        let targets = self.targets(world, types);
        let mut failures = Vec::new();
        let this = &*self;
        let running = RefCell::new(Running::new(frame, sinks));
        let scoped = this.lua.scope(|scope| {
            let calls = (this.calls, this.allowed);
            set_calls(scope, &this.host, &this.file, calls, &running, &this.budget)?;
            for entity in targets {
                // An entity a call before despawned (SPN-4) has no call.
                if entity.is_some_and(|e| !world.is_alive(e)) {
                    continue;
                }
                {
                    let mut running = running.borrow_mut();
                    running.begin(entity);
                    // The scoped calls cannot read the world.
                    running.meet(world);
                }
                let result = this
                    .call(world, types, entity, entry)
                    .and_then(|()| running.borrow_mut().end(world));
                if let Err(error) = result {
                    failures.push(ScriptFailure { entity, error });
                }
            }
            Ok(())
        });
        this.clear_calls(&mut failures);
        if let Err(error) = scoped {
            failures.push(ScriptFailure {
                entity: None,
                error: this.refusal(&error),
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
        entity: Option<Entity>,
        entry: &Function,
    ) -> Result<()> {
        let lua_error = |e: mlua::Error| self.refusal(&e);
        self.budget.arm(&self.lua).map_err(lua_error)?;
        let e = self.lua.create_table().map_err(lua_error)?;
        e.set_metatable(Some(self.entity_meta.clone()))
            .map_err(lua_error)?;
        let mut before = Vec::new();
        if let Some(entity) = entity {
            for view in &self.views {
                let values = view
                    .fields
                    .iter()
                    .map(|f| read(world, types, entity, &view.name, &f.path))
                    .collect::<Result<Vec<Data>>>()?;
                let entries = view
                    .fields
                    .iter()
                    .zip(&values)
                    .map(|(f, v)| {
                        to_lua(v).map(|v| (f.path.as_str(), v)).ok_or_else(|| {
                            AtlasError::Internal(format!(
                                "{}.{} holds a value Lua cannot hold",
                                view.name, f.path
                            ))
                        })
                    })
                    .collect::<Result<Vec<_>>>()?;
                let table = node(&self.lua, &entries, view.refuse.as_ref()).map_err(lua_error)?;
                e.raw_set(view.name.as_str(), table).map_err(lua_error)?;
                if view.write {
                    before.push(values);
                }
            }
        }
        entry.call::<()>(e.clone()).map_err(lua_error)?;
        let Some(entity) = entity else {
            return Ok(());
        };
        let mut writes = Vec::new();
        for (view, old) in self.views.iter().filter(|v| v.write).zip(&before) {
            let table = match e.raw_get::<Value>(view.name.as_str()).map_err(lua_error)? {
                Value::Table(table) => Some(table),
                _ => None,
            };
            for (field, old) in view.fields.iter().zip(old) {
                let value = match &table {
                    Some(table) => leaf(table, &field.path).map_err(lua_error)?,
                    None => Value::Nil,
                };
                let data = from_lua(&value, field.ty).ok_or_else(|| {
                    AtlasError::coded(Diagnostic::new(
                        &BAD_VALUE,
                        &[
                            ("script", self.file.clone()),
                            ("field", format!("{}.{}", view.name, field.path)),
                            ("found", found(&value)),
                            ("expected", expected(field.ty)),
                        ],
                    ))
                })?;
                if data != *old {
                    writes.push((view.name.as_str(), field.path.as_str(), data));
                }
            }
        }
        for (component, path, data) in writes {
            types.set_component_path(world, entity, component, path, &data)?;
        }
        Ok(())
    }
}

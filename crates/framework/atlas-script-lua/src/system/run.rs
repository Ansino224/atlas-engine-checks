//! Running a loaded Lua script over a world: the entity tables, the host calls of the tick, and
//! the writes applied when a call ends well.

use std::cell::RefCell;

use atlas_core::{AtlasError, Diagnostic, Result};
use atlas_ecs::{Entity, World};
use atlas_lang::Type;
use atlas_reflect::{Reflect, TypeRegistry, Value as Data};
use atlas_script_as::{
    AnimCall, AnimParams, Frame, SaveCall, ScriptFailure, SoundCall, UI_EVENT_PREFIX,
};
use mlua::{Function, Lua, Table, Value};

use super::LuaSystem;
use crate::errors::BAD_VALUE;
use crate::sandbox::{call_refusal, raise};

/// The parts of an action a tick reads, by host call.
const ACTION_CALLS: [&str; 4] = [
    "action_value",
    "action_down",
    "action_pressed",
    "action_released",
]; // fixed: the action host calls of slice S4, the same for both languages
/// The game interface's host calls: a button's event, and showing and hiding a screen.
const UI_CALLS: [&str; 3] = ["ui_event", "ui_show", "ui_hide"]; // fixed: the host calls of the game interface v0, the same for both languages
/// The sound calls: play (with a position), stop, volume, pitch, position, bus, whether it
/// plays, the clip it chose.
const SOUND_CALLS: [&str; 9] = [
    "sound_play",
    "sound_play_at",
    "sound_stop",
    "sound_volume",
    "sound_pitch",
    "sound_position",
    "sound_bus",
    "sound_playing",
    "sound_clip",
]; // fixed: the sound calls of the `.as` scripts, with the same semantics
/// The save calls: save, load and delete a slot, and whether a slot has a save.
const SAVE_CALLS: [&str; 4] = ["save_slot", "load_slot", "delete_slot", "slot_exists"]; // fixed: the save calls of the `.as` scripts, with the same semantics
/// The animation calls: set a float or bool parameter of the entity's graph, pull a trigger.
const ANIM_CALLS: [&str; 3] = ["anim_set_float", "anim_set_bool", "anim_trigger"]; // fixed: the animation calls of the `.as` scripts, with the same semantics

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
fn integral(value: &Value) -> Option<i64> {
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
    }
}

/// What a field of type `ty` takes, for a refusal.
fn expected(ty: Type) -> String {
    match ty {
        Type::Bool => "a boolean".to_owned(),
        Type::F32 | Type::F64 => "a number".to_owned(),
        _ => format!("an integer that fits {}", ty.name()),
    }
}

/// A Lua value as a refusal shows it.
fn found(value: &Value) -> String {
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

/// Sets the sound calls of a tick in `host`, with the semantics of the `.as` ones: a play
/// reserves its handle at once (0 without sounds), and every request waits in `sounds` until
/// the call ends well.
fn sound_calls<'scope, 'env: 'scope>(
    scope: &'scope mlua::Scope<'scope, 'env>,
    host: &Table,
    frame: &'env Frame<'env>,
    sounds: &'env RefCell<Vec<SoundCall>>,
) -> mlua::Result<()> {
    let push = move |call: SoundCall| sounds.borrow_mut().push(call);
    let reserve = move || frame.sounds.map_or(0, atlas_script_as::Sounds::reserve);
    let calls = [
        scope.create_function(move |_, sound: String| {
            let handle = reserve();
            push(SoundCall::Play {
                handle,
                sound,
                position: None,
            });
            Ok(handle)
        })?,
        scope.create_function(move |_, (sound, x, y, z): (String, f64, f64, f64)| {
            let handle = reserve();
            push(SoundCall::Play {
                handle,
                sound,
                position: Some([x, y, z]),
            });
            Ok(handle)
        })?,
        scope.create_function(move |_, h: u64| {
            push(SoundCall::Stop(h));
            Ok(())
        })?,
        scope.create_function(move |_, (h, v): (u64, f64)| {
            push(SoundCall::Volume(h, v));
            Ok(())
        })?,
        scope.create_function(move |_, (h, p): (u64, f64)| {
            push(SoundCall::Pitch(h, p));
            Ok(())
        })?,
        scope.create_function(move |_, (h, x, y, z): (u64, f64, f64, f64)| {
            push(SoundCall::Position(h, [x, y, z]));
            Ok(())
        })?,
        scope.create_function(move |_, (h, bus): (u64, String)| {
            push(SoundCall::Bus(h, bus));
            Ok(())
        })?,
        scope.create_function(move |_, h: u64| Ok(frame.sounds.is_some_and(|s| s.playing(h))))?,
        scope.create_function(move |_, h: u64| {
            let clip = frame.sounds.and_then(|s| s.clip(h));
            Ok(clip.map_or(-1, i64::from))
        })?,
    ];
    for (name, call) in SOUND_CALLS.iter().zip(calls) {
        host.raw_set(*name, call)?;
    }
    Ok(())
}

/// Sets the save calls of a tick in `host`, with the semantics of the `.as` ones: a request
/// says whether the run took it and waits in `saves` until the call ends well.
fn save_calls<'scope, 'env: 'scope>(
    scope: &'scope mlua::Scope<'scope, 'env>,
    host: &Table,
    frame: &'env Frame<'env>,
    saves: &'env RefCell<Vec<SaveCall>>,
) -> mlua::Result<()> {
    let ask = move |call: SaveCall, slot: &str| {
        let accepted = frame.saves.is_some_and(|s| s.accepts(slot));
        if accepted {
            saves.borrow_mut().push(call);
        }
        accepted
    };
    let calls = [
        scope
            .create_function(move |_, slot: String| Ok(ask(SaveCall::Save(slot.clone()), &slot)))?,
        scope
            .create_function(move |_, slot: String| Ok(ask(SaveCall::Load(slot.clone()), &slot)))?,
        scope.create_function(move |_, slot: String| {
            Ok(ask(SaveCall::Delete(slot.clone()), &slot))
        })?,
        scope.create_function(move |_, slot: String| {
            Ok(frame.saves.is_some_and(|s| s.exists(&slot)))
        })?,
    ];
    for (name, call) in SAVE_CALLS.iter().zip(calls) {
        host.raw_set(*name, call)?;
    }
    Ok(())
}

/// Sets the animation calls of a tick in `host`, with the semantics of the `.as` ones: a
/// request waits in `anims` until the call ends well. The `.as` compiler checks the arguments'
/// kinds; here an argument of another kind (Lua would convert a string to a number, or any
/// value to a boolean) fails the call with `ATL-LUA-0010`.
fn anim_calls<'scope, 'env: 'scope>(
    scope: &'scope mlua::Scope<'scope, 'env>,
    host: &Table,
    file: &'env str,
    anims: &'env RefCell<Vec<AnimCall>>,
) -> mlua::Result<()> {
    let refuse = move |call: &str, at: usize, value: &Value, want: &str| {
        raise(AtlasError::coded(Diagnostic::new(
            &BAD_VALUE,
            &[
                ("script", file.to_owned()),
                ("field", format!("the argument {at} of {call}")),
                ("found", found(value)),
                ("expected", want.to_owned()),
            ],
        )))
    };
    let name = move |call: &str, value: &Value| match value {
        Value::String(s) => Ok(s.to_string_lossy()),
        other => Err(refuse(call, 1, other, "a parameter name")),
    };
    let calls = [
        scope.create_function(move |_, (param, value): (Value, Value)| {
            let call = ANIM_CALLS[0];
            let param = name(call, &param)?;
            let value = match value {
                Value::Number(f) => f,
                Value::Integer(i) => i as f64,
                other => return Err(refuse(call, 2, &other, "a number")),
            };
            anims.borrow_mut().push(AnimCall::Float(param, value));
            Ok(())
        })?,
        scope.create_function(move |_, (param, value): (Value, Value)| {
            let call = ANIM_CALLS[1];
            let param = name(call, &param)?;
            let Value::Boolean(value) = value else {
                return Err(refuse(call, 2, &value, "a boolean"));
            };
            anims.borrow_mut().push(AnimCall::Bool(param, value));
            Ok(())
        })?,
        scope.create_function(move |_, param: Value| {
            let param = name(ANIM_CALLS[2], &param)?;
            anims.borrow_mut().push(AnimCall::Trigger(param));
            Ok(())
        })?,
    ];
    for (name, call) in ANIM_CALLS.iter().zip(calls) {
        host.raw_set(*name, call)?;
    }
    Ok(())
}

impl LuaSystem {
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
        self.run_with(world, types, frame, None)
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
        self.run_with(world, types, frame, Some(anims))
    }

    fn run_with(
        &mut self,
        world: &mut World,
        types: &TypeRegistry,
        frame: &Frame<'_>,
        anims: Option<&dyn AnimParams>,
    ) -> Vec<ScriptFailure> {
        let targets = self.targets(world, types);
        let mut failures = Vec::new();
        let this = &*self;
        // The screens the running call asked for (`ui_show`, `ui_hide`), in call order; they
        // reach the interface only when the call ends well.
        let asked: RefCell<Vec<(String, bool)>> = RefCell::new(Vec::new());
        // The sound requests of the running call, sent only when it ends well.
        let sounds: RefCell<Vec<SoundCall>> = RefCell::new(Vec::new());
        // The save requests of the running call, sent only when it ends well.
        let saves: RefCell<Vec<SaveCall>> = RefCell::new(Vec::new());
        // The animation requests of the running call, sent only when it ends well.
        let animated: RefCell<Vec<AnimCall>> = RefCell::new(Vec::new());
        let scoped = this.lua.scope(|scope| {
            sound_calls(scope, &this.host, frame, &sounds)?;
            save_calls(scope, &this.host, frame, &saves)?;
            anim_calls(scope, &this.host, &this.file, &animated)?;
            this.host
                .raw_set("dt", scope.create_function(|_, ()| Ok(frame.dt))?)?;
            for (index, name) in ACTION_CALLS.iter().enumerate() {
                let call = scope.create_function(move |_, action: String| {
                    let state = (frame.actions)(&action);
                    Ok(match index {
                        0 => Value::Number(state.value),
                        1 => Value::Boolean(state.down),
                        2 => Value::Boolean(state.pressed),
                        _ => Value::Boolean(state.released),
                    })
                })?;
                this.host.raw_set(*name, call)?;
            }
            // A button's event is the input action `ui:<name>`, pressed for one tick.
            let event = scope.create_function(|_, name: String| {
                Ok((frame.actions)(&format!("{UI_EVENT_PREFIX}{name}")).pressed)
            })?;
            this.host.raw_set(UI_CALLS[0], event)?;
            for (name, visible) in [(UI_CALLS[1], true), (UI_CALLS[2], false)] {
                let asked = &asked;
                let call = scope.create_function(move |_, screen: String| {
                    let known = frame.screens.is_some_and(|s| s.has(&screen));
                    if known {
                        asked.borrow_mut().push((screen, visible));
                    }
                    Ok(known)
                })?;
                this.host.raw_set(name, call)?;
            }
            for entity in targets {
                asked.borrow_mut().clear();
                sounds.borrow_mut().clear();
                saves.borrow_mut().clear();
                animated.borrow_mut().clear();
                match this.call(world, types, entity) {
                    Ok(()) => {
                        if let Some(screens) = frame.screens {
                            for (name, visible) in asked.borrow_mut().drain(..) {
                                screens.set(&name, visible);
                            }
                        }
                        let calls = std::mem::take(&mut *sounds.borrow_mut());
                        if let (Some(played), false) = (frame.sounds, calls.is_empty()) {
                            played.send(calls);
                        }
                        let asked = std::mem::take(&mut *saves.borrow_mut());
                        if let (Some(slots), false) = (frame.saves, asked.is_empty()) {
                            slots.send(asked);
                        }
                        let calls = std::mem::take(&mut *animated.borrow_mut());
                        if let (Some(anims), false) = (anims, calls.is_empty()) {
                            anims.send(entity, calls);
                        }
                    }
                    Err(error) => failures.push(ScriptFailure { entity, error }),
                }
            }
            Ok(())
        });
        let calls = ACTION_CALLS
            .into_iter()
            .chain(UI_CALLS)
            .chain(SOUND_CALLS)
            .chain(SAVE_CALLS)
            .chain(ANIM_CALLS);
        for name in std::iter::once("dt").chain(calls) {
            if let Err(error) = this.host.raw_set(name, Value::Nil) {
                failures.push(ScriptFailure {
                    entity: None,
                    error: this.refusal(&error),
                });
            }
        }
        if let Err(error) = scoped {
            failures.push(ScriptFailure {
                entity: None,
                error: this.refusal(&error),
            });
        }
        failures
    }

    fn refusal(&self, error: &mlua::Error) -> AtlasError {
        call_refusal(error, &self.file, &self.budget, self.limits.memory)
    }

    /// One call of `tick` for `entity`; its writes reach the world only when it ends well.
    fn call(&self, world: &mut World, types: &TypeRegistry, entity: Option<Entity>) -> Result<()> {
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
        self.tick.call::<()>(e.clone()).map_err(lua_error)?;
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

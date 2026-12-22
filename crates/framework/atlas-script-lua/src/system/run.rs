//! Running a loaded Lua script over a world: the entity tables, the host calls of the tick, and
//! the writes applied when a call ends well.

use std::cell::{Cell, RefCell};

use atlas_core::{AtlasError, Diagnostic, Result};
use atlas_ecs::{Entity, World};
use atlas_lang::Type;
use atlas_reflect::{Reflect, TypeRegistry, Value as Data};
use atlas_script_as::{
    AnimCall, AnimParams, BodyIs, EntitySinks, Frame, PhysicsCalls, Pointer, SaveCall,
    ScriptFailure, SettingWrites, SoundCall, ValueWrites, BODY_CALLS, CONTACT_CALLS, GAME_CALLS,
    LOG_CALLS, PHYSICS_CALLS, POINTER_CALLS, SETTING_CALLS, SPAWN_CALLS, UI_EVENT_PREFIX,
    VALUE_CALLS,
};
use mlua::{Function, Lua, Table, Value};

use super::LuaSystem;
use crate::errors::BAD_VALUE;
use crate::sandbox::{call_refusal, raise};

mod bodies;
mod contacts;
mod log;
mod settings;
mod spawn;
mod values;

/// The parts of an action a tick reads, by host call.
const ACTION_CALLS: [&str; 4] = [
    "action_value",
    "action_down",
    "action_pressed",
    "action_released",
]; // fixed: the action host calls of slice S4, the same for both languages
/// The game interface's host calls: a button's event, showing and hiding a screen, and whether
/// a screen is shown.
const UI_CALLS: [&str; 4] = ["ui_event", "ui_show", "ui_hide", "ui_shown"]; // fixed: the host calls of the game interface v0 and GS-1a, the same for both languages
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
/// The save calls: save (the whole run, or what a save kind keeps), load and delete a slot,
/// whether a slot has a save, and whether the run began from one.
const SAVE_CALLS: [&str; 6] = [
    "save_slot",
    "save_slot_as",
    "load_slot",
    "delete_slot",
    "slot_exists",
    "run_from_save",
]; // fixed: the save calls of the `.as` scripts, with the same semantics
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
    let ask = move |call: SaveCall| {
        let accepted = frame.saves.is_some_and(|s| s.takes(&call));
        if accepted {
            saves.borrow_mut().push(call);
        }
        accepted
    };
    let calls = [
        scope.create_function(move |_, slot: String| Ok(ask(SaveCall::Save(slot))))?,
        scope.create_function(move |_, (slot, kind): (String, String)| {
            Ok(ask(SaveCall::SaveAs(slot, kind)))
        })?,
        scope.create_function(move |_, slot: String| Ok(ask(SaveCall::Load(slot))))?,
        scope.create_function(move |_, slot: String| Ok(ask(SaveCall::Delete(slot))))?,
        scope.create_function(move |_, slot: String| {
            Ok(frame.saves.is_some_and(|s| s.exists(&slot)))
        })?,
        scope.create_function(move |_, ()| {
            let began = atlas_script_as::Saves::began_from_save;
            Ok(frame.saves.is_some_and(began))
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

/// Sets the pointer calls of a tick in `host`, with the semantics of the `.as` ones:
/// `pointer_hold(hold)` keeps the wish in `wish` until the call ends well and returns whether
/// the run holds the pointer from now on (`false` for a release or when it cannot hold it);
/// `pointer_held()` returns whether it is held. An argument that is not a boolean fails the call
/// with `ATL-LUA-0010`.
fn pointer_calls<'scope, 'env: 'scope>(
    scope: &'scope mlua::Scope<'scope, 'env>,
    host: &Table,
    file: &'env str,
    pointer: Option<&'env dyn Pointer>,
    wish: &'env Cell<Option<bool>>,
) -> mlua::Result<()> {
    let ask = scope.create_function(move |_, value: Value| {
        let Value::Boolean(hold) = value else {
            return Err(raise(AtlasError::coded(Diagnostic::new(
                &BAD_VALUE,
                &[
                    ("script", file.to_owned()),
                    ("field", format!("the argument 1 of {}", POINTER_CALLS[0])),
                    ("found", found(&value)),
                    ("expected", "a boolean".to_owned()),
                ],
            ))));
        };
        wish.set(Some(hold));
        Ok(hold && pointer.is_some_and(Pointer::grants))
    })?;
    host.raw_set(POINTER_CALLS[0], ask)?;
    let answer = scope.create_function(move |_, ()| Ok(pointer.is_some_and(Pointer::held)))?;
    host.raw_set(POINTER_CALLS[1], answer)?;
    Ok(())
}

/// The requests of the running call, in call order, sent only when it ends well: the screens it
/// showed or hid, its sounds, its save slots, its animation parameters, its body requests, its
/// last pointer wish, its game value writes and its game wishes (the last pause, a quit).
#[derive(Default)]
struct Pending {
    asked: RefCell<Vec<(String, bool)>>,
    sounds: RefCell<Vec<SoundCall>>,
    saves: RefCell<Vec<SaveCall>>,
    animated: RefCell<Vec<AnimCall>>,
    bodies: RefCell<PhysicsCalls>,
    wish: Cell<Option<bool>>,
    values: RefCell<ValueWrites>,
    settings: RefCell<SettingWrites>,
    game: Cell<atlas_script_as::GameWishes>,
    spawns: RefCell<atlas_script_as::SpawnCalls>,
}

impl Pending {
    /// Forgets the requests of the last call (one that failed sends none).
    fn clear(&self) {
        self.asked.borrow_mut().clear();
        self.sounds.borrow_mut().clear();
        self.saves.borrow_mut().clear();
        self.animated.borrow_mut().clear();
        self.bodies.borrow_mut().clear();
        self.wish.set(None);
        self.values.borrow_mut().clear();
        self.settings.borrow_mut().clear();
        self.game.take();
        self.spawns.borrow_mut().clear();
    }

    /// Sends the requests of a call for `entity` that ended well.
    fn send(&self, frame: &Frame<'_>, sinks: EntitySinks<'_>, entity: Option<Entity>) {
        if let Some(screens) = frame.screens {
            for (name, visible) in self.asked.borrow_mut().drain(..) {
                screens.set(&name, visible);
            }
        }
        let calls = std::mem::take(&mut *self.sounds.borrow_mut());
        if let (Some(played), false) = (frame.sounds, calls.is_empty()) {
            played.send(calls);
        }
        let asked = std::mem::take(&mut *self.saves.borrow_mut());
        if let (Some(slots), false) = (frame.saves, asked.is_empty()) {
            slots.send(asked);
        }
        let calls = std::mem::take(&mut *self.animated.borrow_mut());
        if let (Some(anims), false) = (sinks.anims, calls.is_empty()) {
            anims.send(entity, calls);
        }
        self.bodies.borrow_mut().send(sinks.bodies, entity);
        if let (Some(pointer), Some(hold)) = (sinks.pointer, self.wish.take()) {
            pointer.send(hold);
        }
        self.values.borrow_mut().send(sinks.values);
        self.settings.borrow_mut().send(sinks.settings);
        self.game.take().send(sinks.game);
    }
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
        let paused = sinks.game.is_some_and(atlas_script_as::GamePause::paused);
        let Some(entry) = (if paused { &self.paused } else { &self.tick }) else {
            return Vec::new();
        };
        let targets = self.targets(world, types);
        let mut failures = Vec::new();
        let this = &*self;
        let pending = Pending::default();
        // The entity of the running call.
        let current: Cell<Option<Entity>> = Cell::new(None);
        // What its body will be when it has none yet: the scoped calls cannot read the world.
        let coming = Cell::new(BodyIs::None);
        let scoped = this.lua.scope(|scope| {
            sound_calls(scope, &this.host, frame, &pending.sounds)?;
            save_calls(scope, &this.host, frame, &pending.saves)?;
            anim_calls(scope, &this.host, &this.file, &pending.animated)?;
            let file = &this.file;
            let of = bodies::Running {
                bodies: sinks.bodies,
                entity: &current,
                coming: &coming,
                paused,
            };
            bodies::body_calls(scope, &this.host, file, of, &pending.bodies)?;
            pointer_calls(scope, &this.host, file, sinks.pointer, &pending.wish)?;
            values::value_calls(scope, &this.host, file, sinks.values, &pending.values)?;
            settings::setting_calls(scope, &this.host, file, sinks.settings, &pending.settings)?;
            values::game_calls(scope, &this.host, file, sinks.game, &pending.game)?;
            contacts::contact_calls(scope, &this.host, file, sinks.contacts, &current)?;
            spawn::spawn_calls(scope, &this.host, file, sinks.spawns, &pending.spawns)?;
            log::log_calls(scope, &this.host, file, sinks.log, &current)?;
            values::shown_call(scope, &this.host, file, frame, UI_CALLS[3])?;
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
                let asked = &pending.asked;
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
                // An entity a call before despawned (SPN-4) has no call.
                if entity.is_some_and(|e| !world.is_alive(e)) {
                    continue;
                }
                pending.clear();
                current.set(entity);
                coming.set(match (sinks.bodies, entity) {
                    (Some(bodies), Some(entity)) if !bodies.has(entity) => {
                        bodies.coming(world, entity)
                    }
                    _ => BodyIs::None,
                });
                let result = this.call(world, types, entity, entry).and_then(|()| {
                    pending.send(frame, sinks, entity);
                    pending.spawns.borrow_mut().send(sinks.spawns, world)
                });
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
        let calls = ACTION_CALLS
            .into_iter()
            .chain(UI_CALLS)
            .chain(SOUND_CALLS)
            .chain(SAVE_CALLS)
            .chain(ANIM_CALLS)
            .chain(BODY_CALLS)
            .chain(PHYSICS_CALLS.map(|(name, _)| name))
            .chain(POINTER_CALLS)
            .chain(VALUE_CALLS)
            .chain(SETTING_CALLS)
            .chain(GAME_CALLS)
            .chain(CONTACT_CALLS)
            .chain(SPAWN_CALLS)
            .chain(LOG_CALLS);
        for name in std::iter::once("dt").chain(calls) {
            if let Err(error) = self.host.raw_set(name, Value::Nil) {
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

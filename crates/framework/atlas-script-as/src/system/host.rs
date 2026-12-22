//! The host of one call into an `.as` script: it answers the imports the script was linked to
//! and keeps what the call asked for until it ends well.

use atlas_core::{AtlasError, Result};
use atlas_ecs::{Entity, World};
use atlas_lang::{Type, Value};
use atlas_reflect::{Reflect, TypeRegistry, Value as Data};
use atlas_vm::Host;

use super::{AnimCall, AnimParams, Field, Frame, Link, Part, SaveCall, SoundCall, Sounds};
use crate::bodies::Bodies;
use crate::contacts::Contacts;
use crate::game::{GamePause, GameWishes};
use crate::log::{bad_category, call_level, level_named, ScriptLog};
use crate::physics_calls::{script_numbers, BodyIs, PhysicsCalls, PhysicsContext};
use crate::pointer::Pointer;
use crate::run_settings::{RunSettings, SettingWrites};
use crate::sema::View;
use crate::spawn::{SpawnCalls, Spawner};
use crate::values::{GameValues, ValueWrites};

/// The host of one call: the entity's components through reflection, the input of the tick.
pub(super) struct EcsHost<'a> {
    pub(super) world: &'a mut World,
    pub(super) types: &'a TypeRegistry,
    pub(super) entity: Option<Entity>,
    pub(super) views: &'a [View],
    pub(super) fields: &'a [Field],
    pub(super) links: &'a [Link],
    pub(super) frame: &'a Frame<'a>,
    /// Writes of this call by field index, applied when it ends well (a few per call, so a
    /// list searched in order beats a map).
    pub(super) pending: Vec<(usize, Value)>,
    /// Screens this call shows or hides, in order, applied when it ends well.
    pub(super) screens: Vec<(String, bool)>,
    /// Sound requests of this call, in order, sent when it ends well.
    pub(super) sounds: Vec<SoundCall>,
    /// Save requests of this call, in order, sent when it ends well.
    pub(super) saves: Vec<SaveCall>,
    /// Where animation requests go; `None` drops them.
    pub(super) anims: Option<&'a dyn AnimParams>,
    /// Animation requests of this call, in order, sent when it ends well.
    pub(super) anim_calls: Vec<AnimCall>,
    /// The bodies casts and reads ask and requests go to; `None` refuses the requests.
    pub(super) bodies: Option<&'a dyn Bodies>,
    /// Body requests of this call, in order, sent when it ends well, and its last hit.
    pub(super) physics: PhysicsCalls,
    /// Where the pointer wish goes; `None` answers `false`.
    pub(super) pointer: Option<&'a dyn Pointer>,
    /// The last pointer wish of this call, sent when it ends well.
    pub(super) wish: Option<bool>,
    /// The run's game values; `None` refuses writes and reads the defaults.
    pub(super) values: Option<&'a dyn GameValues>,
    /// Value writes of this call, in order, sent when it ends well.
    pub(super) value_writes: ValueWrites,
    /// The settings of the person who plays; `None` refuses changes and reads the defaults.
    pub(super) settings: Option<&'a dyn RunSettings>,
    /// Setting changes of this call, in order, sent when it ends well.
    pub(super) setting_writes: SettingWrites,
    /// The run's game pause; `None` is never paused and refuses a pause.
    pub(super) game: Option<&'a dyn GamePause>,
    /// The last pause wish of this call, sent when it ends well.
    pub(super) wishes: GameWishes,
    /// The contacts of the newest physics step; `None` counts none.
    pub(super) contacts: Option<&'a dyn Contacts>,
    /// The run's spawns; `None` answers `-1` and `false`.
    pub(super) spawns: Option<&'a dyn Spawner>,
    /// Spawn requests of this call, carried out when it ends well.
    pub(super) spawn_calls: SpawnCalls,
    /// The run's log; `None` writes nothing and answers `false`.
    pub(super) log: Option<&'a dyn ScriptLog>,
}

pub(super) fn internal(what: String) -> AtlasError {
    AtlasError::Internal(what)
}

/// A reflected value as a script value of type `ty`.
fn to_script(data: &Data, ty: Type) -> Option<Value> {
    Some(match (ty, data) {
        (Type::Bool, Data::Bool(b)) => Value::Bool(*b),
        (Type::I32, Data::Int(i)) => Value::I32(i32::try_from(*i).ok()?),
        (Type::I64, Data::Int(i)) => Value::I64(*i),
        (Type::U32, Data::UInt(u)) => Value::U32(u32::try_from(*u).ok()?),
        (Type::U64, Data::UInt(u)) => Value::U64(*u),
        (Type::F32, Data::Float(f)) => Value::F32(*f as f32),
        (Type::F64, Data::Float(f)) => Value::F64(*f),
        _ => return None,
    })
}

/// A script value as a reflected value.
fn to_data(value: Value) -> Data {
    match value {
        Value::Bool(b) => Data::Bool(b),
        Value::I32(i) => Data::Int(i64::from(i)),
        Value::I64(i) => Data::Int(i),
        Value::U32(u) => Data::UInt(u64::from(u)),
        Value::U64(u) => Data::UInt(u),
        Value::F32(f) => Data::Float(f64::from(f)),
        Value::F64(f) => Data::Float(f),
    }
}

impl<'a> EcsHost<'a> {
    fn entity(&self) -> Result<Entity> {
        self.entity
            .ok_or_else(|| internal("a component field read outside an entity".to_owned()))
    }

    fn field(&self, index: usize) -> Result<(&'a Field, &'a str)> {
        let field = self
            .fields
            .get(index)
            .ok_or_else(|| internal(format!("field {index} is not linked")))?;
        let view = self
            .views
            .get(field.view)
            .ok_or_else(|| internal(format!("view {} is not declared", field.view)))?;
        Ok((field, view.component.as_str()))
    }

    fn read(&self, index: usize, ty: Type) -> Result<Value> {
        if let Some((_, value)) = self.pending.iter().find(|(i, _)| *i == index) {
            return Ok(*value);
        }
        let (field, component) = self.field(index)?;
        let mut at: &dyn Reflect = self
            .types
            .component(self.world, self.entity()?, component)?;
        for segment in &field.segments {
            at = at
                .field(segment)
                .ok_or_else(|| internal(format!("{component} has no field {}", field.path)))?;
        }
        to_script(&at.to_value(), ty)
            .ok_or_else(|| internal(format!("{component}.{} is not a {}", field.path, ty.name())))
    }

    /// Applies the writes of a call that ended well, in field order.
    pub(super) fn commit(&mut self) -> Result<()> {
        self.pending.sort_unstable_by_key(|(i, _)| *i);
        for k in 0..self.pending.len() {
            let Some(&(index, value)) = self.pending.get(k) else {
                break;
            };
            let entity = self.entity()?;
            let (field, component) = self.field(index)?;
            self.types.set_component_path(
                self.world,
                entity,
                component,
                &field.path,
                &to_data(value),
            )?;
        }
        self.pending.clear();
        if let Some(screens) = self.frame.screens {
            for (name, visible) in std::mem::take(&mut self.screens) {
                screens.set(&name, visible);
            }
        }
        if let (Some(sounds), false) = (self.frame.sounds, self.sounds.is_empty()) {
            sounds.send(std::mem::take(&mut self.sounds));
        }
        if let (Some(saves), false) = (self.frame.saves, self.saves.is_empty()) {
            saves.send(std::mem::take(&mut self.saves));
        }
        if let (Some(anims), false) = (self.anims, self.anim_calls.is_empty()) {
            anims.send(self.entity, std::mem::take(&mut self.anim_calls));
        }
        self.physics.send(self.bodies, self.entity);
        if let (Some(pointer), Some(hold)) = (self.pointer, self.wish.take()) {
            pointer.send(hold);
        }
        self.value_writes.send(self.values);
        self.setting_writes.send(self.settings);
        self.wishes.send(self.game);
        self.spawn_calls.send(self.spawns, self.world)
    }

    /// The run and the entity the body calls of this call are made for.
    fn physics_context(&self) -> PhysicsContext<'a> {
        let coming = match (self.bodies, self.entity) {
            (Some(bodies), Some(entity)) if !bodies.has(entity) => {
                bodies.coming(self.world, entity)
            }
            _ => BodyIs::None,
        };
        PhysicsContext {
            bodies: self.bodies,
            entity: self.entity,
            coming,
            paused: self.game.is_some_and(GamePause::paused),
        }
    }

    /// A contact call (GS-3b) for the entity of this call.
    fn contact(&self, at: usize, layer: Option<&str>, args: &[Value]) -> Result<Value> {
        crate::contacts::script_answer((self.contacts, self.entity), at, layer, args)
    }

    /// `ui_shown` of the screen `name` (`false` without screens).
    fn shown(&self, name: &str) -> bool {
        self.frame.screens.is_some_and(|s| s.shown(name))
    }

    /// `spawn` (the handle, or `-1`) or `despawn` (whether the request was taken), kept until
    /// the call ends well; `preload`, asked at once, answers nothing.
    fn spawn_call(&mut self, link: &Link, args: &[Value]) -> Result<Option<Value>> {
        match (link, args) {
            (Link::Spawn(prefab), [Value::F64(x), Value::F64(y), Value::F64(z)]) => Ok(Some(
                Value::I64(self.spawn_calls.spawn(self.spawns, prefab, [*x, *y, *z])),
            )),
            (Link::Despawn, [Value::I64(id)]) => Ok(Some(Value::Bool(
                self.spawn_calls.despawn(self.spawns, *id),
            ))),
            (Link::Preload(prefab), []) => {
                SpawnCalls::preload(self.spawns, prefab);
                Ok(None)
            }
            _ => Err(internal("a spawn call has the wrong arguments".to_owned())),
        }
    }

    /// A log line of `call` (LOG-6), written at once: the log never reaches the simulation.
    fn log_line(
        &self,
        call: &str,
        category: &std::result::Result<String, String>,
        text: &str,
    ) -> Result<()> {
        let category = category.as_ref().map_err(|name| bad_category(call, name))?;
        if let (Some(log), Some(level)) = (self.log, call_level(call)) {
            log.write(level, category, self.entity, text);
        }
        Ok(())
    }

    /// `log_enabled` of the level `level` in `category`.
    fn log_enabled(
        &self,
        level: &str,
        category: &std::result::Result<String, String>,
    ) -> Result<Value> {
        let call = crate::LOG_CALLS[5];
        let level = level_named(call, level)?;
        let category = category.as_ref().map_err(|name| bad_category(call, name))?;
        Ok(Value::Bool(
            self.log.is_some_and(|log| log.enabled(level, category)),
        ))
    }

    /// `pointer_hold` (keeps the call's wish; whether the run holds the pointer from now on) or
    /// `pointer_held`.
    fn pointer_call(&mut self, link: &Link, args: &[Value]) -> Result<Value> {
        if *link == Link::PointerHeld {
            return Ok(Value::Bool(self.pointer.is_some_and(Pointer::held)));
        }
        let [Value::Bool(hold)] = args else {
            return Err(internal("pointer_hold takes one bool".to_owned()));
        };
        self.wish = Some(*hold);
        Ok(Value::Bool(
            *hold && self.pointer.is_some_and(Pointer::grants),
        ))
    }

    /// A sound request of this call, or the result of a play or a question.
    fn sound(&mut self, link: &Link, args: &[Value]) -> Result<Option<Value>> {
        let handle = |at: usize| match args.get(at) {
            Some(Value::U64(h)) => Ok(*h),
            _ => Err(internal(format!("sound argument {at} is not a handle"))),
        };
        let number = |at: usize| match args.get(at) {
            Some(Value::F64(f)) => Ok(*f),
            _ => Err(internal(format!("sound argument {at} is not a number"))),
        };
        let point = |from: usize| {
            Ok::<_, AtlasError>([number(from)?, number(from + 1)?, number(from + 2)?])
        };
        let call = match link {
            Link::SoundPlay(sound, at) => {
                let position = if *at { Some(point(0)?) } else { None };
                let handle = self.frame.sounds.map_or(0, Sounds::reserve);
                self.sounds.push(SoundCall::Play {
                    handle,
                    sound: sound.clone(),
                    position,
                });
                return Ok(Some(Value::U64(handle)));
            }
            Link::SoundPlaying => {
                let handle = handle(0)?;
                let playing = self.frame.sounds.is_some_and(|s| s.playing(handle));
                return Ok(Some(Value::Bool(playing)));
            }
            Link::SoundClip => {
                let handle = handle(0)?;
                let clip = self.frame.sounds.and_then(|s| s.clip(handle));
                let place = clip.and_then(|c| i32::try_from(c).ok()).unwrap_or(-1);
                return Ok(Some(Value::I32(place)));
            }
            Link::SoundStop => SoundCall::Stop(handle(0)?),
            Link::SoundVolume => SoundCall::Volume(handle(0)?, number(1)?),
            Link::SoundPitch => SoundCall::Pitch(handle(0)?, number(1)?),
            Link::SoundPosition => SoundCall::Position(handle(0)?, point(1)?),
            Link::SoundBus(bus) => SoundCall::Bus(handle(0)?, bus.clone()),
            _ => return Err(internal("not a sound call".to_owned())),
        };
        self.sounds.push(call);
        Ok(None)
    }

    /// Answers a call of the save slots: what a script asks waits until its call ends well.
    fn save(&mut self, link: &Link) -> Result<Value> {
        let Some(saves) = self.frame.saves else {
            return Ok(Value::Bool(false));
        };
        Ok(Value::Bool(match link {
            Link::Save(call) => {
                let accepted = saves.takes(call);
                if accepted {
                    self.saves.push(call.clone());
                }
                accepted
            }
            Link::SlotExists(slot) => saves.exists(slot),
            Link::FromSave => saves.began_from_save(),
            _ => return Err(internal("not a save call".to_owned())),
        }))
    }
}

impl Host for EcsHost<'_> {
    fn call(&mut self, index: usize, args: &[Value]) -> Result<Option<Value>> {
        let link = self
            .links
            .get(index)
            .ok_or_else(|| internal(format!("import {index} is not linked")))?;
        Ok(match link {
            Link::Dt => Some(Value::F64(self.frame.dt)),
            Link::Trig(cosine) => {
                let [Value::F64(angle)] = args else {
                    return Err(internal("sin and cos take one number".to_owned()));
                };
                Some(Value::F64(if *cosine {
                    atlas_math::det::cos(*angle)
                } else {
                    atlas_math::det::sin(*angle)
                }))
            }
            Link::Action(part, name) => {
                let state = (self.frame.actions)(name);
                Some(match part {
                    Part::Value => Value::F64(state.value),
                    Part::Down => Value::Bool(state.down),
                    Part::Pressed => Value::Bool(state.pressed),
                    Part::Released => Value::Bool(state.released),
                })
            }
            Link::Screen(visible, name) => {
                let known = self.frame.screens.is_some_and(|s| s.has(name));
                if known {
                    self.screens.push((name.clone(), *visible));
                }
                Some(Value::Bool(known))
            }
            Link::SoundPlay(..)
            | Link::SoundStop
            | Link::SoundVolume
            | Link::SoundPitch
            | Link::SoundPosition
            | Link::SoundPlaying
            | Link::SoundClip
            | Link::SoundBus(_) => self.sound(link, args)?,
            Link::Save(_) | Link::SlotExists(_) | Link::FromSave => Some(self.save(link)?),
            Link::Anim(call) => {
                let call = match (call, args) {
                    (AnimCall::Float(name, _), [Value::F64(v)]) => {
                        AnimCall::Float(name.clone(), *v)
                    }
                    (AnimCall::Bool(name, _), [Value::Bool(b)]) => AnimCall::Bool(name.clone(), *b),
                    (AnimCall::Trigger(_), []) => call.clone(),
                    _ => return Err(internal("an animation call has the wrong arguments".into())),
                };
                if self.anims.is_some() {
                    self.anim_calls.push(call);
                }
                None
            }
            Link::Teleport => {
                let (with, numbers) = (self.physics_context(), script_numbers(args)?);
                Some(Value::Bool(self.physics.teleport(with, &numbers)))
            }
            Link::Physics(call, layers) => {
                let with = self.physics_context();
                self.physics.script_answer(with, *call, layers, args)?
            }
            Link::PointerHold | Link::PointerHeld => Some(self.pointer_call(link, args)?),
            Link::Shown(name) => Some(Value::Bool(self.shown(name))),
            Link::Value(name, call) => {
                Some(call.answer(self.values, &mut self.value_writes, name, args)?)
            }
            Link::Setting(call) => {
                Some(call.answer(self.settings, &mut self.setting_writes, args)?)
            }
            Link::Game(call) => Some(call.answer(self.game, &mut self.wishes, args)?),
            Link::Contact(at, layer) => Some(self.contact(*at, layer.as_deref(), args)?),
            Link::Spawn(_) | Link::Despawn | Link::Preload(_) => self.spawn_call(link, args)?,
            Link::Log(call, category, text) => {
                self.log_line(call, category, text)?;
                None
            }
            Link::LogEnabled(level, category) => Some(self.log_enabled(level, category)?),
            Link::Get(index, ty) => Some(self.read(*index, *ty)?),
            Link::Set(index, _) => {
                let [value] = args else {
                    return Err(internal(format!("set {index} takes one value")));
                };
                match self.pending.iter_mut().find(|(i, _)| i == index) {
                    Some((_, slot)) => *slot = *value,
                    None => self.pending.push((*index, *value)),
                }
                None
            }
        })
    }
}

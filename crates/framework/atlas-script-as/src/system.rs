//! A script is a system (ADR 0047 decision 2; script-vm-and-runtime sections 8, 12.3 and 12.4).
//!
//! A script's entry is `void tick(...)`; its parameters are the components it reads
//! (`const Tag& t`) and writes (`Mover& m`), and that list is its declared access, as a native
//! system's `reads` and `writes` are. The tick runs once per entity that has every declared
//! component, in entity order; a tick that declares none runs once. Each call has the step and
//! memory budgets of [`Limits`]. Writes go to the world only when the call ends well: a call that
//! fails (over budget, an arithmetic error) leaves the entity as it was and is returned as a
//! [`ScriptFailure`] naming the entity, and the next entity runs.

use std::collections::BTreeMap;

use atlas_core::{AtlasError, Diagnostic, Result};
use atlas_ecs::{Entity, World};
use atlas_lang::{Type, Value};
use atlas_reflect::{Reflect, TypeRegistry, Value as Data};
use atlas_vm::errors::{NOT_LINKED, NO_ENTRY};
use atlas_vm::{Entry, GlobalCarry, Globals, Host, Limits, Machine, Program};

use crate::bindings::{Bindings, ENTRY};
use crate::sema::{compile_with, View};

/// The state of one input action in the tick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ActionState {
    /// Value after the dead zone.
    pub value: f64,
    /// Held.
    pub down: bool,
    /// Went down since the previous tick.
    pub pressed: bool,
    /// Went up since the previous tick.
    pub released: bool,
}

/// What a tick of the scripts reads besides the world: its length and its input.
pub struct Frame<'a> {
    /// Seconds of simulated time since the system last ran.
    pub dt: f64,
    /// The state of an action by name (at rest when the tick has none).
    pub actions: &'a dyn Fn(&str) -> ActionState,
    /// The game interface's screens (`ui_show`, `ui_hide`); `None` when the run has none.
    pub screens: Option<&'a dyn UiScreens>,
    /// The sounds played from code (`sound_*`); `None` when the run has no sound.
    pub sounds: Option<&'a dyn Sounds>,
    /// The save slots (`save_slot`, `load_slot`, `delete_slot`, `slot_exists`); `None` when the
    /// run has no saves.
    pub saves: Option<&'a dyn Saves>,
}

/// The input action a button of the game interface raises for the event `name` is this prefix
/// and the name (`ui_event("start")` reads `ui:start`); `atlas-ui-runtime` uses the same.
pub const UI_EVENT_PREFIX: &str = "ui:"; // fixed: the event prefix of the game interface

/// The screens of the game interface a script shows and hides by name.
pub trait UiScreens {
    /// Whether a screen is called `name`.
    fn has(&self, name: &str) -> bool;
    /// Shows or hides the screen called `name` (the call that asked ended well).
    fn set(&self, name: &str, visible: bool);
}

/// A sound request of a script call, the same for the `.as` and Lua scripts. Handles are the
/// ones [`Sounds::reserve`] gave; positions are world coordinates.
#[derive(Clone, Debug, PartialEq)]
pub enum SoundCall {
    /// `sound_play` (no position) or `sound_play_at`.
    Play {
        /// The handle the call returned.
        handle: u64,
        /// The sound file or sound asset, relative to the project.
        sound: String,
        /// Where it sounds from.
        position: Option<[f64; 3]>,
    },
    /// `sound_stop`.
    Stop(u64),
    /// `sound_volume`.
    Volume(u64, f64),
    /// `sound_pitch`.
    Pitch(u64, f64),
    /// `sound_position`.
    Position(u64, [f64; 3]),
    /// `sound_bus` with the bus's name.
    Bus(u64, String),
}

/// The sounds of a run a script plays from code.
pub trait Sounds {
    /// The handle of the next sound a call starts (given at once, even if the call fails later).
    fn reserve(&self) -> u64;
    /// Whether the sound with this handle has not ended (`sound_playing`): a simulated fact,
    /// the same in a replay and with any output.
    fn playing(&self, handle: u64) -> bool;
    /// The place in its sound asset's list of the clip the sound chose (`sound_clip`); `None`
    /// when it is not known (the play is decided after the tick it was asked for in).
    fn clip(&self, handle: u64) -> Option<u32>;
    /// The requests of a call that ended well, in call order.
    fn send(&self, calls: Vec<SoundCall>);
}

/// A save request of a script call, the same for the `.as` and Lua scripts; the run carries
/// it out at the end of the tick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveCall {
    /// `save_slot`: save the world to the slot.
    Save(String),
    /// `load_slot`: load the world of the slot.
    Load(String),
    /// `delete_slot`: delete every file of the slot.
    Delete(String),
}

/// The save slots of a run, as scripts see them.
pub trait Saves {
    /// Whether `slot` is a slot name the run accepts (the call says `false` otherwise).
    fn accepts(&self, slot: &str) -> bool;
    /// Whether the slot has a save (`slot_exists`).
    fn exists(&self, slot: &str) -> bool;
    /// The requests of a call that ended well, in call order.
    fn send(&self, calls: Vec<SaveCall>);
}

/// An animation parameter request of a script call (AN-6): the parameter by the name the
/// entity's graph document gives it.
#[derive(Clone, Debug, PartialEq)]
pub enum AnimCall {
    /// `anim_set_float`.
    Float(String, f64),
    /// `anim_set_bool`.
    Bool(String, bool),
    /// `anim_trigger`.
    Trigger(String),
}

/// The animation graphs of a run, as scripts set their parameters.
pub trait AnimParams {
    /// The requests of a call that ended well, in call order, for the entity it ran for
    /// (`None` for a tick without components).
    fn send(&self, entity: Option<Entity>, calls: Vec<AnimCall>);
}

/// A call into the script that failed.
#[derive(Debug)]
pub struct ScriptFailure {
    /// The entity the call ran for (`None` for a tick without components).
    pub entity: Option<Entity>,
    /// The refusal (`ATL-SCR-*`) with the script's name in its context (`script`).
    pub error: AtlasError,
}

/// Which part of an action a host call reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Value,
    Down,
    Pressed,
    Released,
}

/// What an import of the program is linked to.
#[derive(Clone, Debug, PartialEq)]
enum Link {
    Dt,
    /// `sin` (`false`) or `cos` (`true`) of `atlas_math::det`.
    Trig(bool),
    Action(Part, String),
    Screen(bool, String),
    /// `sound_play` or, with `true`, `sound_play_at` of this file.
    SoundPlay(String, bool),
    SoundStop,
    SoundVolume,
    SoundPitch,
    SoundPosition,
    SoundPlaying,
    SoundClip,
    /// `sound_bus` to this bus.
    SoundBus(String),
    /// `save_slot`, `load_slot` or `delete_slot` of this slot (the request with its name).
    Save(SaveCall),
    /// `slot_exists` of this slot.
    SlotExists(String),
    /// `anim_set_float`, `anim_set_bool` or `anim_trigger` of this parameter (the value is the
    /// call's argument).
    Anim(AnimCall),
    /// Reads the field at this index of [`ScriptSystem::fields`].
    Get(usize, Type),
    /// Writes the field at this index.
    Set(usize, Type),
}

/// A link before the component fields are numbered: a field access names its view and path.
enum Linked {
    Done(Link),
    Get(usize, String, Type),
    Set(usize, String, Type),
}

/// A component field the script reads or writes, resolved when it loads: the view (parameter)
/// it belongs to and its path, split once.
#[derive(Debug)]
struct Field {
    view: usize,
    path: String,
    segments: Vec<String>,
}

/// The program of a script with its module variables, kept from call to call, and its entry
/// found at load.
#[derive(Debug)]
struct Code {
    program: Program,
    entry: Entry,
    globals: Option<Globals>,
    limits: Limits,
}

/// A loaded script, ready to run as a system.
#[derive(Debug)]
pub struct ScriptSystem {
    file: String,
    code: Code,
    views: Vec<View>,
    fields: Vec<Field>,
    links: Vec<Link>,
}

fn refuse(info: &atlas_core::ErrorInfo, args: &[(&str, String)]) -> AtlasError {
    AtlasError::coded(Diagnostic::new(info, args))
}

/// The link of the import called `name` (`dt`, `action_down:jump`, `get:Mover.count`).
fn link(name: &str, views: &[View], ty: Option<Type>, params: &[Type]) -> Option<Linked> {
    let fixed = match name {
        "dt" => Some(Link::Dt),
        "sin" => Some(Link::Trig(false)),
        "cos" => Some(Link::Trig(true)),
        "sound_stop" => Some(Link::SoundStop),
        "sound_volume" => Some(Link::SoundVolume),
        "sound_pitch" => Some(Link::SoundPitch),
        "sound_position" => Some(Link::SoundPosition),
        "sound_playing" => Some(Link::SoundPlaying),
        "sound_clip" => Some(Link::SoundClip),
        _ => None,
    };
    if let Some(link) = fixed {
        return Some(Linked::Done(link));
    }
    let (kind, rest) = name.split_once(':')?;
    let part = match kind {
        "action_value" => Some(Part::Value),
        "action_down" => Some(Part::Down),
        "action_pressed" => Some(Part::Pressed),
        "action_released" => Some(Part::Released),
        _ => None,
    };
    if let Some(part) = part {
        return Some(Linked::Done(Link::Action(part, rest.to_owned())));
    }
    match kind {
        "ui_event" => {
            let action = format!("{UI_EVENT_PREFIX}{rest}");
            return Some(Linked::Done(Link::Action(Part::Pressed, action)));
        }
        "ui_show" | "ui_hide" => {
            return Some(Linked::Done(Link::Screen(
                kind == "ui_show",
                rest.to_owned(),
            )))
        }
        "sound_play" | "sound_play_at" => {
            let at = kind == "sound_play_at";
            return Some(Linked::Done(Link::SoundPlay(rest.to_owned(), at)));
        }
        "sound_bus" => return Some(Linked::Done(Link::SoundBus(rest.to_owned()))),
        "save_slot" => return Some(Linked::Done(Link::Save(SaveCall::Save(rest.to_owned())))),
        "load_slot" => return Some(Linked::Done(Link::Save(SaveCall::Load(rest.to_owned())))),
        "delete_slot" => return Some(Linked::Done(Link::Save(SaveCall::Delete(rest.to_owned())))),
        "slot_exists" => return Some(Linked::Done(Link::SlotExists(rest.to_owned()))),
        "anim_set_float" => {
            return Some(Linked::Done(Link::Anim(AnimCall::Float(
                rest.to_owned(),
                0.0,
            ))))
        }
        "anim_set_bool" => {
            return Some(Linked::Done(Link::Anim(AnimCall::Bool(
                rest.to_owned(),
                false,
            ))))
        }
        "anim_trigger" => {
            return Some(Linked::Done(Link::Anim(AnimCall::Trigger(rest.to_owned()))))
        }
        _ => {}
    }
    let (component, path) = rest.split_once('.')?;
    let view = views.iter().position(|v| v.component == component)?;
    match (kind, ty, params) {
        ("get", Some(ty), []) => Some(Linked::Get(view, path.to_owned(), ty)),
        ("set", None, [ty]) => Some(Linked::Set(view, path.to_owned(), *ty)),
        _ => None,
    }
}

impl ScriptSystem {
    /// Compiles the script `text` of `file` against `bindings`, links its host calls and runs
    /// its module initialiser.
    ///
    /// # Errors
    /// The first diagnostic of the file (`ATL-LANG-*`; `ATL-SCR-0011` for a write to a component
    /// the tick declares read-only, `ATL-SCR-0012` for a component it does not declare);
    /// `ATL-SCR-0021` when the file has no `void tick(...)` taking only components; the refusals
    /// of the initialiser.
    pub fn load(file: &str, text: &str, bindings: &Bindings) -> Result<Self> {
        let compiled = compile_with(file, text, bindings);
        let views = compiled.views.clone();
        let program = compiled.into_program()?;
        if program.signature(ENTRY) != Some((Vec::new(), None)) {
            return Err(refuse(
                &NO_ENTRY,
                &[
                    ("name", format!("void {ENTRY}")),
                    ("params", "component references only".to_owned()),
                ],
            ));
        }
        let entry = program.entry(ENTRY, &[]).ok_or_else(|| {
            refuse(
                &NO_ENTRY,
                &[("name", format!("void {ENTRY}")), ("params", String::new())],
            )
        })?;
        let linked = program
            .imports()
            .iter()
            .map(|i| {
                link(&i.name, &views, i.ret, &i.params)
                    .ok_or_else(|| refuse(&NOT_LINKED, &[("name", i.name.clone())]))
            })
            .collect::<Result<Vec<_>>>()?;
        let (fields, links) = number_fields(linked)?;
        let limits = Limits::default();
        let globals = Machine::new(&program, limits)?.into_globals();
        Ok(Self {
            file: file.to_owned(),
            code: Code {
                program,
                entry,
                globals: Some(globals),
                limits,
            },
            views,
            fields,
            links,
        })
    }

    /// The component fields the tick reads or writes, one entry each (resolved at load), in
    /// parameter order and then path order: `(component, path)`.
    #[must_use]
    pub fn fields(&self) -> Vec<(&str, &str)> {
        self.fields
            .iter()
            .filter_map(|f| Some((self.views.get(f.view)?.component.as_str(), f.path.as_str())))
            .collect()
    }

    /// Sets the budgets of each call (one call per entity per tick).
    #[must_use]
    pub fn limits(mut self, limits: Limits) -> Self {
        self.code.limits = limits;
        self
    }

    /// The file the script was loaded from.
    #[must_use]
    pub fn file(&self) -> &str {
        &self.file
    }

    /// The components the tick declares read-only, in parameter order.
    #[must_use]
    pub fn reads(&self) -> Vec<&str> {
        self.views
            .iter()
            .filter(|v| !v.write)
            .map(|v| v.component.as_str())
            .collect()
    }

    /// The components the tick declares for writing, in parameter order.
    #[must_use]
    pub fn writes(&self) -> Vec<&str> {
        self.views
            .iter()
            .filter(|v| v.write)
            .map(|v| v.component.as_str())
            .collect()
    }

    /// Live reload (slice S4b): this script, loaded from the new text of the file `old` was
    /// loaded from, takes over `old`'s state by the rules of script-debugger-and-hot-reload 6.3:
    /// module variables with the same name and type keep their values, a changed type and a new
    /// variable start at this script's initial value, a removed one is dropped; the per-call
    /// budgets of `old` are kept. Says what happened to each variable; `old` is not changed.
    ///
    /// # Errors
    /// `Internal` when the state of either script was lost (a call panicked inside the VM).
    pub fn keep_state_of(&mut self, old: &Self) -> Result<GlobalCarry> {
        let lost = || internal("the module variables were lost".to_owned());
        let previous = old.code.globals.as_ref().ok_or_else(lost)?;
        let globals = self.code.globals.take().ok_or_else(lost)?;
        let mut machine = Machine::with_globals(&self.code.program, globals)?;
        let carry = machine.keep_globals(&old.code.program, previous);
        self.code.globals = Some(machine.into_globals());
        self.code.limits = old.code.limits;
        carry
    }

    /// The current value of the module variable `name`.
    #[must_use]
    pub fn global(&self, name: &str) -> Option<Value> {
        let globals = self.code.globals.clone()?;
        Machine::with_globals(&self.code.program, globals)
            .ok()?
            .global(name)
    }

    /// The entities that have every declared component, in entity order (`[None]` when the tick
    /// declares none).
    fn targets(&self, world: &World, types: &TypeRegistry) -> Vec<Option<Entity>> {
        if self.views.is_empty() {
            return vec![None];
        }
        let mut out = Vec::new();
        types.for_each_chunk(world, |entities, columns| {
            let all = self
                .views
                .iter()
                .all(|v| columns.iter().any(|c| c.name == v.component));
            if all {
                out.extend(entities.iter().copied().map(Some));
            }
        });
        out.sort_unstable();
        out
    }

    /// Runs the tick over `world`; returns the calls that failed, in entity order. One machine
    /// runs every entity, so its buffers serve them all; the module variables are kept
    /// whatever each call's outcome.
    pub fn run(
        &mut self,
        world: &mut World,
        types: &TypeRegistry,
        frame: &Frame<'_>,
    ) -> Vec<ScriptFailure> {
        self.run_with(world, types, frame, None)
    }

    /// [`run`](Self::run), with the animation calls of each call that ended well sent to
    /// `anims` (AN-6); `run` drops them.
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
        let fail = |entity, error| ScriptFailure {
            entity,
            error: with_script(error, &self.file),
        };
        let machine = self
            .code
            .globals
            .take()
            .ok_or_else(|| internal("the module variables were lost".to_owned()))
            .and_then(|globals| Machine::with_globals(&self.code.program, globals));
        let mut machine = match machine {
            Ok(machine) => machine,
            Err(error) => {
                let message = error.to_string();
                return targets
                    .into_iter()
                    .map(|entity| fail(entity, internal(message.clone())))
                    .collect();
            }
        };
        let mut host = EcsHost {
            world,
            types,
            entity: None,
            views: &self.views,
            fields: &self.fields,
            links: &self.links,
            frame,
            pending: Vec::new(),
            screens: Vec::new(),
            sounds: Vec::new(),
            saves: Vec::new(),
            anims,
            anim_calls: Vec::new(),
        };
        let mut failures = Vec::new();
        for entity in targets {
            host.entity = entity;
            host.pending.clear();
            host.screens.clear();
            host.sounds.clear();
            host.saves.clear();
            host.anim_calls.clear();
            let result = machine
                .call_entry_with(self.code.entry, &[], self.code.limits, &mut host)
                .and_then(|_| host.commit());
            if let Err(error) = result {
                failures.push(fail(entity, error));
            }
        }
        self.code.globals = Some(machine.into_globals());
        failures
    }
}

/// Numbers the component fields of `linked` in (view, path) order, one entry per field, and
/// gives the links that use them.
fn number_fields(linked: Vec<Linked>) -> Result<(Vec<Field>, Vec<Link>)> {
    let mut ids: BTreeMap<(usize, String), usize> = BTreeMap::new();
    for l in &linked {
        if let Linked::Get(view, path, _) | Linked::Set(view, path, _) = l {
            ids.insert((*view, path.clone()), 0);
        }
    }
    let mut fields = Vec::with_capacity(ids.len());
    for (i, ((view, path), id)) in ids.iter_mut().enumerate() {
        *id = i;
        fields.push(Field {
            view: *view,
            path: path.clone(),
            segments: path.split('.').map(str::to_owned).collect(),
        });
    }
    let id = |view: usize, path: String| {
        ids.get(&(view, path))
            .copied()
            .ok_or_else(|| internal("a field was not numbered".to_owned()))
    };
    let links = linked
        .into_iter()
        .map(|l| {
            Ok(match l {
                Linked::Done(link) => link,
                Linked::Get(view, path, ty) => Link::Get(id(view, path)?, ty),
                Linked::Set(view, path, ty) => Link::Set(id(view, path)?, ty),
            })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok((fields, links))
}

/// Adds the script's file to a refusal's context.
fn with_script(error: AtlasError, file: &str) -> AtlasError {
    match error {
        AtlasError::Coded(d) => AtlasError::coded((*d).with_context("script", file.to_owned())),
        other => other,
    }
}

/// The host of one call: the entity's components through reflection, the input of the tick.
struct EcsHost<'a> {
    world: &'a mut World,
    types: &'a TypeRegistry,
    entity: Option<Entity>,
    views: &'a [View],
    fields: &'a [Field],
    links: &'a [Link],
    frame: &'a Frame<'a>,
    /// Writes of this call by field index, applied when it ends well (a few per call, so a
    /// list searched in order beats a map).
    pending: Vec<(usize, Value)>,
    /// Screens this call shows or hides, in order, applied when it ends well.
    screens: Vec<(String, bool)>,
    /// Sound requests of this call, in order, sent when it ends well.
    sounds: Vec<SoundCall>,
    /// Save requests of this call, in order, sent when it ends well.
    saves: Vec<SaveCall>,
    /// Where animation requests go; `None` drops them.
    anims: Option<&'a dyn AnimParams>,
    /// Animation requests of this call, in order, sent when it ends well.
    anim_calls: Vec<AnimCall>,
}

fn internal(what: String) -> AtlasError {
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
    fn commit(&mut self) -> Result<()> {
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
        Ok(())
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
            Link::Save(call) => {
                let slot = match call {
                    SaveCall::Save(s) | SaveCall::Load(s) | SaveCall::Delete(s) => s,
                };
                let accepted = self.frame.saves.is_some_and(|s| s.accepts(slot));
                if accepted {
                    self.saves.push(call.clone());
                }
                Some(Value::Bool(accepted))
            }
            Link::SlotExists(slot) => Some(Value::Bool(
                self.frame.saves.is_some_and(|s| s.exists(slot)),
            )),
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

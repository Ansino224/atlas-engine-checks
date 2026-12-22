//! A script is a system (ADR 0047 decision 2; script-vm-and-runtime sections 8, 12.3 and 12.4).
//!
//! A script's entry is `void tick(...)`; its parameters are the components it reads
//! (`const Tag& t`) and writes (`Mover& m`), and that list is its declared access, as a native
//! system's `reads` and `writes` are. The tick runs once per entity that has every declared
//! component, in entity order; a tick that declares none runs once. Each call has the step and
//! memory budgets of [`Limits`]. Writes go to the world only when the call ends well: a call that
//! fails (over budget, an arithmetic error) leaves the entity as it was and is returned as a
//! [`ScriptFailure`] naming the entity, and the next entity runs.

mod state;

use std::collections::{BTreeMap, BTreeSet};

use atlas_core::{AtlasError, Diagnostic, Result};
use atlas_ecs::{Entity, World};
use atlas_lang::{Type, Value};
use atlas_reflect::{FieldSchema, TypeRegistry};
use atlas_vm::errors::NOT_LINKED;
use atlas_vm::{Entry, GlobalCarry, Globals, Limits, Machine, Program};

use crate::bindings::Bindings;
use crate::bodies::EntitySinks;
use crate::contacts::CONTACT_CALLS;
use crate::game::{GameCall, GamePause, GameWishes};
use crate::physics_calls::{PhysicsCall, PhysicsCalls};
use crate::run_settings::{SettingCall, SettingWrites};
use crate::sema::{compile_with, View};
use crate::values::{ValueCall, ValueWrites};

mod host;

use host::{internal, EcsHost};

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
    /// The save slots (`save_slot`, `load_slot` and the others of [`Saves`]); `None` when the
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
    /// Whether the screen called `name` is shown (`ui_shown`): as the world had it when the
    /// script started, with what the calls that ended well since then set; `false` for an
    /// unknown name.
    fn shown(&self, name: &str) -> bool;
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
    /// `save_slot`: save the whole run to the slot.
    Save(String),
    /// `save_slot_as`: save to the slot (the first) what a save kind of the project (the second)
    /// keeps.
    SaveAs(String, String),
    /// `load_slot`: load the world of the slot.
    Load(String),
    /// `delete_slot`: delete every file of the slot.
    Delete(String),
}

/// The save slots of a run, as scripts see them.
pub trait Saves {
    /// Whether the run takes `call`: its slot name is one the run accepts, a load names a
    /// slot that has a save, and a save kind is one of the project. The script's call says the answer, so a script can test a load
    /// before it counts on it; the run logs why it refused a good name.
    fn takes(&self, call: &SaveCall) -> bool;
    /// Whether the slot has a save (`slot_exists`).
    fn exists(&self, slot: &str) -> bool;
    /// Whether the run, as it stands, began from the load of a save (`run_from_save`).
    fn began_from_save(&self) -> bool;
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
    /// `ui_shown` of this screen.
    Shown(String),
    /// A value call (`value_set_number`, `value_number`, ...) of this value.
    Value(String, ValueCall),
    /// A setting call, with the setting and the text it names.
    Setting(SettingCall),
    /// `pause_game` or `game_paused`.
    Game(GameCall),
    /// The contact call at this place of [`CONTACT_CALLS`], with the layer of `contact_other_on`.
    Contact(usize, Option<String>),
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
    /// `save_slot`, `save_slot_as`, `load_slot` or `delete_slot` (the request with its names).
    Save(SaveCall),
    /// `slot_exists` of this slot.
    SlotExists(String),
    /// `run_from_save`.
    FromSave,
    /// `anim_set_float`, `anim_set_bool` or `anim_trigger` of this parameter (the value is the
    /// call's argument).
    Anim(AnimCall),
    /// `teleport` or `teleport_rotated` (the count of the numbers, its arguments, tells which).
    Teleport,
    /// A physics call, with the layers of a cast.
    Physics(PhysicsCall, String),
    /// `pointer_hold` (the wish is the call's argument).
    PointerHold,
    /// `pointer_held`.
    PointerHeld,
    /// Reads the field at this index of [`ScriptSystem::fields`].
    Get(usize, Type),
    /// Writes the field at this index.
    Set(usize, Type),
    /// `spawn` of this prefab (SPN-4).
    Spawn(String),
    /// `despawn`.
    Despawn,
    /// `preload` of this prefab (L-runtime-72).
    Preload(String),
    /// A log line (LOG-6): its call, its category (or the name refused) and its text.
    Log(&'static str, std::result::Result<String, String>, String),
    /// `log_enabled` of this level name and this category (or the name refused).
    LogEnabled(String, std::result::Result<String, String>),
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

/// The program of a script with its module variables, kept from call to call, and its entries
/// found at load: `tick` and `tick_paused` (GS-2a), at least one.
#[derive(Debug)]
struct Code {
    program: Program,
    entry: Option<Entry>,
    paused: Option<Entry>,
    globals: Option<Globals>,
    /// The variables declared `const`: not state.
    constants: BTreeSet<String>,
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
    exported: Vec<FieldSchema>,
    behaviour: bool,
}

fn refuse(info: &atlas_core::ErrorInfo, args: &[(&str, String)]) -> AtlasError {
    AtlasError::coded(Diagnostic::new(info, args))
}

/// The link of a log import (LOG-6): `log_info\0text` or `log_info:ai\0text` (the text after
/// the NUL), `log_enabled:debug` or `log_enabled:debug:ai`. A category that is not one is kept
/// as the name refused, for the call to fail with.
fn log_link(name: &str) -> Option<Link> {
    let category = |call: &str, name: Option<&str>| {
        crate::log::script_category(call, name).map_err(|_| name.unwrap_or_default().to_owned())
    };
    if let Some((head, text)) = name.split_once('\0') {
        let (call, named) = head
            .split_once(':')
            .map_or((head, None), |(c, n)| (c, Some(n)));
        let call = crate::LOG_CALLS[..5].iter().find(|c| **c == call)?;
        return Some(Link::Log(call, category(call, named), text.to_owned()));
    }
    let enabled = crate::LOG_CALLS[5];
    let rest = name.strip_prefix(enabled)?.strip_prefix(':')?;
    let (level, named) = rest
        .split_once(':')
        .map_or((rest, None), |(l, n)| (l, Some(n)));
    Some(Link::LogEnabled(level.to_owned(), category(enabled, named)))
}

/// The link of a save call `kind` of what `rest` names: a slot, and for `save_slot_as` a save kind.
fn save_link(kind: &str, rest: &str) -> Option<Link> {
    let slot = || rest.to_owned();
    match kind {
        "save_slot" => Some(Link::Save(SaveCall::Save(slot()))),
        "save_slot_as" => {
            let (slot, kept) = rest.split_once(':')?;
            let call = SaveCall::SaveAs(slot.to_owned(), kept.to_owned());
            Some(Link::Save(call))
        }
        "load_slot" => Some(Link::Save(SaveCall::Load(slot()))),
        "delete_slot" => Some(Link::Save(SaveCall::Delete(slot()))),
        "slot_exists" => Some(Link::SlotExists(slot())),
        _ => None,
    }
}

/// The link of the import called `name` (`dt`, `action_down:jump`, `get:Mover.count`).
fn link(name: &str, views: &[View], ty: Option<Type>, params: &[Type]) -> Option<Linked> {
    if let Some(log) = log_link(name) {
        return Some(Linked::Done(log));
    }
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
        "teleport" | "teleport_rotated" => Some(Link::Teleport),
        "pointer_hold" => Some(Link::PointerHold),
        "pointer_held" => Some(Link::PointerHeld),
        "despawn" => Some(Link::Despawn),
        "run_from_save" => Some(Link::FromSave),
        _ => GameCall::of(name).map(Link::Game).or_else(|| {
            if let Some(at) = CONTACT_CALLS.iter().position(|c| *c == name) {
                return Some(Link::Contact(at, None));
            }
            PhysicsCall::of(name).map(|call| Link::Physics(call, String::new()))
        }),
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
        "ui_shown" => return Some(Linked::Done(Link::Shown(rest.to_owned()))),
        "spawn" => return Some(Linked::Done(Link::Spawn(rest.to_owned()))),
        "preload" => return Some(Linked::Done(Link::Preload(rest.to_owned()))),
        "contact_other_on" => {
            let at = crate::contacts::OTHER_ON;
            return Some(Linked::Done(Link::Contact(at, Some(rest.to_owned()))));
        }
        _ => {}
    }
    if let Some(call) = PhysicsCall::of(kind) {
        return Some(Linked::Done(Link::Physics(call, rest.to_owned())));
    }
    if let Some(call) = ValueCall::of(kind) {
        return Some(Linked::Done(Link::Value(rest.to_owned(), call)));
    }
    let own = save_link(kind, rest).or_else(|| SettingCall::of(kind, rest).map(Link::Setting));
    if let Some(link) = own {
        return Some(Linked::Done(link));
    }
    match kind {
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
        let (exported, behaviour) = (compiled.fields.clone(), compiled.behaviour);
        let constants = compiled.constants.clone();
        let program = compiled.into_program()?;
        let (entry, paused) = crate::game::entries(&program)?;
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
                paused,
                globals: Some(globals),
                constants,
                limits,
            },
            views,
            fields,
            links,
            exported,
            behaviour,
        })
    }

    /// The `[export]` fields of the script, in declaration order (empty for a system script).
    #[must_use]
    pub fn exported(&self) -> &[FieldSchema] {
        &self.exported
    }

    /// Whether `tick` carries `[behaviour]` (the script is a component).
    #[must_use]
    pub fn is_behaviour(&self) -> bool {
        self.behaviour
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
        self.run_with(world, types, frame, EntitySinks::default())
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
        let sinks = EntitySinks {
            anims: Some(anims),
            ..EntitySinks::default()
        };
        self.run_with(world, types, frame, sinks)
    }

    /// [`run`](Self::run), with the requests about the entity of each call that ended well
    /// (its animation graph, its physics body) sent to `sinks`; a sink left out drops them.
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
        let Some(entry) = (if paused {
            self.code.paused
        } else {
            self.code.entry
        }) else {
            return Vec::new();
        };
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
            anims: sinks.anims,
            anim_calls: Vec::new(),
            bodies: sinks.bodies,
            physics: PhysicsCalls::default(),
            pointer: sinks.pointer,
            wish: None,
            values: sinks.values,
            value_writes: ValueWrites::default(),
            settings: sinks.settings,
            setting_writes: SettingWrites::default(),
            game: sinks.game,
            wishes: GameWishes::default(),
            contacts: sinks.contacts,
            spawns: sinks.spawns,
            spawn_calls: crate::SpawnCalls::default(),
            log: sinks.log,
        };
        let mut failures = Vec::new();
        for entity in targets {
            // An entity a call before despawned (SPN-4) has no call.
            if entity.is_some_and(|e| !host.world.is_alive(e)) {
                continue;
            }
            host.entity = entity;
            host.spawn_calls.clear();
            host.pending.clear();
            host.screens.clear();
            host.sounds.clear();
            host.saves.clear();
            host.anim_calls.clear();
            host.physics.clear();
            host.wish = None;
            host.value_writes.clear();
            host.setting_writes.clear();
            host.wishes = GameWishes::default();
            let result = machine
                .call_entry_with(entry, &[], self.code.limits, &mut host)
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

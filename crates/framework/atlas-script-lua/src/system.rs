//! A Lua script is a system (ADR 0047, amendment of 2026-11-28, decision 4).
//!
//! The script sets a global `access = { reads = { ... }, writes = { ... } }` naming the
//! components it reads and writes, as a native system's `reads` and `writes` and an `.as` tick's
//! parameters are, and a global `function tick(e)`, a global `function tick_paused(e)` that runs
//! instead while the game is paused (GS-2a), or both. The access is checked at load: every name
//! must be a bound component, once. The tick runs once per entity that has every declared
//! component, in entity order (once when it declares none), with `e.<Component>` a table of the
//! component's bound fields (`e.LocalTransform.translation.x`); a component declared in `reads`
//! is read-only and one not declared is refused. Writes go to the world only when the call ends
//! well: a call that fails (an error, over the budget, over the memory limit, a write the access
//! does not allow, a value of the wrong type) leaves the entity as it was and is returned as a
//! [`ScriptFailure`] naming the entity, and the next entity runs.
//!
//! A script with `---@behaviour` above `tick` is a component ([`crate::fields`]): it runs for the
//! entities that carry it, and `export` has the values of the entity in each call.

mod calls;
pub(crate) mod run;

use std::collections::BTreeSet;
use std::fmt;
use std::sync::Arc;

use atlas_core::{AtlasError, Diagnostic, Result};
use atlas_ecs::{JobSystem, World};
use atlas_reflect::TypeRegistry;
use atlas_script::{
    load_as, Bindings, BoundField, Budgets, Call, Carry, EntitySinks, Exports, Frame, Language,
    Permissions, ScriptFailure, ScriptHost, ScriptState, StateError, ENTRY, PAUSED_ENTRY,
};
use mlua::{Function, Lua, LuaString, Table, Value};

use crate::errors::{LOAD, NOT_A_SYSTEM, READ_ONLY, UNDECLARED};
use crate::fields::{self, Declared, Fields, EXPORT};
use crate::sandbox::{chunk, raise, refusal, state, Budget, Generator};
use crate::scan::{check, check_calls};
use crate::state::{Engine, Origin};
use crate::{LuaLimits, LuaState};
use run::{Kept, Step};

/// The name of the global access table.
pub(crate) const ACCESS: &str = "access"; // fixed: the access table the module page documents

/// Lua: the `.lua` files.
pub const LANGUAGE: Language = Language {
    name: "Lua",
    extension: "lua",
    version: "5.4",
    sandboxed: true,
    deterministic: true,
    load: load_as::<LuaSystem>,
}; // fixed: what the language of this crate is

/// A declared component.
struct View {
    name: String,
    /// The name, as the key of the entity table.
    key: LuaString,
    write: bool,
    fields: Vec<BoundField>,
    /// The names of the fields as the tables have them.
    steps: Vec<Step>,
    /// The `__newindex` of a read-only component's tables.
    refuse: Option<Function>,
}

/// A loaded Lua script, ready to run as a system.
pub struct LuaSystem {
    file: String,
    /// The text of the file, which makes the script again for a load (`state`).
    text: String,
    lua: Lua,
    /// `tick` and `tick_paused` (GS-2a): at least one.
    tick: Option<Function>,
    paused: Option<Function>,
    /// The steps of a call, which the text of the script counts.
    steps: Table,
    host: Table,
    /// The metatable of the entity table: an undeclared component is refused.
    entity_meta: Table,
    views: Vec<View>,
    budget: Arc<Budget>,
    limits: LuaLimits,
    random: Generator,
    /// What the file made, so a save knows what is state.
    origin: Origin,
    /// The fields of a behaviour; `None` for a system.
    fields: Option<Fields>,
    /// The engine calls, and those the script may make.
    calls: &'static [Call],
    allowed: Permissions,
    kept: Kept,
}

/// A state in which the script's file ran.
struct Opened {
    lua: Lua,
    steps: Table,
    host: Table,
    budget: Arc<Budget>,
    random: Generator,
    origin: Origin,
    fields: Option<Fields>,
}

impl fmt::Debug for LuaSystem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LuaSystem")
            .field("file", &self.file)
            .field("reads", &self.reads())
            .field("writes", &self.writes())
            .field("limits", &self.limits)
            .finish_non_exhaustive()
    }
}

fn coded(info: &atlas_core::ErrorInfo, args: &[(&str, String)]) -> AtlasError {
    AtlasError::coded(Diagnostic::new(info, args))
}

/// The names of the list `access.<key>`, in order.
fn names(file: &str, access: &Table, key: &str) -> Result<Vec<String>> {
    let not_system = |reason: String| {
        coded(
            &NOT_A_SYSTEM,
            &[("script", file.to_owned()), ("reason", reason)],
        )
    };
    let lua_error = |e: mlua::Error| not_system(format!("`{ACCESS}.{key}` cannot be read: {e}"));
    let list = match access.raw_get::<Value>(key).map_err(lua_error)? {
        Value::Nil => return Ok(Vec::new()),
        Value::Table(list) => list,
        _ => {
            return Err(not_system(format!(
                "`{ACCESS}.{key}` is not a list of component names"
            )))
        }
    };
    let len = list.raw_len();
    let mut entries = 0;
    list.for_each::<Value, Value>(|_, _| {
        entries += 1;
        Ok(())
    })
    .map_err(lua_error)?;
    if entries != len {
        return Err(not_system(format!(
            "`{ACCESS}.{key}` is not a list of component names"
        )));
    }
    (1..=len)
        .map(|i| match list.raw_get::<Value>(i).map_err(lua_error)? {
            Value::String(s) => Ok(s.to_string_lossy()),
            _ => Err(not_system(format!(
                "`{ACCESS}.{key}` holds something other than a name"
            ))),
        })
        .collect()
}

/// The declared access of the loaded script: (component, write) in `reads` then `writes` order.
fn declared(file: &str, lua: &Lua, bindings: &Bindings) -> Result<Vec<(String, bool)>> {
    let not_system = |reason: String| {
        coded(
            &NOT_A_SYSTEM,
            &[("script", file.to_owned()), ("reason", reason)],
        )
    };
    let Ok(Value::Table(access)) = lua.globals().raw_get::<Value>(ACCESS) else {
        return Err(not_system(format!("it has no global table `{ACCESS}`")));
    };
    let mut unknown = BTreeSet::new();
    access
        .for_each::<Value, Value>(|key, _| {
            let known = matches!(&key, Value::String(s) if matches!(s.as_bytes().as_ref(), b"reads" | b"writes"));
            if !known {
                unknown.insert(key.to_string().unwrap_or_else(|_| key.type_name().to_owned()));
            }
            Ok(())
        })
        .map_err(|e| not_system(format!("`{ACCESS}` cannot be read: {e}")))?;
    if let Some(key) = unknown.first() {
        return Err(not_system(format!(
            "`{ACCESS}` has the unknown key `{key}`; it has only reads and writes"
        )));
    }
    let mut out: Vec<(String, bool)> = Vec::new();
    for (key, write) in [("reads", false), ("writes", true)] {
        for name in names(file, &access, key)? {
            if bindings.component(&name).is_none() {
                return Err(not_system(format!(
                    "`{ACCESS}.{key}` names {name}, which is not a bound component"
                )));
            }
            if out.iter().any(|(n, _)| *n == name) {
                return Err(not_system(format!("`{ACCESS}` names {name} twice")));
            }
            out.push((name, write));
        }
    }
    Ok(out)
}

impl LuaSystem {
    /// Loads the script `text` of `file` against `bindings` with the default limits.
    ///
    /// # Errors
    /// As [`LuaSystem::load_with`].
    pub fn load(file: &str, text: &str, bindings: &Bindings) -> Result<Self> {
        Self::load_with(file, text, bindings, LuaLimits::default())
    }

    /// Live reload: the script loaded again from `text`, the new text of its file, with the same
    /// file name and limits, into a new sandboxed state. `self` is not changed, so a refusal
    /// leaves the old chunk running. Lua globals are not carried into the new state (a Lua value
    /// can be a function or a table shared with the host: copying them is not safe in general);
    /// the host reports the reset. The entities keep their values of the exported fields.
    ///
    /// # Errors
    /// As [`LuaSystem::load_with`]; a refusal of the text carries its `line` in the context.
    pub fn reload(&self, text: &str, bindings: &Bindings) -> Result<Self> {
        Self::load_with(&self.file, text, bindings, self.limits)
    }

    /// Checks the script `text` of `file` ([`check`]), runs it once in a new sandboxed state
    /// under `limits`, and reads its `access` and `tick`.
    ///
    /// # Errors
    /// `InvalidArgument` for a limit of zero; the refusals of [`check`]; `ATL-LUA-0001` when the
    /// script does not compile or its top level fails; `ATL-LUA-0005` and `ATL-LUA-0006` when the
    /// top level goes over the budget or the memory limit; `ATL-LUA-0012` to `ATL-LUA-0015` for
    /// what a behaviour exports; `ATL-LUA-0004` when `access` or
    /// `tick` is missing or `access` is not lists of distinct bound component names.
    pub fn load_with(
        file: &str,
        text: &str,
        bindings: &Bindings,
        limits: LuaLimits,
    ) -> Result<Self> {
        if limits.instructions == 0 || limits.memory == 0 {
            return Err(AtlasError::InvalidArgument(format!(
                "the limits of a Lua script must be above zero (instructions {}, memory {})",
                limits.instructions, limits.memory
            )));
        }
        check(file, text)?;
        let calls = (bindings.calls(), bindings.permissions());
        check_calls(file, text, calls)?;
        let fields = fields::declared(file, text)?;
        let opened = Self::open(file, text, fields, calls.0, limits)?;
        let access = declared(file, &opened.lua, bindings)?;
        let declared = access
            .into_iter()
            .map(|(name, write)| {
                let fields = bindings.component(&name).map(|c| c.fields.clone());
                (name, write, fields.unwrap_or_default())
            })
            .collect();
        Self::build(file, text, opened, declared, calls, limits)
    }

    /// This script as its file makes it: the same text, in a new state.
    pub(crate) fn again(&self) -> Result<Self> {
        let fields = fields::declared(&self.file, &self.text)?;
        let opened = Self::open(&self.file, &self.text, fields, self.calls, self.limits)?;
        let declared = self
            .views
            .iter()
            .map(|v| (v.name.clone(), v.write, v.fields.clone()))
            .collect();
        let calls = (self.calls, self.allowed);
        Self::build(&self.file, &self.text, opened, declared, calls, self.limits)
    }

    pub(crate) fn lua(&self) -> &Lua {
        &self.lua
    }

    pub(crate) fn fields(&self) -> Option<&Fields> {
        self.fields.as_ref()
    }

    pub(crate) fn origin(&self) -> &Origin {
        &self.origin
    }

    pub(crate) fn random(&self) -> &Generator {
        &self.random
    }

    /// Runs `text`, which declares `fields`, once in a new sandboxed state under `limits`.
    fn open(
        file: &str,
        text: &str,
        fields: Declared,
        calls: &'static [Call],
        limits: LuaLimits,
    ) -> Result<Opened> {
        let budget = Budget::new(limits.instructions);
        let at_load = |e: &mlua::Error| refusal(e, file, &budget, limits.memory, &LOAD);
        let (lua, steps, host, random) =
            state(file, calls, &budget, limits.memory).map_err(|e| at_load(&e))?;
        let engine = Engine::of(&lua).map_err(|e| at_load(&e))?;
        let export = lua.create_table().map_err(|e| at_load(&e))?;
        let globals = lua.globals();
        let given = globals.raw_set(EXPORT, &export);
        given.map_err(|e| at_load(&e))?;
        budget.arm(&steps).map_err(|e| at_load(&e))?;
        chunk(&lua, file, text, &steps)
            .and_then(|run| run.call::<()>(()))
            .map_err(|e| at_load(&e))?;
        let fields = Fields::of(&lua, (file, text), fields, export)?;
        let origin = Origin::of(&lua, &engine, &random).map_err(|e| at_load(&e))?;
        Ok(Opened {
            lua,
            steps,
            host,
            budget,
            random,
            origin,
            fields,
        })
    }

    /// The system of the script that ran in `opened`, over its `declared` components (name,
    /// written, fields), which finds the engine calls it may make.
    fn build(
        file: &str,
        text: &str,
        opened: Opened,
        declared: Vec<(String, bool, Vec<BoundField>)>,
        (calls, allowed): (&'static [Call], Permissions),
        limits: LuaLimits,
    ) -> Result<Self> {
        let Opened {
            lua,
            steps,
            host,
            budget,
            random,
            origin,
            fields,
        } = opened;
        let at_load = |e: &mlua::Error| refusal(e, file, &budget, limits.memory, &LOAD);
        let entry = |name: &str| match lua.globals().raw_get::<Value>(name) {
            Ok(Value::Function(f)) => Ok(Some(f)),
            Ok(Value::Nil) => Ok(None),
            _ => Err(format!("its global `{name}` is not a function")),
        };
        let entries = entry(ENTRY).and_then(|tick| Ok((tick, entry(PAUSED_ENTRY)?)));
        let (tick, paused) = match entries {
            Ok((None, None)) => Err(format!("it has no global function `{ENTRY}`")),
            other => other,
        }
        .map_err(|reason| {
            coded(
                &NOT_A_SYSTEM,
                &[("script", file.to_owned()), ("reason", reason)],
            )
        })?;
        let mut views = Vec::with_capacity(declared.len());
        for (name, write, fields) in declared {
            let refuse = if write {
                None
            } else {
                let args = [("script", file.to_owned()), ("component", name.clone())];
                let diagnostic = Diagnostic::new(&READ_ONLY, &args);
                let refuse = lua
                    .create_function(move |_, _: mlua::MultiValue| -> mlua::Result<()> {
                        Err(raise(AtlasError::coded(diagnostic.clone())))
                    })
                    .map_err(|e| at_load(&e))?;
                Some(refuse)
            };
            let paths: Vec<&str> = fields.iter().map(|f| f.path.as_str()).collect();
            let steps = run::steps(&lua, &paths).map_err(|e| at_load(&e))?;
            views.push(View {
                key: lua.create_string(&name).map_err(|e| at_load(&e))?,
                name,
                write,
                fields,
                steps,
                refuse,
            });
        }
        let script = file.to_owned();
        let undeclared = lua
            .create_function(move |_, (_, key): (Value, Value)| -> mlua::Result<Value> {
                let component = key
                    .to_string()
                    .unwrap_or_else(|_| key.type_name().to_owned());
                Err(raise(coded(
                    &UNDECLARED,
                    &[("script", script.clone()), ("component", component)],
                )))
            })
            .map_err(|e| at_load(&e))?;
        let entity_meta = lua.create_table().map_err(|e| at_load(&e))?;
        entity_meta
            .raw_set("__index", undeclared)
            .map_err(|e| at_load(&e))?;
        entity_meta
            .raw_set("__metatable", false)
            .map_err(|e| at_load(&e))?;
        Ok(Self {
            file: file.to_owned(),
            text: text.to_owned(),
            lua,
            tick,
            paused,
            steps,
            host,
            entity_meta,
            views,
            budget,
            limits,
            random,
            origin,
            fields,
            calls,
            allowed,
            kept: Kept::default(),
        })
    }
}

impl ScriptHost for LuaSystem {
    fn load(file: &str, text: &str, bindings: &Bindings, budgets: &Budgets) -> Result<Self> {
        let default = LuaLimits::default();
        let limits = LuaLimits {
            instructions: budgets.steps.unwrap_or(default.instructions),
            memory: budgets.memory.map_or(default.memory, |bytes| {
                usize::try_from(bytes).unwrap_or(usize::MAX)
            }),
        };
        Self::load_with(file, text, bindings, limits)
    }

    fn language(&self) -> &'static Language {
        &LANGUAGE
    }

    fn file(&self) -> &str {
        self.file()
    }

    fn entries(&self) -> Vec<&'static str> {
        let tick = self.tick.as_ref().map(|_| ENTRY);
        let paused = self.paused.as_ref().map(|_| PAUSED_ENTRY);
        tick.into_iter().chain(paused).collect()
    }

    fn reads(&self) -> Vec<&str> {
        self.reads()
    }

    fn writes(&self) -> Vec<&str> {
        self.writes()
    }

    /// Never: a call may change the globals of the script, which every entity shares, and
    /// nothing checks that it does not.
    fn writes_only_its_entity(&self) -> bool {
        false
    }

    fn behaviours(&self) -> Vec<&Arc<Exports>> {
        let fields = self.fields.iter();
        fields.map(|fields| &fields.exports).collect()
    }

    /// One Lua state runs every entity on the calling thread: the workers are not used.
    fn run_tick(
        &mut self,
        _jobs: &JobSystem,
        world: &mut World,
        types: &TypeRegistry,
        frame: &Frame<'_>,
        sinks: EntitySinks<'_>,
    ) -> Vec<ScriptFailure> {
        self.run_with_sinks(world, types, frame, sinks)
    }

    fn saved_state(&self) -> std::result::Result<ScriptState, StateError> {
        let globals = self.state().map_err(StateError::Unsaved)?;
        Ok(ScriptState::Globals(globals))
    }

    fn unsaved_places(&self) -> Vec<Diagnostic> {
        crate::held_locals(&self.file, &self.text)
    }

    fn with_state(
        &self,
        saved: Option<&ScriptState>,
    ) -> Result<Option<(Box<dyn ScriptHost>, Carry)>> {
        let none = LuaState::default();
        let globals = match saved {
            None => &none,
            Some(ScriptState::Globals(globals)) => globals,
            Some(ScriptState::Variables(_)) => return Ok(None),
        };
        let (script, carry) = self.restored(globals)?;
        let carry = Carry {
            added: carry.added,
            dropped: carry.dropped,
            ..Carry::default()
        };
        Ok(Some((Box::new(script), carry)))
    }

    /// The exported fields, which the entities keep, and no global: a Lua value can be a function
    /// or a table shared with the host, and copying them is not safe in general (L-script-lua-11).
    fn take_over(&mut self, old: &dyn ScriptHost) -> Result<Carry> {
        let fields = Exports::follow(&self.file, &self.behaviours(), &old.behaviours())?;
        Ok(Carry {
            afresh: true,
            ..fields
        })
    }

    fn budgets(&self) -> Budgets {
        Budgets {
            steps: Some(self.limits.instructions),
            memory: Some(self.limits.memory as u64),
            depth: None,
        }
    }

    fn memory_used(&self) -> u64 {
        self.lua.used_memory() as u64
    }
}

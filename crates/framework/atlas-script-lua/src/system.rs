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

mod run;

use std::collections::BTreeSet;
use std::fmt;
use std::sync::Arc;

use atlas_core::{AtlasError, Diagnostic, Result};
use atlas_script_as::{Bindings, BoundField, PAUSED_ENTRY};
use mlua::chunk::ChunkMode;
use mlua::{Function, Lua, Table, Value};

use crate::errors::{LOAD, NOT_A_SYSTEM, READ_ONLY, UNDECLARED};
use crate::sandbox::{raise, refusal, state, Budget, Generator};
use crate::scan::check;
use crate::state::{Engine, Origin};
use crate::LuaLimits;

/// The name of the global access table.
pub(crate) const ACCESS: &str = "access"; // fixed: the access table the module page documents
/// The name of the global tick function.
const TICK: &str = "tick"; // fixed: the entry the design names for a system tick

/// A declared component.
struct View {
    name: String,
    write: bool,
    fields: Vec<BoundField>,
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
    host: Table,
    /// The metatable of the entity table: an undeclared component is refused.
    entity_meta: Table,
    views: Vec<View>,
    budget: Arc<Budget>,
    limits: LuaLimits,
    random: Generator,
    /// What the file made, so a save knows what is state.
    origin: Origin,
}

/// A state in which the script's file ran.
struct Opened {
    lua: Lua,
    host: Table,
    budget: Arc<Budget>,
    random: Generator,
    origin: Origin,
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
    /// the host reports the reset.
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
    /// top level goes over the budget or the memory limit; `ATL-LUA-0004` when `access` or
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
        let opened = Self::open(file, text, limits)?;
        let access = declared(file, &opened.lua, bindings)?;
        let declared = access
            .into_iter()
            .map(|(name, write)| {
                let fields = bindings.component(&name).map(|c| c.fields.clone());
                (name, write, fields.unwrap_or_default())
            })
            .collect();
        Self::build(file, text, opened, declared, limits)
    }

    /// This script as its file makes it: the same text, in a new state.
    pub(crate) fn again(&self) -> Result<Self> {
        let opened = Self::open(&self.file, &self.text, self.limits)?;
        let declared = self
            .views
            .iter()
            .map(|v| (v.name.clone(), v.write, v.fields.clone()))
            .collect();
        Self::build(&self.file, &self.text, opened, declared, self.limits)
    }

    pub(crate) fn lua(&self) -> &Lua {
        &self.lua
    }

    pub(crate) fn origin(&self) -> &Origin {
        &self.origin
    }

    pub(crate) fn random(&self) -> &Generator {
        &self.random
    }

    /// Runs `text` once in a new sandboxed state under `limits`.
    fn open(file: &str, text: &str, limits: LuaLimits) -> Result<Opened> {
        let budget = Budget::new(limits.instructions);
        let at_load = |e: &mlua::Error| refusal(e, file, &budget, limits.memory, &LOAD);
        let (lua, host, random) = state(file, limits.memory)
            .and_then(|(lua, host, random)| {
                let string: mlua::Table = lua.globals().raw_get("string")?;
                crate::pattern::install(&lua, &string, &budget, limits.memory)?;
                Ok((lua, host, random))
            })
            .map_err(|e| at_load(&e))?;
        let engine = Engine::of(&lua).map_err(|e| at_load(&e))?;
        budget.arm(&lua).map_err(|e| at_load(&e))?;
        lua.load(text)
            .set_name(format!("={file}"))
            .set_mode(ChunkMode::Text)
            .exec()
            .map_err(|e| at_load(&e))?;
        let origin = Origin::of(&lua, &engine, &random).map_err(|e| at_load(&e))?;
        Ok(Opened {
            lua,
            host,
            budget,
            random,
            origin,
        })
    }

    /// The system of the script that ran in `opened`, over its `declared` components (name,
    /// written, fields).
    fn build(
        file: &str,
        text: &str,
        opened: Opened,
        declared: Vec<(String, bool, Vec<BoundField>)>,
        limits: LuaLimits,
    ) -> Result<Self> {
        let Opened {
            lua,
            host,
            budget,
            random,
            origin,
        } = opened;
        let at_load = |e: &mlua::Error| refusal(e, file, &budget, limits.memory, &LOAD);
        let entry = |name: &str| match lua.globals().raw_get::<Value>(name) {
            Ok(Value::Function(f)) => Ok(Some(f)),
            Ok(Value::Nil) => Ok(None),
            _ => Err(format!("its global `{name}` is not a function")),
        };
        let entries = entry(TICK).and_then(|tick| Ok((tick, entry(PAUSED_ENTRY)?)));
        let (tick, paused) = match entries {
            Ok((None, None)) => Err(format!("it has no global function `{TICK}`")),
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
            views.push(View {
                name,
                write,
                fields,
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
            host,
            entity_meta,
            views,
            budget,
            limits,
            random,
            origin,
        })
    }
}

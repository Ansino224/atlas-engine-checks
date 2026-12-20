//! The state of a Lua script for a saved game (SV-2, save-games design 19.4): the globals the
//! script made and its random generator, read out of one state and written into a new one.
//!
//! What the script's file makes each time it runs is code, not state. So a script remembers what
//! its file made (the [`Origin`], taken when it loads: the keys of its tables and the identity of
//! its functions), and the state is what differs from it: every plain value, and the keys that
//! are gone. A function still at its place is left out; any other function, a metatable, a table
//! reached twice and a userdata have no written form and refuse the state by their path. The
//! names of the engine (`math`, `dt`) and the `access` table count only when the script changed
//! them.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use atlas_core::{AtlasError, Result};
use atlas_math::Pcg32;
use mlua::{Function, Lua, Table, Value};

use crate::sandbox::Generator;
use crate::system::{LuaSystem, ACCESS};

/// How deep the tables of a script's state may nest.
pub const STATE_DEPTH: usize = 32; // fixed: the limit of the format script_state
/// How many entries the tables of a script's state may hold, its globals included.
pub const STATE_ENTRIES: usize = 65_536; // fixed: the limit of the format script_state
/// How many bytes the texts of a script's state may take, keys and values together.
pub const STATE_BYTES: usize = 1 << 20; // fixed: the limit of the format script_state

/// A key of a table: what a saved table may have. Integers come before texts, each in order.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum LuaKey {
    /// An integer.
    Int(i64),
    /// A string (any bytes).
    Text(Vec<u8>),
}

/// A value of a script's state.
#[derive(Clone, Debug, PartialEq)]
pub enum LuaValue {
    /// A boolean.
    Bool(bool),
    /// An integer.
    Int(i64),
    /// A float.
    Float(f64),
    /// A string (any bytes).
    Text(Vec<u8>),
    /// A table, in key order.
    Table(Vec<(LuaKey, LuaValue)>),
    /// Nothing: the script's file makes a value here and the script took it away.
    Gone,
}

/// A global of a script's state.
#[derive(Clone, Debug, PartialEq)]
pub struct LuaGlobal {
    /// Its name.
    pub name: LuaKey,
    /// Its value.
    pub value: LuaValue,
    /// The script made it while it ran: its file does not.
    pub late: bool,
}

/// The state of a script: what [`LuaSystem::state`] reads.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LuaState {
    /// The state of the generator of `math.random`; `None` while it is as the file left it.
    pub random: Option<[u64; 2]>,
    /// The globals, in key order.
    pub globals: Vec<LuaGlobal>,
}

impl LuaState {
    /// Whether the script is as its file left it.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.random.is_none() && self.globals.is_empty()
    }
}

/// The globals [`LuaSystem::restored`] could not match, by name: the file changed after the save.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LuaCarry {
    /// The file makes it and the state has none: its first value.
    pub added: Vec<String>,
    /// The file no longer makes it: dropped.
    pub dropped: Vec<String>,
}

/// A value that has no written form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unsaved {
    /// Where it is: `doors[3].on_open`.
    pub path: String,
    /// What it is, to read after "it".
    pub reason: String,
}

/// What a table of the script's file holds.
struct Shape {
    entries: BTreeMap<LuaKey, Node>,
    /// The table, when it is one of the engine's.
    engine: Option<Table>,
}

/// What is at a key of a [`Shape`].
enum Node {
    /// The table at this place of [`Origin::shapes`].
    Table(usize),
    /// This function (held, so no other function ever has its address).
    Function(Function),
    Other,
}

/// What the script's file made, taken once it ran.
pub(crate) struct Origin {
    /// The tables reachable from the globals; the first is the table of the globals.
    shapes: Vec<Shape>,
    /// The names the engine gave.
    names: BTreeSet<LuaKey>,
    /// The names of the engine and `access`, as the file left them.
    known: BTreeMap<LuaKey, LuaValue>,
    random: [u64; 2],
}

/// The globals of a state before its script runs.
pub(crate) struct Engine(Vec<(LuaKey, Option<Table>)>);

impl Engine {
    pub(crate) fn of(lua: &Lua) -> mlua::Result<Self> {
        let mut names = Vec::new();
        lua.globals().for_each::<Value, Value>(|key, value| {
            if let Some(key) = key_of(&key) {
                names.push((key, value.as_table().cloned()));
            }
            Ok(())
        })?;
        Ok(Self(names))
    }
}

fn key_of(key: &Value) -> Option<LuaKey> {
    match key {
        Value::Integer(i) => Some(LuaKey::Int(*i)),
        Value::String(s) => Some(LuaKey::Text(s.as_bytes().to_vec())),
        _ => None,
    }
}

fn address(table: &Table) -> usize {
    table.to_pointer().addr()
}

/// The state of the generator.
pub(crate) fn random_state(random: &Generator) -> Result<[u64; 2]> {
    let random = random
        .lock()
        .map_err(|_| AtlasError::Internal("the random generator is unusable".to_owned()))?;
    Ok(random.state())
}

impl Origin {
    /// Reads what the script left in `lua`, whose globals were `engine` before it ran.
    pub(crate) fn of(lua: &Lua, engine: &Engine, random: &Generator) -> mlua::Result<Self> {
        let globals = lua.globals();
        let mut places = BTreeMap::from([(address(&globals), 0)]);
        let mut tables = vec![globals];
        let mut shapes = Vec::new();
        while let Some(table) = tables.get(shapes.len()).cloned() {
            let mut entries = BTreeMap::new();
            table.for_each::<Value, Value>(|key, value| {
                // A table with another key refuses the save by itself.
                let Some(key) = key_of(&key) else {
                    return Ok(());
                };
                let node = match value {
                    Value::Table(inner) => {
                        let place = *places.entry(address(&inner)).or_insert(tables.len());
                        if place == tables.len() {
                            tables.push(inner);
                        }
                        Node::Table(place)
                    }
                    Value::Function(function) => Node::Function(function),
                    _ => Node::Other,
                };
                entries.insert(key, node);
                Ok(())
            })?;
            shapes.push(Shape {
                entries,
                engine: None,
            });
        }
        for table in engine.0.iter().filter_map(|(_, table)| table.as_ref()) {
            let place = places.get(&address(table));
            if let Some(shape) = place.and_then(|&place| shapes.get_mut(place)) {
                shape.engine = Some(table.clone());
            }
        }
        let mut origin = Self {
            shapes,
            names: engine.0.iter().map(|(name, _)| name.clone()).collect(),
            known: BTreeMap::new(),
            random: random_state(random).map_err(mlua::Error::external)?,
        };
        let access = LuaKey::Text(ACCESS.as_bytes().to_vec());
        let mut known = BTreeMap::new();
        for name in origin.names.iter().chain([&access]) {
            // What has no written form now is looked at again by each save, which refuses it.
            if let Ok(Some(value)) = Walk::new(&origin).global(lua, name) {
                known.insert(name.clone(), value);
            }
        }
        origin.known = known;
        Ok(origin)
    }
}

/// The path of a value as a script writes it: `doors[3].on_open`.
pub(crate) fn path_text(path: &[LuaKey]) -> String {
    let mut out = String::new();
    for (at, key) in path.iter().enumerate() {
        match key {
            LuaKey::Int(i) => {
                let _ = write!(out, "[{i}]");
            }
            LuaKey::Text(text) => {
                let text = String::from_utf8_lossy(text);
                // A long name is cut, as a text: a script may make one of any length.
                let plain = !text.is_empty()
                    && text.len() <= 40
                    && !text.starts_with(|c: char| c.is_ascii_digit())
                    && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
                let _ = match (plain, at) {
                    (true, 0) => write!(out, "{text}"),
                    (true, _) => write!(out, ".{text}"),
                    (false, _) => write!(out, "[{:?}]", text.chars().take(40).collect::<String>()),
                };
            }
        }
    }
    out
}

/// One reading of a script's state.
struct Walk<'a> {
    origin: &'a Origin,
    path: Vec<LuaKey>,
    /// The tables read so far, by address: they live as long as the walk changes nothing.
    seen: BTreeSet<usize>,
    entries: usize,
    bytes: usize,
}

impl<'a> Walk<'a> {
    fn new(origin: &'a Origin) -> Self {
        Self {
            origin,
            path: Vec::new(),
            seen: BTreeSet::new(),
            entries: 0,
            bytes: 0,
        }
    }

    fn refuse(&self, reason: impl Into<String>) -> Unsaved {
        Unsaved {
            path: path_text(&self.path),
            reason: reason.into(),
        }
    }

    /// Counts one entry or the `bytes` of a value against the limits.
    fn count(&mut self, entries: usize, bytes: usize) -> Result<(), Unsaved> {
        self.entries += entries;
        self.bytes = self.bytes.saturating_add(bytes);
        if self.entries > STATE_ENTRIES {
            let reason = format!("takes the script over {STATE_ENTRIES} table entries");
            return Err(self.refuse(reason));
        }
        if self.bytes > STATE_BYTES {
            return Err(self.refuse(format!("takes the script over {STATE_BYTES} bytes of text")));
        }
        Ok(())
    }

    /// What the global `name` holds; `None` for nothing, and for what the file made.
    fn global(&mut self, lua: &Lua, name: &LuaKey) -> Result<Option<LuaValue>, Unsaved> {
        let globals = lua.globals();
        let value = raw(lua, &globals, name).map_err(|e| self.refuse(unread(&e)))?;
        let itself = matches!(&value, Value::Table(t) if address(t) == address(&globals));
        if itself && *name == LuaKey::Text(b"_G".to_vec()) {
            return Ok(None);
        }
        self.seen.insert(address(&globals));
        let origin = self.origin;
        let node = origin.shapes.first().and_then(|s| s.entries.get(name));
        self.path.push(name.clone());
        let value = self.value(&value, node)?;
        if value.is_some() {
            self.count(1, key_bytes(name))?;
        }
        self.path.pop();
        Ok(value)
    }

    /// The written form of `value`, with what the file made at its place.
    fn value(&mut self, value: &Value, node: Option<&Node>) -> Result<Option<LuaValue>, Unsaved> {
        let written = match value {
            Value::Nil => return Ok(None),
            Value::Boolean(b) => LuaValue::Bool(*b),
            Value::Integer(i) => LuaValue::Int(*i),
            Value::Number(f) => LuaValue::Float(*f),
            Value::String(text) => {
                let text = text.as_bytes();
                self.count(0, text.len())?;
                return Ok(Some(LuaValue::Text(text.to_vec())));
            }
            Value::Function(function) => {
                let own = matches!(node, Some(Node::Function(f)) if f.to_pointer() == function.to_pointer());
                if own {
                    return Ok(None);
                }
                return Err(self.refuse(
                    "is a function the file of the script did not put there, \
                     and a function has no written form",
                ));
            }
            Value::Table(table) => return self.table(table, node),
            other => {
                let what = other.type_name();
                return Err(self.refuse(format!("is a {what}, which has no written form")));
            }
        };
        Ok(Some(written))
    }

    fn table(&mut self, table: &Table, node: Option<&Node>) -> Result<Option<LuaValue>, Unsaved> {
        let origin = self.origin;
        let shape = match node {
            Some(Node::Table(place)) => origin.shapes.get(*place),
            _ => None,
        };
        // Another name the file gave to a table of the engine, which is read under its own name.
        let engine = shape.and_then(|s| s.engine.as_ref());
        let own_name = matches!(self.path.as_slice(), [name] if origin.names.contains(name));
        if !own_name && engine.is_some_and(|e| address(e) == address(table)) {
            return Ok(None);
        }
        if self.path.len() > STATE_DEPTH {
            return Err(self.refuse(format!("is a table more than {STATE_DEPTH} deep")));
        }
        if table.metatable().is_some() {
            return Err(self.refuse("is a table with a metatable, which has no written form"));
        }
        if !self.seen.insert(address(table)) {
            return Err(self.refuse(
                "is a table reached by another name too, and a save would make two of it",
            ));
        }
        let mut found = BTreeMap::new();
        let mut refused = None;
        let walked = table.for_each::<Value, Value>(|key, value| {
            let counted = match key_of(&key) {
                Some(key) => {
                    let counted = self.count(1, key_bytes(&key));
                    found.insert(key, value);
                    counted
                }
                None => Err(self.refuse(format!(
                    "is a table with a key that is neither a string nor an integer (a {})",
                    key.type_name()
                ))),
            };
            counted.map_err(|unsaved| {
                refused = Some(unsaved);
                mlua::Error::runtime("refused")
            })
        });
        if let Err(error) = walked {
            return Err(refused.unwrap_or_else(|| self.refuse(unread(&error))));
        }
        let made = shape.map(|s| &s.entries);
        let mut entries = BTreeMap::new();
        for key in made.into_iter().flat_map(BTreeMap::keys) {
            if !found.contains_key(key) {
                self.count(1, key_bytes(key))?;
                entries.insert(key.clone(), LuaValue::Gone);
            }
        }
        for (key, value) in found {
            let node = made.and_then(|m| m.get(&key));
            self.path.push(key.clone());
            if let Some(value) = self.value(&value, node)? {
                entries.insert(key, value);
            }
            self.path.pop();
        }
        Ok(Some(LuaValue::Table(entries.into_iter().collect())))
    }
}

/// Bytes of text in a key.
fn key_bytes(key: &LuaKey) -> usize {
    match key {
        LuaKey::Int(_) => 0,
        LuaKey::Text(text) => text.len(),
    }
}

fn unread(error: &mlua::Error) -> String {
    format!("cannot be read: {}", crate::sandbox::message(error))
}

fn lua_key(lua: &Lua, key: &LuaKey) -> mlua::Result<Value> {
    Ok(match key {
        LuaKey::Int(i) => Value::Integer(*i),
        LuaKey::Text(text) => Value::String(lua.create_string(text)?),
    })
}

/// The value of `table` at `key`, without metamethods.
fn raw(lua: &Lua, table: &Table, key: &LuaKey) -> mlua::Result<Value> {
    table.raw_get(lua_key(lua, key)?)
}

/// Writes `value` at `key` of `table`: a table into the one that is there, so another name for
/// that table still names it.
fn put(lua: &Lua, table: &Table, key: &LuaKey, value: &LuaValue) -> mlua::Result<()> {
    let written = match value {
        LuaValue::Gone => Value::Nil,
        LuaValue::Bool(b) => Value::Boolean(*b),
        LuaValue::Int(i) => Value::Integer(*i),
        LuaValue::Float(f) => Value::Number(*f),
        LuaValue::Text(text) => Value::String(lua.create_string(text)?),
        LuaValue::Table(entries) => {
            let (inner, new) = match raw(lua, table, key)? {
                Value::Table(inner) => (inner, false),
                _ => (lua.create_table()?, true),
            };
            for (key, value) in entries {
                put(lua, &inner, key, value)?;
            }
            if !new {
                return Ok(());
            }
            Value::Table(inner)
        }
    };
    table.raw_set(lua_key(lua, key)?, written)
}

impl LuaSystem {
    /// The state of the script: the globals it made and the state of `math.random`, without
    /// what its file makes by itself. Nothing is changed.
    ///
    /// # Errors
    /// The first value (in key order) that has no written form, or that passes the limits
    /// ([`STATE_DEPTH`], [`STATE_ENTRIES`], [`STATE_BYTES`]).
    pub fn state(&self) -> Result<LuaState, Unsaved> {
        let lua = self.lua();
        let origin = self.origin();
        let mut walk = Walk::new(origin);
        let mut names = BTreeSet::new();
        let mut other = false;
        let listed = lua.globals().for_each::<Value, Value>(|key, _| {
            match key_of(&key) {
                Some(key) => {
                    names.insert(key);
                }
                None => other = true,
            }
            Ok(())
        });
        listed.map_err(|e| walk.refuse(unread(&e)))?;
        if other {
            walk.path.push(LuaKey::Text(b"_G".to_vec()));
            return Err(
                walk.refuse("is a table with a key that is neither a string nor an integer")
            );
        }
        let made = origin.shapes.first().map(|s| &s.entries);
        names.extend(made.into_iter().flat_map(BTreeMap::keys).cloned());
        let mut globals = Vec::new();
        for name in names {
            let late = !made.is_some_and(|m| m.contains_key(&name));
            let there = raw(lua, &lua.globals(), &name).map_err(|e| walk.refuse(unread(&e)))?;
            // A name of the engine counts only when it is written.
            let before = (walk.entries, walk.bytes);
            let engine = origin.known.get(&name);
            if engine.is_some() {
                (walk.entries, walk.bytes) = (0, 0);
            }
            let value = match there {
                Value::Nil => Some(LuaValue::Gone),
                _ => walk.global(lua, &name)?,
            };
            match value {
                Some(value) if engine != Some(&value) => {
                    if engine.is_some() {
                        walk.path.push(name.clone());
                        walk.count(before.0, before.1)?;
                        walk.path.pop();
                    }
                    globals.push(LuaGlobal { name, value, late });
                }
                _ => (walk.entries, walk.bytes) = before,
            }
        }
        let random = random_state(self.random()).map_err(|e| Unsaved {
            path: "math.random".to_owned(),
            reason: format!("cannot be read: {e}"),
        })?;
        Ok(LuaState {
            random: (random != origin.random).then_some(random),
            globals,
        })
    }

    /// This script as its file makes it, with `state` written over: a new script to put in the
    /// place of this one, which does not change. A global of the state that the file made then
    /// and does not make now is dropped, and one the file makes that the state does not name has
    /// its first value; both are named.
    ///
    /// # Errors
    /// The refusals of [`LuaSystem::load_with`] for the same text, `ATL-LUA-0006` when the state
    /// does not fit the memory limit, and `InvalidArgument` for a state of the generator that it
    /// cannot have.
    pub fn restored(&self, state: &LuaState) -> Result<(Self, LuaCarry)> {
        let new = self.again()?;
        let first = new.state().unwrap_or_default();
        let saved: BTreeSet<&LuaKey> = state.globals.iter().map(|g| &g.name).collect();
        let name = |key: &LuaKey| path_text(std::slice::from_ref(key));
        let mut carry = LuaCarry {
            added: (first.globals.iter())
                .filter(|g| !saved.contains(&g.name))
                .map(|g| name(&g.name))
                .collect(),
            dropped: Vec::new(),
        };
        let lua = new.lua();
        let globals = lua.globals();
        for global in &state.globals {
            let there = raw(lua, &globals, &global.name).map_err(|e| new.refusal(&e))?;
            if global.late || !there.is_nil() {
                put(lua, &globals, &global.name, &global.value).map_err(|e| new.refusal(&e))?;
            } else if global.value != LuaValue::Gone {
                carry.dropped.push(name(&global.name));
            }
        }
        if let Some(random) = state.random {
            let restored = Pcg32::from_state(random).ok_or_else(|| {
                AtlasError::InvalidArgument("the increment of a random generator is odd".to_owned())
            })?;
            let mut random = new
                .random()
                .lock()
                .map_err(|_| AtlasError::Internal("the random generator is unusable".to_owned()))?;
            *random = restored;
        }
        Ok((new, carry))
    }
}

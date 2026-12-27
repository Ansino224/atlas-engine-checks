//! The contract of a script host (SHC-2; script-hosts-wasm-csharp section 3): what the engine
//! asks of a loaded script, whatever its language.
//!
//! [`ScriptHost`] is implemented by a loaded script; [`Language`] says what a language is and
//! loads its scripts. A run holds each script as a `Box<dyn ScriptHost>` and calls it once a
//! tick: the entities and the host calls of that tick are the script's own matter, so the trait
//! costs one dynamic call for each script.
//!
//! **A new version of a script** goes through three steps. The new text is loaded beside the
//! script that runs ([`Language::load`], on any thread); between two ticks the new script takes
//! over the state of the old one ([`ScriptHost::take_over`]); then it goes in its place. A
//! refusal in either step leaves the old script as it was, so there is nothing to undo.
//!
//! The debugger and the profiler have no part here until the packages that build them.

use std::any::Any;
use std::fmt;
use std::sync::Arc;

use atlas_core::{AtlasError, Diagnostic, Result};
use atlas_ecs::{JobSystem, World};
use atlas_lang::Value;
use atlas_reflect::TypeRegistry;
use atlas_vm::GlobalCarry;

use crate::{Bindings, EntitySinks, Exports, Frame, ScriptFailure};

/// Loads the script `text` of `file`; see [`ScriptHost::load`].
pub type LoadScript = fn(&str, &str, &Bindings, &Budgets) -> Result<Box<dyn ScriptHost>>;

/// A script language: what it is, and how its scripts load.
#[derive(Clone, Copy, Debug)]
pub struct Language {
    /// Its name, as a message says it.
    pub name: &'static str,
    /// The extension of its files, without the dot.
    pub extension: &'static str,
    /// The version of the language its scripts are written in.
    pub version: &'static str,
    /// A script reaches nothing but the calls the engine gives it.
    pub sandboxed: bool,
    /// The same script over the same world and input leaves the same bits on every machine.
    pub deterministic: bool,
    /// Loads a script of the language; [`load_as`] makes it from the type of its scripts.
    pub load: LoadScript,
}

/// Loads a script of the type `H`, for [`Language::load`].
///
/// # Errors
/// As [`ScriptHost::load`].
pub fn load_as<H: ScriptHost>(
    file: &str,
    text: &str,
    bindings: &Bindings,
    budgets: &Budgets,
) -> Result<Box<dyn ScriptHost>> {
    Ok(Box::new(H::load(file, text, bindings, budgets)?))
}

/// What one call of a script may use, each in the unit of its language. `None` asks for the
/// default of the language when a script loads, and says that the language has no such limit
/// when a script answers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Budgets {
    /// Steps of one call: units of cost of the Atlas script, instructions of Lua.
    pub steps: Option<u64>,
    /// Bytes: the stack of one call of the Atlas script, the whole state of a Lua script.
    pub memory: Option<u64>,
    /// Calls inside each other.
    pub depth: Option<u32>,
}

/// What became of each name of a script's state when another version of the script took it, in
/// the order of the scripts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Carry {
    /// Both have it: its value is kept.
    pub kept: Vec<String>,
    /// Both have it, with another type: the first value of the new script.
    pub reset: Vec<String>,
    /// Only the new script has it: its first value.
    pub added: Vec<String>,
    /// Only the old one had it.
    pub dropped: Vec<String>,
    /// The language keeps no variable of the script: they start again, and only the exported
    /// fields of a behaviour are listed.
    pub afresh: bool,
}

impl From<GlobalCarry> for Carry {
    fn from(carry: GlobalCarry) -> Self {
        Self {
            kept: carry.kept,
            reset: carry.reset,
            added: carry.added,
            dropped: carry.dropped,
            afresh: false,
        }
    }
}

/// What a script knows, for a saved game: plain values that belong to no script.
#[derive(Clone, Debug, PartialEq)]
pub enum ScriptState {
    /// The variables of a language with declared types, in the order of their declaration.
    Variables(Vec<(String, Value)>),
    /// The globals of a language whose values carry their type.
    Globals(StateGlobals),
}

impl ScriptState {
    /// Whether there is nothing to keep.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Variables(list) => list.is_empty(),
            Self::Globals(globals) => globals.is_empty(),
        }
    }
}

/// A key of a table: what a saved table may have. Integers come before texts, each in order.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum StateKey {
    /// An integer.
    Int(i64),
    /// A string (any bytes).
    Text(Vec<u8>),
}

/// A value of [`StateGlobals`].
#[derive(Clone, Debug, PartialEq)]
pub enum StateValue {
    /// A boolean.
    Bool(bool),
    /// An integer.
    Int(i64),
    /// A float.
    Float(f64),
    /// A string (any bytes).
    Text(Vec<u8>),
    /// A table, in key order.
    Table(Vec<(StateKey, StateValue)>),
    /// Nothing: the script's file makes a value here and the script took it away.
    Gone,
}

/// A global of a script's state.
#[derive(Clone, Debug, PartialEq)]
pub struct StateGlobal {
    /// Its name.
    pub name: StateKey,
    /// Its value.
    pub value: StateValue,
    /// The script made it while it ran: its file does not.
    pub late: bool,
}

/// The state of a script whose values carry their type.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StateGlobals {
    /// The state of the script's random generator; `None` while it is as the file left it.
    pub random: Option<[u64; 2]>,
    /// The globals, in key order.
    pub globals: Vec<StateGlobal>,
}

impl StateGlobals {
    /// Whether the script is as its file left it.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.random.is_none() && self.globals.is_empty()
    }
}

/// A value that has no written form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unsaved {
    /// Where it is: `doors[3].on_open`.
    pub path: String,
    /// What it is, to read after "it".
    pub reason: String,
}

/// Why the state of a script cannot be read.
#[derive(Debug)]
pub enum StateError {
    /// It holds a value that has no written form.
    Unsaved(Unsaved),
    /// The script itself is broken.
    Failed(AtlasError),
}

/// A loaded script, whatever its language.
///
/// Extension trait: a script language of the engine implements it, and passes the conformance
/// suite (`crate::conformance`) before a run uses it.
pub trait ScriptHost: Any + fmt::Debug + Send {
    /// Loads the script `text` of `file` against the components of `bindings`: checked, its
    /// entries found, its first values made. No entry runs.
    ///
    /// # Errors
    /// What the language refuses at load, naming the file and, where there is one, the line.
    fn load(file: &str, text: &str, bindings: &Bindings, budgets: &Budgets) -> Result<Self>
    where
        Self: Sized;

    /// The language of the script.
    fn language(&self) -> &'static Language;

    /// The file it was loaded from.
    fn file(&self) -> &str;

    /// The entries the script has: `tick`, `tick_paused` or both, found when it loaded.
    fn entries(&self) -> Vec<&'static str>;

    /// The components it only reads, in the order it declares them.
    fn reads(&self) -> Vec<&str>;

    /// The components it writes, in the order it declares them.
    fn writes(&self) -> Vec<&str>;

    /// Whether [`reads`](Self::reads), [`writes`](Self::writes) and its own values of a
    /// [`behaviours`](Self::behaviours) are all it touches of the world, on the entity each call runs
    /// for: then it may run beside other systems.
    fn writes_only_its_entity(&self) -> bool;

    /// The components the script is, in its order: each runs only for the entities whose
    /// [`Behaviours`](crate::Behaviours) carry it, with their own values of its fields. None for a
    /// script that is only a system. A language that says no names has one at most, with the name
    /// of the file.
    fn behaviours(&self) -> Vec<&Arc<Exports>>;

    /// Runs the entry of the tick (`tick_paused` while the game of `sinks` is paused) for each
    /// entity that has every declared component, once without components, each call within the
    /// [`budgets`](Self::budgets). A call that fails leaves its entity as it was and asks for
    /// nothing. Gives the calls that failed, in entity order.
    ///
    /// # Determinism
    /// The world, the failures and the requests are the same with any number of workers in
    /// `jobs`; a language that cannot share out its entities runs them on the calling thread.
    fn run_tick(
        &mut self,
        jobs: &JobSystem,
        world: &mut World,
        types: &TypeRegistry,
        frame: &Frame<'_>,
        sinks: EntitySinks<'_>,
    ) -> Vec<ScriptFailure>;

    /// What the script knows, for a saved game. Nothing is changed.
    ///
    /// # Errors
    /// A value with no written form, and a script that lost its state.
    fn saved_state(&self) -> std::result::Result<ScriptState, StateError>;

    /// A warning for each place of the file where the script may keep what
    /// [`saved_state`](Self::saved_state) does not read.
    fn unsaved_places(&self) -> Vec<Diagnostic>;

    /// This script as its file makes it, with the state `saved` (`None` for nothing saved)
    /// written over: a new script to put in the place of this one, which does not change.
    /// `None` when `saved` is the state of a script in another language.
    ///
    /// # Errors
    /// What the language refuses at load, and a state the script cannot hold.
    fn with_state(
        &self,
        saved: Option<&ScriptState>,
    ) -> Result<Option<(Box<dyn ScriptHost>, Carry)>>;

    /// This script, loaded from the new text of the file of `old`, takes over the state and the
    /// budgets of `old`, as far as its language does. `old` does not change.
    ///
    /// # Errors
    /// `old` lost its state, is a script of another host, or is a behaviour where this one is a
    /// system (or the other way round): the entities that carry it are made with the scene.
    fn take_over(&mut self, old: &dyn ScriptHost) -> Result<Carry>;

    /// The budgets of each call.
    fn budgets(&self) -> Budgets;

    /// The bytes the state of the script holds now.
    fn memory_used(&self) -> u64;
}

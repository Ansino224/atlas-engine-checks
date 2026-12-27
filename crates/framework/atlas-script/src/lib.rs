//! What every script language of Atlas shares (`docs/modules/atlas-script.md`): the contract of
//! a script host, the bindings made from reflection, the table of engine calls, and what a
//! script needs to run.
//!
//! - [`ScriptHost`] is what the engine asks of a loaded script and [`Language`] what a language
//!   is; `atlas-script-as` and `atlas-script-lua` implement them.
//! - [`Bindings`] is what a script can name: the reflected components, and the engine calls.
//! - [`CALLS`] is the one table of engine calls. Every language builds its calls from it, so a
//!   new call is one row and one Rust function.
//! - [`Frame`] and [`EntitySinks`] are what a tick reads and where its requests go,
//!   [`ScriptFailure`] what a failed call leaves, and [`Running`] answers the calls of a script
//!   while it runs, in whatever language it is written.

mod bindings;
mod bodies;
mod calls;
#[cfg(feature = "conformance")]
pub mod conformance;
mod contacts;
mod entity_calls;
pub mod errors;
mod game;
mod host;
mod log;
mod maths;
mod physics_calls;
mod pointer;
mod program;
mod random;
mod requests;
mod run;
mod run_settings;
mod spawn;
mod texts;
mod value_types;
mod values;

/// A value of a script with declared types.
pub use atlas_lang::Value as ScriptValue;
pub use atlas_vm::one_nan;
pub use bindings::{
    register_math, Bindings, BoundComponent, BoundField, BoundWhole, Unbound, ENTRY,
    MAX_FIELD_DEPTH,
};
pub use bodies::{Bodies, BodyCall, Teleport, MAX_PHYSICS_NUMBER};
pub use calls::{Answer, Arg, Call, Does, Kind, Param, Permission, Permissions, CALLS};
pub use contacts::{axis_of, entity_id, out_of_range, Contact, Contacts};
pub use entity_calls::{EntityCall, RunCalls};
pub use game::{is_entry, GamePause, GameWishes, PAUSED_ENTRY};
pub use host::{
    load_as, Budgets, Carry, Language, LoadScript, ScriptHost, ScriptState, StateError,
    StateGlobal, StateGlobals, StateKey, StateValue, Unsaved,
};
pub use log::{
    line_text, script_category, LogCap, ScriptLog, GAME_CATEGORY, LINES_PER_TICK, LINE_BYTES,
};
pub use physics_calls::{BodyIs, BodyMotion, Cast, CastShape, Hit, MAX_CASTS};
pub use pointer::Pointer;
pub use program::{
    fault, Behaviours, CheckedScript, Exports, OwnComponent, OwnField, OwnValues, ProgramLanguage,
    ProgramSystem, Unit, View,
};
pub use requests::{
    AnimCall, AnimParams, SaveCall, Saves, SoundCall, Sounds, UiScreens, UI_EVENT_PREFIX,
};
pub use run::{ActionState, Ask, EntitySinks, Frame, Running, ScriptFailure};
pub use run_settings::{read_setting, setting_is, RunSettings, SettingValue, SettingWrites};
pub use spawn::{SpawnCall, SpawnCalls, Spawner};
pub use value_types::{ValueType, MAX_PARTS, VALUE_TYPES};
pub use values::{
    read_flag, read_number, value_name_ok, GameValue, GameValues, ValueWrites, MAX_VALUES,
    MAX_VALUE_NAME,
};

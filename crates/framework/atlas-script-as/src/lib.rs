//! The front end of the AngelScript-compatible script language of Atlas, level L0 (slice S1 of
//! [atlas-script-as](../../../docs/design/foundations/atlas-script-as.md), ADR 0033): the lexer,
//! the parser to a lossless concrete syntax tree, the formatter, the coded syntax diagnostics and
//! the language-server features that need no types (document symbols, folding ranges).
//!
//! One library serves the compiler, `atlas check`, the formatter, the Studio and the language
//! server (ADR 0023 decision 3). The grammar it accepts is
//! [atlas-script-as-grammar](../../../docs/design/foundations/atlas-script-as-grammar.md).
//!
//! ```
//! let parsed = atlas_script_as::parse("main.as", "void main() { int x = 1 }");
//! assert_eq!(parsed.diagnostics[0].code.to_string(), "ATL-LANG-0005"); // expected `;`
//! let pretty = atlas_script_as::format("main.as", "int  f( ){return 1;}").unwrap();
//! assert_eq!(pretty, "int f() {\n    return 1;\n}\n");
//! ```

mod bindings;
mod bodies;
mod contacts;
pub mod errors;
mod format;
mod game;
mod ide;
mod lexer;
mod log;
mod parser;
mod physics_calls;
mod pointer;
mod run_settings;
mod sema;
mod spawn;
mod syntax;
mod system;
mod token;
mod values;

pub use bindings::{
    host_function, host_function_of, register_math, Bindings, BoundComponent, BoundField, HostFn,
    Param, Unbound, ENTRY, HOST_FUNCTIONS, MAX_FIELD_DEPTH,
};
pub use bodies::{Bodies, BodyCall, EntitySinks, Teleport, BODY_CALLS, MAX_PHYSICS_NUMBER};
pub use contacts::{
    axis_of, contact_answer, contact_at, contact_other_on, entity_id, out_of_range, Contact,
    ContactAnswer, Contacts, CONTACT_CALLS,
};

/// What a reload did with each module variable ([`ScriptSystem::keep_state_of`]).
pub use atlas_lang::Value as ScriptValue;
pub use atlas_vm::{GlobalCarry, Globals};
pub use format::{format, format_tree};
pub use game::{GamePause, GameWishes, GAME_CALLS, PAUSED_ENTRY};
pub use ide::{
    document_symbols, folding_ranges, FoldKind, FoldingRange, LineIndex, Position, Symbol,
    SymbolKind,
};
pub use lexer::{lex, Lexed};
pub use log::{
    call_level, level_named, script_category, LogCap, ScriptLog, GAME_CATEGORY, LINES_PER_TICK,
    LOG_CALLS,
};
pub use parser::{parse, Parse, MAX_DEPTH};
pub use physics_calls::{
    BodyIs, BodyMotion, Cast, CastShape, Hit, PhysicsAnswer, PhysicsArgs, PhysicsCall,
    PhysicsCalls, PhysicsContext, MAX_CASTS, PHYSICS_CALLS,
};
pub use pointer::{Pointer, POINTER_CALLS};
pub use run_settings::{
    read_setting, setting_is, RunSettings, SettingValue, SettingWrites, SETTING_CALLS,
};
pub use sema::{analyse, compile, compile_with, Compiled, View};
pub use spawn::{SpawnCall, SpawnCalls, Spawner, SPAWN_CALLS};
pub use syntax::{Element, Node, NodeKind, SyntaxTree};
pub use system::{
    ActionState, AnimCall, AnimParams, Frame, SaveCall, Saves, ScriptFailure, ScriptSystem,
    SoundCall, Sounds, UiScreens, UI_EVENT_PREFIX,
};
pub use token::{Token, TokenKind};
pub use values::{
    read_flag, read_number, value_name_ok, GameValue, GameValues, ValueWrites, MAX_VALUES,
    MAX_VALUE_NAME, VALUE_CALLS,
};

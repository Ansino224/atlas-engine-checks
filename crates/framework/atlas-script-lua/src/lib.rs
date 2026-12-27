//! Lua 5.4 as a project language (ADR 0003 and ADR 0047, amendments of 2026-11-28).
//!
//! This is the named FFI shell crate of [ADR 0040](../../../docs/adr/0040-confined-ffi-crates.md)
//! for Lua: it adopts `mlua` (the C interpreter, vendored) and no other crate calls C for Lua.
//! The shell itself writes no `unsafe`: every C call is inside `mlua`.
//!
//! A `.lua` file of a project is a system, in the same shape as an `.as` script
//! (`atlas-script-as` slice S4): its bindings come from reflection ([`Bindings`]), it declares
//! the components it reads and writes in a global `access` table, checked at load, it reads the
//! tick length and the input actions through host calls, and each call has an instruction
//! budget and the state a memory limit ([`LuaLimits`]).
//!
//! ```text
//! local SPEED = 2.0
//! access = { writes = { "LocalTransform" } }
//! function tick(e)
//!     local t = e.LocalTransform.translation
//!     t.x = t.x + action_value("move_x") * SPEED * dt()
//! end
//! ```
//!
//! With `---@behaviour` above `tick` the script is a component: it runs for the entities that carry
//! it, each with its own values of the fields it writes in the table `export` (IN-4, `fields.rs`).
//!
//! The sandbox is deterministic: `math` is the engine's (`atlas_math::det`, `Pcg32`), `pairs`
//! and `next` run in key order, no address reaches a script, and `os`, `io`, `debug`,
//! `require`, `package`, `dofile`, `loadfile`, `collectgarbage`, `coroutine`, `pcall`,
//! `xpcall`, `print`, `warn`, `string.dump`, the `^` operator and bytecode are refused at load
//! ([`check`]).
//!
//! [`Bindings`]: atlas_script::Bindings

pub mod errors;
mod fields;
mod keys;
mod locals;
mod pattern;
mod sandbox;
mod scan;
mod state;
mod steps;
mod system;

/// The state of a script for a saved game, in the form every script host shares.
pub use atlas_script::{
    StateGlobal as LuaGlobal, StateGlobals as LuaState, StateKey as LuaKey, StateValue as LuaValue,
    Unsaved,
};
pub use locals::held_locals;
pub use scan::{check, REFUSED_GLOBALS};
pub use state::{LuaCarry, STATE_BYTES, STATE_DEPTH, STATE_ENTRIES};
pub use system::{LuaSystem, LANGUAGE};

/// The instruction budget of one call of `tick` (and of the script's top level at load).
pub const DEFAULT_INSTRUCTIONS: u64 = 1_000_000; // fixed: the step budget of an .as call (atlas_vm::Limits); LuaLimits sets another
/// The memory limit of a script's Lua state, in bytes.
pub const DEFAULT_MEMORY: usize = 16 << 20; // fixed: room for the tables of a script; LuaLimits sets another

/// The limits of a Lua script.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LuaLimits {
    /// Steps one call may make, each about an instruction of Lua; the call stops with
    /// `ATL-LUA-0005` when it reaches them. The start of a function, each turn of a loop and each
    /// `goto` back pay for the statements there, and a function pays for what it does by the
    /// length of its values, so a call stops at the same place on every machine.
    pub instructions: u64,
    /// Bytes the script's state may hold; an allocation past them fails with `ATL-LUA-0006`.
    pub memory: usize,
}

impl Default for LuaLimits {
    fn default() -> Self {
        Self {
            instructions: DEFAULT_INSTRUCTIONS,
            memory: DEFAULT_MEMORY,
        }
    }
}

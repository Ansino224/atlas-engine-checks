//! The Lua state of a script: the libraries it gets, the engine's deterministic `math` table,
//! the instruction budget of each call (a count hook) and the memory limit of the state, and
//! how a failure of `mlua` becomes a coded refusal.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use atlas_core::{AtlasError, Diagnostic};
use atlas_math::{det, fnv1a64, Pcg32};
use atlas_script::{one_nan, Call};
use mlua::{
    Error as LuaError, HookTriggers, Lua, LuaOptions, MultiValue, StdLib, Table, Value, VmState,
};

use crate::errors::{BUDGET, FAILED, MEMORY};
use crate::scan::check;

/// The sandbox code run before the script.
const PRELUDE: &str = include_str!("prelude.lua"); // fixed: the sandbox source of this crate

/// The stock `math` functions that are exact in IEEE 754 and kept as they are.
const EXACT_MATH: [&str; 14] = [
    "abs",
    "ceil",
    "floor",
    "fmod",
    "huge",
    "max",
    "maxinteger",
    "min",
    "mininteger",
    "modf",
    "pi",
    "tointeger",
    "type",
    "ult",
]; // fixed: Lua 5.4's exact functions and constants; the rest call the platform's C maths

/// The instruction count of the current call, against its budget.
#[derive(Debug)]
pub(crate) struct Budget {
    limit: u64,
    used: AtomicU64,
}

impl Budget {
    pub(crate) fn new(limit: u64) -> Arc<Self> {
        Arc::new(Self {
            limit,
            used: AtomicU64::new(0),
        })
    }

    /// Whether the last call stopped at the budget.
    pub(crate) fn exhausted(&self) -> bool {
        self.used.load(Ordering::Relaxed) >= self.limit
    }

    /// Charges `steps` of work done outside the VM (the pattern functions); fails like the
    /// count hook when the budget is spent.
    pub(crate) fn charge(&self, steps: u64) -> mlua::Result<()> {
        let used = self.used.fetch_add(steps, Ordering::Relaxed);
        if used.saturating_add(steps) >= self.limit {
            return Err(LuaError::runtime("the instruction budget is spent"));
        }
        Ok(())
    }

    /// The count so far (instructions are added each time the hook fires).
    #[cfg(test)]
    pub(crate) fn used(&self) -> u64 {
        self.used.load(Ordering::Relaxed)
    }

    /// Starts the count of a call: the hook fires after `limit` instructions (in steps of at
    /// most `u32::MAX`), and the call stops when the count reaches the limit.
    pub(crate) fn arm(self: &Arc<Self>, lua: &Lua) -> mlua::Result<()> {
        self.used.store(0, Ordering::Relaxed);
        let step = u32::try_from(self.limit).unwrap_or(u32::MAX);
        let budget = Arc::clone(self);
        lua.set_hook(
            HookTriggers::new().every_nth_instruction(step),
            move |_, _| {
                let used = budget.used.fetch_add(u64::from(step), Ordering::Relaxed);
                if used + u64::from(step) >= budget.limit {
                    return Err(LuaError::runtime("the instruction budget is spent"));
                }
                Ok(VmState::Continue)
            },
        )
    }
}

/// The text of `error` for a diagnostic: Lua's message with its `file:line:` and without the
/// stack traceback.
pub(crate) fn message(error: &LuaError) -> String {
    let text = match error {
        LuaError::RuntimeError(m) | LuaError::MemoryError(m) => m.clone(),
        LuaError::SyntaxError { message, .. } => message.clone(),
        LuaError::CallbackError { cause, .. } | LuaError::WithContext { cause, .. } => {
            message(cause)
        }
        other => other.to_string(),
    };
    let text = text
        .split("\nstack traceback:")
        .next()
        .unwrap_or_default()
        .trim_end();
    text.replace('\n', " ")
}

/// The coded refusal of a failed `mlua` call of the script `file`: the budget, the memory
/// limit, a coded error raised by the host (kept with its own code), or `failed` built from the
/// message.
pub(crate) fn refusal(
    error: &LuaError,
    file: &str,
    budget: &Budget,
    memory: usize,
    failed: &atlas_core::ErrorInfo,
) -> AtlasError {
    let coded = |info, args: &[(&str, String)]| AtlasError::coded(Diagnostic::new(info, args));
    let script = ("script", file.to_owned());
    if budget.exhausted() {
        return coded(&BUDGET, &[script, ("limit", budget.limit.to_string())]);
    }
    // Allocations fail in Lua code, in a C library function, or in `gsub`, whose result is
    // built in Rust and arrives wrapped as a callback error.
    if is_memory(error) {
        return coded(&MEMORY, &[script, ("limit", memory.to_string())]);
    }
    if let Some(AtlasError::Coded(diagnostic)) = error.downcast_ref::<AtlasError>() {
        return AtlasError::coded((**diagnostic).clone());
    }
    let reason = message(error);
    let line = line_in(&reason, file);
    let refused = Diagnostic::new(failed, &[script, ("reason", reason)]);
    AtlasError::coded(match line {
        Some(line) => refused.with_context("line", line.to_string()),
        None => refused,
    })
}

/// Whether `error` is a memory error, directly or as the cause of a host callback's error.
pub(crate) fn is_memory(error: &LuaError) -> bool {
    match error {
        LuaError::MemoryError(_) => true,
        LuaError::CallbackError { cause, .. } | LuaError::WithContext { cause, .. } => {
            is_memory(cause)
        }
        _ => false,
    }
}

/// The line a Lua message names for the chunk `file` (`file:3: unexpected symbol`).
pub(crate) fn line_in(message: &str, file: &str) -> Option<u32> {
    let prefix = format!("{file}:");
    let at = message.find(&prefix)? + prefix.len();
    let rest = &message[at..];
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 || rest.as_bytes().get(digits) != Some(&b':') {
        return None;
    }
    rest[..digits].parse().ok()
}

/// The error of a poisoned random generator (a panic while it was locked).
fn poisoned<T>(_: T) -> LuaError {
    LuaError::runtime("the random generator is unusable")
}

/// A host error as a Lua error, kept whole so [`refusal`] finds its code again.
pub(crate) fn raise(error: AtlasError) -> LuaError {
    LuaError::external(error)
}

/// The generator behind `math.random`, shared by the functions of the state and the system.
pub(crate) type Generator = Arc<Mutex<Pcg32>>;

/// A function of one number.
type Unary = fn(f64) -> f64;

/// The engine's deterministic `math` table: the exact stock functions, the elementary functions
/// of `atlas_math::det` with one `NaN` for all ([`one_nan`]), `math.pow`, and `math.random` on `Pcg32`, first seeded from the
/// script's name.
fn math_table(lua: &Lua, file: &str) -> mlua::Result<(Table, Generator)> {
    let stock: Table = lua.globals().raw_get("math")?;
    let math = lua.create_table()?;
    for name in EXACT_MATH {
        math.raw_set(name, stock.raw_get::<Value>(name)?)?;
    }
    let unary: [(&str, Unary); 7] = [
        ("sin", det::sin),
        ("cos", det::cos),
        ("tan", det::tan),
        ("asin", det::asin),
        ("acos", det::acos),
        ("exp", det::exp),
        ("sqrt", f64::sqrt),
    ];
    for (name, f) in unary {
        math.raw_set(
            name,
            lua.create_function(move |_, x: f64| Ok(one_nan(f(x))))?,
        )?;
    }
    math.raw_set(
        "atan",
        lua.create_function(|_, (y, x): (f64, Option<f64>)| {
            Ok(one_nan(
                x.map_or_else(|| det::atan(y), |x| det::atan2(y, x)),
            ))
        })?,
    )?;
    math.raw_set(
        "log",
        lua.create_function(|_, (x, base): (f64, Option<f64>)| {
            let log = base.map_or_else(|| det::ln(x), |b| det::ln(x) / det::ln(b));
            Ok(one_nan(log))
        })?,
    )?;
    math.raw_set(
        "pow",
        lua.create_function(|_, (x, y): (f64, f64)| Ok(one_nan(det::powf(x, y))))?,
    )?;
    let seed = fnv1a64(file.as_bytes());
    let rng = Arc::new(Mutex::new(Pcg32::new(seed, 0)));

    let state = Arc::clone(&rng);
    math.raw_set(
        "random",
        lua.create_function(move |_, (m, n): (Option<i64>, Option<i64>)| {
            let mut rng = state.lock().map_err(poisoned)?;
            let (low, high) = match (m, n) {
                (None, _) => return Ok(Value::Number(rng.next_f64())),
                (Some(0), None) => return Ok(Value::Integer(rng.next_u64().cast_signed())),
                (Some(m), None) => (1, m),
                (Some(m), Some(n)) => (m, n),
            };
            if low > high {
                return Err(LuaError::runtime(
                    "bad argument to 'random' (interval is empty)",
                ));
            }
            let span = high.wrapping_sub(low).cast_unsigned();
            let draw = rng.next_u64();
            let offset = if span == u64::MAX {
                draw
            } else {
                draw % (span + 1)
            };
            Ok(Value::Integer(low.wrapping_add(offset.cast_signed())))
        })?,
    )?;
    let seeded = Arc::clone(&rng);
    math.raw_set(
        "randomseed",
        lua.create_function(move |_, n: Option<i64>| {
            let mut state = seeded.lock().map_err(poisoned)?;
            *state = Pcg32::new(n.map_or(seed, i64::cast_unsigned), 0);
            Ok(())
        })?,
    )?;
    Ok((math, rng))
}

/// A new sandboxed state for the script `file`: base, `string`, `table` and `utf8` with the
/// prelude's changes, the deterministic `math`, the names of `calls`, and the memory limit. Returns it with the table
/// the host calls of a tick go in and the generator of `math.random`.
pub(crate) fn state(
    file: &str,
    calls: &[Call],
    memory: usize,
) -> mlua::Result<(Lua, Table, Generator)> {
    let lua = Lua::new_with(
        StdLib::STRING | StdLib::TABLE | StdLib::UTF8 | StdLib::MATH,
        LuaOptions::default(),
    )?;
    let (math, random) = math_table(&lua, file)?;
    lua.globals().raw_set("math", math)?;
    let host = lua.create_table()?;
    let name = file.to_owned();
    let check_text = lua.create_function(move |_, text: mlua::LuaString| {
        check(&name, &text.to_string_lossy()).map_err(raise)
    })?;
    let names = lua.create_sequence_from(calls.iter().map(|call| call.flat))?;
    lua.load(PRELUDE)
        .set_name("=sandbox")
        .call::<MultiValue>((host.clone(), check_text, names))?;
    lua.set_memory_limit(memory)?;
    Ok((lua, host, random))
}

/// The failure of a call that ended in `error`, with the code `FAILED` for a plain Lua error.
pub(crate) fn call_refusal(
    error: &LuaError,
    file: &str,
    budget: &Budget,
    memory: usize,
) -> AtlasError {
    refusal(error, file, budget, memory, &FAILED)
}

//! The Lua state of a script: the libraries it gets, the engine's deterministic `math` table,
//! the budget of each call and the memory limit of the state, and how a failure of `mlua` becomes
//! a coded refusal.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use atlas_core::{AtlasError, Diagnostic};
use atlas_math::{det, fnv1a64, Pcg32};
use atlas_script::{one_nan, Call};
use mlua::chunk::ChunkMode;
use mlua::{
    Error as LuaError, FromLua, Function, Lua, LuaOptions, LuaString, StdLib, Table, Value,
};

use crate::errors::{BUDGET, FAILED, LOAD, MEMORY};
use crate::scan::{check, refused};
use crate::steps::{counted, Count, Refused};

/// The sandbox code run before the script: one text in two files.
const PRELUDE: &str = concat!(
    include_str!("prelude.lua"),
    include_str!("prelude_library.lua")
); // fixed: the sandbox source of this crate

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

/// Bytes that a function reads or writes for one step of the budget.
pub(crate) const BYTES_PER_STEP: u64 = 16; // fixed: a step is about an instruction (some ns), and the slowest work by length (a scan of UTF-8) about 1 ns a byte
/// Steps that a script makes between two looks of the host.
pub(crate) const SLICE: u64 = 1000; // fixed: a look costs about as much as 50 instructions
/// Bytes that a step may allocate for its own price.
const BYTES_ALLOWED: u64 = 256; // fixed: a table with three fields is about 25 bytes a step
/// Where a state keeps the table that says whether its garbage was collected.
const MARK: &str = "atlas.mark"; // fixed: a name of our own in the registry of Lua
/// Room that counting a text takes for each of its bytes, outside the state.
const ROOM_PER_BYTE: usize = 100; // fixed: a token of one byte takes 40, a comparison of three about 200

/// The steps of the current call, against its budget.
///
/// The text of a script counts its steps itself ([`crate::steps`]): it takes them from the first
/// entry of the table of the state, and when that is spent the host looks ([`Budget::look`]).
#[derive(Debug)]
pub(crate) struct Budget {
    limit: u64,
    used: AtomicU64,
    /// Steps since the last collection that a look saw end.
    since: AtomicU64,
}

impl Budget {
    pub(crate) fn new(limit: u64) -> Arc<Self> {
        Arc::new(Self {
            limit,
            used: AtomicU64::new(0),
            since: AtomicU64::new(0),
        })
    }

    /// Whether the last call stopped at the budget.
    pub(crate) fn exhausted(&self) -> bool {
        self.used() >= self.limit
    }

    /// Charges `steps`; fails when the budget is spent.
    pub(crate) fn charge(&self, steps: u64) -> mlua::Result<()> {
        // One thread at a time runs a state, so nothing comes between the read and the write.
        let used = self.used().saturating_add(steps);
        self.used.store(used, Ordering::Relaxed);
        if used >= self.limit {
            return Err(spent());
        }
        Ok(())
    }

    /// Charges the work of a function that read or wrote `bytes` bytes.
    pub(crate) fn charge_bytes(&self, bytes: usize) -> mlua::Result<()> {
        self.charge(bytes as u64 / BYTES_PER_STEP)
    }

    /// The count so far (the steps of the script are added at each look).
    pub(crate) fn used(&self) -> u64 {
        self.used.load(Ordering::Relaxed)
    }

    /// The steps between two looks: [`SLICE`] or a little less, so that the last look is at the
    /// limit.
    fn slice(&self) -> u64 {
        self.limit.div_ceil(self.limit.div_ceil(SLICE))
    }

    /// Starts the count of a call in the table `count` of the state: nothing of the call before
    /// is left in it, so each call ends at the same place whatever ran before.
    pub(crate) fn arm(&self, count: &Table) -> mlua::Result<()> {
        self.used.store(0, Ordering::Relaxed);
        // Nothing is known of the collections before the first look, so all is allowed.
        self.since.store(u64::MAX, Ordering::Relaxed);
        count.raw_set(1, self.slice())
    }

    /// Charges the steps of a script that has `left` of its slice (less than nothing when the
    /// last statements took more) and gives it the next.
    ///
    /// Lua joins two texts with `..` in one instruction, however long they are, and nothing of
    /// ours sees it; but the text it makes is soon garbage. So a look asks whether a collection
    /// ended since the last (it took a table that only a weak one holds): Lua starts one when the
    /// memory has about doubled, so about what is in use was allocated since, and what is more
    /// than [`BYTES_ALLOWED`] a step is paid as work by length.
    ///
    /// A budget that is spent stays spent: every later look fails too, so the `__close` handlers
    /// of the variables that the error leaves behind end at once.
    fn look(&self, lua: &Lua, left: i64) -> mlua::Result<u64> {
        let slice = self.slice();
        let mut due = slice.saturating_add_signed(left.saturating_neg());
        let ran = self.since.load(Ordering::Relaxed).saturating_add(due);
        self.since.store(ran, Ordering::Relaxed);
        let mark: Table = lua.named_registry_value(MARK)?;
        if mark.raw_get::<Value>(1)?.is_nil() {
            mark.raw_set(1, lua.create_table()?)?;
            self.since.store(0, Ordering::Relaxed);
            let allowed = ran.saturating_mul(BYTES_ALLOWED);
            due += (lua.used_memory() as u64).saturating_sub(allowed) / BYTES_PER_STEP;
        }
        self.charge(due)?;
        Ok(slice)
    }

    /// The argument at `at` as Lua converts it to a number. A text is paid by its length.
    fn number<T: FromLua>(&self, lua: &Lua, at: usize, value: Value) -> mlua::Result<T> {
        if let Value::String(text) = &value {
            self.charge_bytes(text.as_bytes().len())?;
        }
        T::from_lua(value, lua).map_err(|error| LuaError::BadArgument {
            to: None,
            pos: at,
            name: None,
            cause: Arc::new(error),
        })
    }
}

/// The counted text of `text`, which Lua compiles, of the script `file`.
fn count(file: &str, text: &[u8]) -> mlua::Result<Vec<u8>> {
    counted(text, Count::Script).map_err(|why| {
        raise(match why {
            Refused::Name(name, line) => refused(file, &name, line),
            Refused::Unread(line) => {
                let reason = format!("{file}:{line}: the engine cannot count the steps from here");
                let args = [("script", file.to_owned()), ("reason", reason)];
                AtlasError::coded(Diagnostic::new(&LOAD, &args))
            }
        })
    })
}

/// The chunk of the script `file`, whose steps go in the table `steps` of the state.
pub(crate) fn chunk(lua: &Lua, file: &str, text: &str, steps: &Table) -> mlua::Result<Function> {
    let compile = |text: &[u8]| {
        let chunk = lua.load(text).set_name(format!("={file}"));
        chunk.set_mode(ChunkMode::Text).into_function()
    };
    // First as it was written: its errors are about its own words, and what follows reads a text
    // that Lua takes.
    compile(text.as_bytes())?;
    compile(&count(file, text.as_bytes())?)?.call(steps)
}

fn spent() -> LuaError {
    LuaError::runtime("the instruction budget is spent")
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
    let mut reason = message(error);
    // An error of a function that the sandbox wraps names a line and a local of the sandbox: the
    // line of the script that called it is the first of the traceback.
    let own = reason
        .strip_prefix("sandbox:")
        .and_then(|r| r.split_once(": "))
        .filter(|(line, _)| line.bytes().all(|b| b.is_ascii_digit()));
    if let Some((_, rest)) = own {
        let rest = rest.split_once(" (local '").map_or(rest, |(rest, _)| rest);
        let full = error.to_string();
        let calls = full.split_once("stack traceback:").map_or("", |(_, t)| t);
        reason = match line_in(calls, file) {
            Some(line) => format!("{file}:{line}: {rest}"),
            None => rest.to_owned(),
        };
    }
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
fn math_table(lua: &Lua, file: &str, budget: &Arc<Budget>) -> mlua::Result<(Table, Generator)> {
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
        let paying = Arc::clone(budget);
        math.raw_set(
            name,
            lua.create_function(move |lua, x| Ok(one_nan(f(paying.number(lua, 1, x)?))))?,
        )?;
    }
    let paying = Arc::clone(budget);
    math.raw_set(
        "atan",
        lua.create_function(move |lua, (y, x)| {
            let y = paying.number(lua, 1, y)?;
            let x: Option<f64> = paying.number(lua, 2, x)?;
            Ok(one_nan(
                x.map_or_else(|| det::atan(y), |x| det::atan2(y, x)),
            ))
        })?,
    )?;
    let paying = Arc::clone(budget);
    math.raw_set(
        "log",
        lua.create_function(move |lua, (x, base)| {
            let x = paying.number(lua, 1, x)?;
            let base: Option<f64> = paying.number(lua, 2, base)?;
            let log = base.map_or_else(|| det::ln(x), |b| det::ln(x) / det::ln(b));
            Ok(one_nan(log))
        })?,
    )?;
    let paying = Arc::clone(budget);
    math.raw_set(
        "pow",
        lua.create_function(move |lua, (x, y)| {
            let (x, y) = (paying.number(lua, 1, x)?, paying.number(lua, 2, y)?);
            Ok(one_nan(det::powf(x, y)))
        })?,
    )?;
    let seed = fnv1a64(file.as_bytes());
    let rng = Arc::new(Mutex::new(Pcg32::new(seed, 0)));

    let (state, paying) = (Arc::clone(&rng), Arc::clone(budget));
    math.raw_set(
        "random",
        lua.create_function(move |lua, (m, n)| {
            let m: Option<i64> = paying.number(lua, 1, m)?;
            let n: Option<i64> = paying.number(lua, 2, n)?;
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
    let (seeded, paying) = (Arc::clone(&rng), Arc::clone(budget));
    math.raw_set(
        "randomseed",
        lua.create_function(move |lua, n| {
            let n: Option<i64> = paying.number(lua, 1, n)?;
            let mut state = seeded.lock().map_err(poisoned)?;
            *state = Pcg32::new(n.map_or(seed, i64::cast_unsigned), 0);
            Ok(())
        })?,
    )?;
    Ok((math, rng))
}

/// A new sandboxed state for the script `file`: base, `string`, `table` and `utf8` with the
/// prelude's changes, the deterministic `math`, the names of `calls`, and the memory limit; what
/// works by the length of its values pays to `budget`. Returns it with the table of the steps
/// ([`Budget::arm`]), the table the host calls of a tick go in and the generator of `math.random`.
pub(crate) fn state(
    file: &str,
    calls: &[Call],
    budget: &Arc<Budget>,
    memory: usize,
) -> mlua::Result<(Lua, Table, Table, Generator)> {
    let lua = Lua::new_with(
        StdLib::STRING | StdLib::TABLE | StdLib::UTF8 | StdLib::MATH,
        LuaOptions::default(),
    )?;
    let (math, random) = math_table(&lua, file, budget)?;
    lua.globals().raw_set("math", math)?;
    let host = lua.create_table()?;
    let name = file.to_owned();
    let check_text = lua.create_function(move |_, text: LuaString| {
        check(&name, &text.to_string_lossy()).map_err(raise)
    })?;
    let name = file.to_owned();
    let count_text = lua.create_function(move |lua, text: LuaString| {
        let text = text.as_bytes();
        let room = memory.saturating_sub(lua.used_memory());
        if text.len().saturating_mul(ROOM_PER_BYTE) > room {
            return Err(LuaError::MemoryError("not enough memory".to_owned()));
        }
        lua.create_string(count(&name, &text)?)
    })?;
    let names = lua.create_sequence_from(calls.iter().map(|call| call.flat))?;
    let paying = Arc::clone(budget);
    let pay = lua.create_function(move |_, bytes: f64| {
        // A negative count is none, and one too large is the largest: the cast does both.
        paying.charge(bytes as u64 / BYTES_PER_STEP)
    })?;
    let (mark, weak) = (lua.create_table()?, lua.create_table()?);
    weak.raw_set("__mode", "v")?;
    mark.set_metatable(Some(weak))?;
    lua.set_named_registry_value(MARK, mark)?;
    let looking = Arc::clone(budget);
    let look = lua.create_function(move |lua, left: i64| looking.look(lua, left))?;
    let steps = lua.create_table()?;
    budget.arm(&steps)?;
    let prelude = counted(PRELUDE.as_bytes(), Count::Loops)
        .map_err(|why| LuaError::runtime(format!("the sandbox is not counted: {why:?}")))?;
    let prelude: Function = lua.load(prelude).set_name("=sandbox").call(&steps)?;
    prelude.call::<()>((
        host.clone(),
        check_text,
        names,
        pay,
        &steps,
        look,
        count_text,
        crate::keys::install(&lua, budget)?,
    ))?;
    let string: Table = lua.globals().raw_get("string")?;
    crate::pattern::install(&lua, &string, budget, memory)?;
    lua.set_memory_limit(memory)?;
    Ok((lua, steps, host, random))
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

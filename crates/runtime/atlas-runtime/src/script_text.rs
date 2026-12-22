//! The `script_state` document, the section `scripts` of a save (SV-2, save-games design 19.4).
//!
//! ```text
//! //! atlas script_state 1
//! { scripts: [
//!     { file: "scripts/door.as", variables: [["open", "bool", true], ["turned", "f64", 0.25]] },
//!     { file: "scripts/bag.lua", random: [81, 43], globals: [
//!       ["coins", "int", 3], ["names", "table", [[1, "text", "first"]]], ["seen", "int", 2, "late"] ] },
//!   ],
//!   sounds: 12, pointer: true }
//! ```
//!
//! - A value is its name, its type and what it holds. A number that is not finite is its bits
//!   (`f64_bits`), so the value that comes back is the same to the last bit; the bits of a NaN are
//!   the processor's and no script reads them, so every NaN is written alike; a text that is not
//!   UTF-8 is `hex`. A key of a table that is such a text is a list with its hexadecimal digits.
//! - `gone` (no value) is what the file of a Lua script makes and the script took away; `late` is
//!   a global the script made while it ran.
//! - Scripts are in the order of their files, `.as` variables in that of their declaration, Lua
//!   globals and keys sorted, so equal states are equal bytes.
//! - A save is a file a person may change: every count, size and depth has a limit, and a
//!   document that is not exactly this one is refused whole (`ATL-SAVE-0010`).

use std::collections::BTreeMap;

use atlas_core::{err, AtlasError, Result};
use atlas_format::{parse, to_text, Document, Header, Limits};
use atlas_reflect::Value;
use atlas_save::errors::{BAD_WORLD, UNSAVED};
use atlas_script_as::ScriptValue;
#[cfg(feature = "lua")]
use atlas_script_lua::{LuaGlobal, LuaKey, LuaState, LuaValue};

/// The document type in the header.
const SCRIPT_STATE_TYPE: &str = "script_state"; // fixed: the format name of formats.toml
/// The version this build writes and reads.
pub(crate) const SCRIPT_STATE_VERSION: u32 = 1; // fixed: the schema version of the section
/// How many values the section may have, lists and their items counted.
const MAX_ITEMS: usize = 1 << 22; // fixed: what a load may build from a save of 16 MiB
/// How deep it may nest: two lists for each table, and the lists and structs around them.
const MAX_DEPTH: usize = 80; // fixed: over 2 * STATE_DEPTH + 6
/// How many bytes a text in it may have.
const MAX_TEXT: usize = 2 << 20; // fixed: the longest Lua text in hexadecimal
/// The last sound number a save may give: far from the end of the count.
const MAX_SOUNDS: u64 = 1 << 62; // fixed: no run starts this many sounds

/// The bits of every NaN, those of the world hash (ADR 0025).
const NAN_64: u64 = 0x7ff8_0000_0000_0000; // fixed: part of the format
/// The bits of every NaN of 32 bits.
const NAN_32: u32 = 0x7fc0_0000; // fixed: part of the format

/// The bits of `f`, the same for every NaN.
fn bits_of(f: f64) -> u64 {
    if f.is_nan() {
        NAN_64
    } else {
        f.to_bits()
    }
}

/// What one script knows.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Known {
    /// The module variables of an `.as` script, in the order of their declaration.
    Variables(Vec<(String, ScriptValue)>),
    /// The globals of a Lua script.
    #[cfg(feature = "lua")]
    Globals(LuaState),
    /// The globals of a Lua script in a build without Lua.
    #[cfg(not(feature = "lua"))]
    Globals,
}

/// What the section holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ScriptState {
    /// What each script knows, by its file.
    pub(crate) scripts: BTreeMap<String, Known>,
    /// The number of the last sound that code started; 0 for none.
    pub(crate) sounds: u64,
    /// A script wants the mouse pointer held.
    pub(crate) pointer: bool,
}

fn text(text: &str) -> Value {
    Value::Str(text.to_owned())
}

/// `[name, type, value]`.
fn entry(name: Value, ty: &str, value: Option<Value>) -> Vec<Value> {
    [name, text(ty)].into_iter().chain(value).collect()
}

fn variable(name: &str, value: ScriptValue) -> Value {
    let (ty, data) = match value {
        ScriptValue::Bool(b) => ("bool", Value::Bool(b)),
        ScriptValue::I32(i) => ("i32", Value::Int(i64::from(i))),
        ScriptValue::I64(i) => ("i64", Value::Int(i)),
        ScriptValue::U32(u) => ("u32", Value::UInt(u64::from(u))),
        ScriptValue::U64(u) => ("u64", Value::UInt(u)),
        ScriptValue::F32(f) if f.is_finite() => ("f32", Value::Float(f64::from(f))),
        ScriptValue::F32(f) => {
            let bits = if f.is_nan() { NAN_32 } else { f.to_bits() };
            ("f32_bits", Value::UInt(u64::from(bits)))
        }
        ScriptValue::F64(f) if f.is_finite() => ("f64", Value::Float(f)),
        ScriptValue::F64(f) => ("f64_bits", Value::UInt(bits_of(f))),
    };
    Value::List(entry(text(name), ty, Some(data)))
}

#[cfg(feature = "lua")]
mod lua {
    use std::fmt::Write as _;

    use super::{bits_of, entry, float, signed, text, LuaKey, LuaValue, Value};

    fn hex(bytes: &[u8]) -> String {
        let mut out = String::with_capacity(bytes.len() * 2);
        for byte in bytes {
            let _ = write!(out, "{byte:02x}");
        }
        out
    }

    /// The bytes of `hex`, which only a text that is not UTF-8 has.
    fn bytes_of(hex: &str) -> Option<Vec<u8>> {
        let digit = |d: u8| match d {
            b'0'..=b'9' => Some(d - b'0'),
            b'a'..=b'f' => Some(d - b'a' + 10),
            _ => None,
        };
        let pairs = hex.as_bytes().chunks(2);
        let bytes: Option<Vec<u8>> = pairs
            .map(|pair| match pair {
                [high, low] => Some(digit(*high)? << 4 | digit(*low)?),
                _ => None,
            })
            .collect();
        bytes.filter(|bytes| std::str::from_utf8(bytes).is_err())
    }

    pub(super) fn key(key: &LuaKey) -> Value {
        match key {
            LuaKey::Int(i) => Value::Int(*i),
            LuaKey::Text(bytes) => match std::str::from_utf8(bytes) {
                Ok(name) => text(name),
                Err(_) => Value::List(vec![Value::Str(hex(bytes))]),
            },
        }
    }

    pub(super) fn key_of(value: &Value) -> Option<LuaKey> {
        Some(match value {
            Value::Str(name) => LuaKey::Text(name.as_bytes().to_vec()),
            Value::List(items) => match items.as_slice() {
                [Value::Str(hex)] => LuaKey::Text(bytes_of(hex)?),
                _ => return None,
            },
            number => LuaKey::Int(signed(number)?),
        })
    }

    pub(super) fn value(name: &LuaKey, value: &LuaValue) -> Vec<Value> {
        let (ty, data) = match value {
            LuaValue::Gone => ("gone", None),
            LuaValue::Bool(b) => ("bool", Some(Value::Bool(*b))),
            LuaValue::Int(i) => ("int", Some(Value::Int(*i))),
            LuaValue::Float(f) if f.is_finite() => ("float", Some(Value::Float(*f))),
            LuaValue::Float(f) => ("f64_bits", Some(Value::UInt(bits_of(*f)))),
            LuaValue::Text(bytes) => match std::str::from_utf8(bytes) {
                Ok(read) => ("text", Some(text(read))),
                Err(_) => ("hex", Some(Value::Str(hex(bytes)))),
            },
            LuaValue::Table(entries) => {
                let entries = entries.iter().map(|(k, v)| Value::List(self::value(k, v)));
                ("table", Some(Value::List(entries.collect())))
            }
        };
        entry(key(name), ty, data)
    }

    pub(super) fn value_of(items: &[Value]) -> Option<(LuaKey, LuaValue)> {
        let [name, Value::Str(ty), data @ ..] = items else {
            return None;
        };
        let value = match (ty.as_str(), data) {
            ("gone", []) => LuaValue::Gone,
            ("bool", [Value::Bool(b)]) => LuaValue::Bool(*b),
            ("int", [i]) => LuaValue::Int(signed(i)?),
            ("float", [Value::Float(f)]) if f.is_finite() => LuaValue::Float(*f),
            ("f64_bits", [bits]) => LuaValue::Float(float(bits)?),
            ("text", [Value::Str(read)]) => LuaValue::Text(read.as_bytes().to_vec()),
            ("hex", [Value::Str(hex)]) => LuaValue::Text(bytes_of(hex)?),
            ("table", [Value::List(entries)]) => {
                let mut table: Vec<(LuaKey, LuaValue)> = Vec::with_capacity(entries.len());
                for item in entries {
                    let Value::List(items) = item else {
                        return None;
                    };
                    let (key, value) = value_of(items)?;
                    if table.last().is_some_and(|(last, _)| *last >= key) {
                        return None;
                    }
                    table.push((key, value));
                }
                LuaValue::Table(table)
            }
            _ => return None,
        };
        Some((key_of(name)?, value))
    }
}

/// A whole number of 64 bits.
fn whole(value: &Value) -> Option<u64> {
    match value {
        Value::Int(i) => u64::try_from(*i).ok(),
        Value::UInt(u) => Some(*u),
        _ => None,
    }
}

/// A whole number with a sign; the reader gives one that is not negative without it.
fn signed(value: &Value) -> Option<i64> {
    match value {
        Value::Int(i) => Some(*i),
        Value::UInt(u) => i64::try_from(*u).ok(),
        _ => None,
    }
}

/// A number that is not finite, by its bits.
fn float(bits: &Value) -> Option<f64> {
    Some(f64::from_bits(whole(bits)?)).filter(|f| !f.is_finite())
}

fn variable_of(item: &Value) -> Option<(String, ScriptValue)> {
    let Value::List(items) = item else {
        return None;
    };
    let [Value::Str(name), Value::Str(ty), data] = items.as_slice() else {
        return None;
    };
    let value = match (ty.as_str(), data) {
        ("bool", Value::Bool(b)) => ScriptValue::Bool(*b),
        ("i32", _) => ScriptValue::I32(i32::try_from(signed(data)?).ok()?),
        ("i64", _) => ScriptValue::I64(signed(data)?),
        ("u32", _) => ScriptValue::U32(u32::try_from(whole(data)?).ok()?),
        ("u64", _) => ScriptValue::U64(whole(data)?),
        ("f32", Value::Float(f)) => {
            let narrow = *f as f32;
            let exact = f64::from(narrow).to_bits() == f.to_bits() && f.is_finite();
            ScriptValue::F32(exact.then_some(narrow)?)
        }
        ("f32_bits", _) => {
            let f = f32::from_bits(u32::try_from(whole(data)?).ok()?);
            ScriptValue::F32(Some(f).filter(|f| !f.is_finite())?)
        }
        ("f64", Value::Float(f)) if f.is_finite() => ScriptValue::F64(*f),
        ("f64_bits", _) => ScriptValue::F64(float(data)?),
        _ => return None,
    };
    Some((name.clone(), value))
}

#[cfg(feature = "lua")]
fn globals(state: &LuaState, fields: &mut Vec<(String, Value)>) {
    if let Some([state, increment]) = state.random {
        let random = vec![Value::UInt(state), Value::UInt(increment)];
        fields.push(("random".to_owned(), Value::List(random)));
    }
    let globals = state.globals.iter().map(|global| {
        let mut items = lua::value(&global.name, &global.value);
        if global.late {
            items.push(text("late"));
        }
        Value::List(items)
    });
    fields.push(("globals".to_owned(), Value::List(globals.collect())));
}

/// The globals of a script, from its `item` and its list of globals.
#[cfg(feature = "lua")]
fn globals_of(item: &Value, list: &[Value]) -> Option<Known> {
    let mut state = LuaState::default();
    if let Some(random) = item.field("random") {
        let Value::List(numbers) = random else {
            return None;
        };
        let [number, increment] = numbers.as_slice() else {
            return None;
        };
        let numbers = [whole(number)?, whole(increment)?];
        // A generator whose increment is even does not visit its numbers: it is not one.
        atlas_math::Pcg32::from_state(numbers)?;
        state.random = Some(numbers);
    }
    for global in list {
        let Value::List(mut items) = global.clone() else {
            return None;
        };
        let late = matches!(items.as_slice(), [_, _, _, Value::Str(mark)] if mark == "late");
        if late {
            items.pop();
        }
        let (name, value) = lua::value_of(&items)?;
        if state.globals.last().is_some_and(|last| last.name >= name) {
            return None;
        }
        state.globals.push(LuaGlobal { name, value, late });
    }
    Some(Known::Globals(state))
}

/// How many values `value` is.
fn count(value: &Value) -> usize {
    match value {
        Value::List(items) => 1 + items.iter().map(count).sum::<usize>(),
        Value::Struct(fields) => 1 + fields.iter().map(|(_, v)| count(v)).sum::<usize>(),
        _ => 1,
    }
}

fn limits() -> Limits {
    Limits {
        max_depth: MAX_DEPTH,
        max_items: MAX_ITEMS,
        max_string: MAX_TEXT,
        ..Limits::default()
    }
}

/// The text of `state`.
///
/// # Errors
/// `ATL-SAVE-0011` when the scripts of the game together have more than the section may hold.
pub(crate) fn script_state_text(state: &ScriptState) -> Result<String> {
    let scripts = state
        .scripts
        .iter()
        .map(|(file, known)| {
            let mut fields = vec![("file".to_owned(), text(file))];
            match known {
                Known::Variables(list) => {
                    let list = list.iter().map(|(name, value)| variable(name, *value));
                    fields.push(("variables".to_owned(), Value::List(list.collect())));
                }
                #[cfg(feature = "lua")]
                Known::Globals(state) => globals(state, &mut fields),
                #[cfg(not(feature = "lua"))]
                Known::Globals => {}
            }
            Value::Struct(fields)
        })
        .collect();
    let mut fields = vec![("scripts".to_owned(), Value::List(scripts))];
    if state.sounds > 0 {
        fields.push(("sounds".to_owned(), Value::UInt(state.sounds)));
    }
    if state.pointer {
        fields.push(("pointer".to_owned(), Value::Bool(true)));
    }
    let value = Value::Struct(fields);
    let too_much = |limit: String| {
        let reason = format!("takes more than {limit} in a save");
        err!(
            UNSAVED,
            owner = "the game",
            value = "the state of all scripts",
            reason = reason
        )
    };
    if count(&value) > MAX_ITEMS {
        return Err(too_much(format!("{MAX_ITEMS} values")));
    }
    let text = to_text(&Document {
        header: Header {
            doc_type: SCRIPT_STATE_TYPE.to_owned(),
            version: SCRIPT_STATE_VERSION,
            schema: None,
        },
        value,
    })?;
    if text.len() > limits().max_bytes {
        return Err(too_much(format!("{} bytes", limits().max_bytes)));
    }
    Ok(text)
}

fn script_of(item: &Value) -> Option<(String, Known)> {
    let Some(Value::Str(file)) = item.field("file") else {
        return None;
    };
    let known = match (item.field("variables"), item.field("globals")) {
        (Some(Value::List(list)), None) => {
            let variables: Vec<_> = list.iter().map(variable_of).collect::<Option<_>>()?;
            let names: std::collections::BTreeSet<_> = variables.iter().map(|(n, _)| n).collect();
            if names.len() < variables.len() {
                return None;
            }
            Known::Variables(variables)
        }
        #[cfg(feature = "lua")]
        (None, Some(Value::List(list))) => globals_of(item, list)?,
        #[cfg(not(feature = "lua"))]
        (None, Some(Value::List(_))) => Known::Globals,
        _ => return None,
    };
    Some((file.clone(), known))
}

/// The fields a document may have besides its scripts; `None` for one that is not right.
fn rest_of(value: &Value) -> Option<(u64, bool)> {
    let sounds = value.field("sounds").map_or(Some(0), whole)?;
    let pointer = match value.field("pointer") {
        None => false,
        Some(Value::Bool(wished)) => *wished,
        Some(_) => return None,
    };
    (sounds <= MAX_SOUNDS).then_some((sounds, pointer))
}

/// Reads the section of the save `file`.
///
/// # Errors
/// `ATL-SAVE-0010` for a section that is not this document; the errors of the format.
pub(crate) fn script_state_of(file: &str, bytes: &[u8]) -> Result<ScriptState> {
    let bad = || -> AtlasError {
        let reason = "its scripts section is not a script state";
        err!(BAD_WORLD, file = file, reason = reason)
    };
    let text = std::str::from_utf8(bytes).map_err(|_| bad())?;
    let document = parse(file, text, &limits())?;
    if document.header.doc_type != SCRIPT_STATE_TYPE {
        return Err(bad());
    }
    document.expect_version(file, SCRIPT_STATE_VERSION)?;
    let Some(Value::List(items)) = document.value.field("scripts") else {
        return Err(bad());
    };
    let (sounds, pointer) = rest_of(&document.value).ok_or_else(bad)?;
    let mut scripts = BTreeMap::new();
    for item in items {
        let (name, known) = script_of(item).ok_or_else(bad)?;
        if scripts.insert(name, known).is_some() {
            return Err(bad());
        }
    }
    Ok(ScriptState {
        scripts,
        sounds,
        pointer,
    })
}

#[cfg(all(test, feature = "lua"))]
#[path = "script_text_tests.rs"]
mod tests;

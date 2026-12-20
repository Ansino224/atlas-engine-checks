//! The log calls of a Lua tick (LOG-6), with the semantics of the `.as` ones
//! (`atlas_script_as::ScriptLog`): `log_info(text)` and `log_info(category, text)` (the other
//! levels alike) write a line under `game` at once, `log_enabled(level)` and
//! `log_enabled(level, category)` answer whether such a line would be written. The text is
//! borrowed from Lua, never copied, when the run drops the line. A text or a name that is not a
//! string fails the call with `ATL-LUA-0010`; a name that is not a category or a level with
//! `ATL-SCR-0014`.

use std::cell::Cell;

use atlas_core::Severity;
use atlas_ecs::Entity;
use atlas_script_as::{call_level, level_named, script_category, ScriptLog, LOG_CALLS};
use mlua::{Value, Variadic};

use super::values::{name_of, refusal};
use crate::sandbox::raise;

/// A text argument at `at` of `call`, borrowed.
fn text_of<'v>(
    file: &str,
    call: &str,
    at: usize,
    value: &'v Value,
) -> mlua::Result<&'v mlua::LuaString> {
    match value {
        Value::String(s) => Ok(s),
        other => Err(refusal(file, call, at, other, "a text in a string")),
    }
}

/// The category the `named` argument of `call` gives (`game` without one).
fn category_of(file: &str, call: &str, named: Option<&Value>) -> mlua::Result<String> {
    let name = named.map(|n| name_of(file, call, n)).transpose()?;
    script_category(call, name.as_deref()).map_err(raise)
}

/// Writes one line of `call` at `level`; the arguments are `(text)` or `(category, text)`.
fn line(
    file: &str,
    call: &str,
    level: Severity,
    args: &[Value],
    log: Option<&dyn ScriptLog>,
    entity: Option<Entity>,
) -> mlua::Result<()> {
    let (named, text, at) = match args {
        [text] | [text, Value::Nil] => (None, text, 1),
        [named, text, ..] => (Some(named), text, 2),
        [] => (None, &Value::Nil, 1),
    };
    let text = text_of(file, call, at, text)?;
    let category = category_of(file, call, named)?;
    let Some(log) = log else {
        return Ok(());
    };
    // Borrowed: a valid text is not copied here (only a text that is not UTF-8 is, to mend it).
    match text.to_str() {
        Ok(text) => log.write(level, &category, entity, &text),
        Err(_) => log.write(level, &category, entity, &text.to_string_lossy()),
    }
    Ok(())
}

/// Sets the log calls of a tick in `host`; `entity` is the entity of the running call.
pub(super) fn log_calls<'scope, 'env: 'scope>(
    scope: &'scope mlua::Scope<'scope, 'env>,
    host: &mlua::Table,
    file: &'env str,
    log: Option<&'env dyn ScriptLog>,
    entity: &'env Cell<Option<Entity>>,
) -> mlua::Result<()> {
    for call in &LOG_CALLS[..5] {
        let level = call_level(call).unwrap_or(Severity::Info);
        let write = scope.create_function(move |_, args: Variadic<Value>| {
            line(file, call, level, &args, log, entity.get())
        })?;
        host.raw_set(*call, write)?;
    }
    let enabled = LOG_CALLS[5];
    let ask = scope.create_function(move |_, (level, named): (Value, Value)| {
        let level = level_named(enabled, &name_of(file, enabled, &level)?).map_err(raise)?;
        let named = (!named.is_nil()).then_some(&named);
        let category = category_of(file, enabled, named)?;
        Ok(log.is_some_and(|log| log.enabled(level, &category)))
    })?;
    host.raw_set(enabled, ask)
}

//! The game value calls of a Lua tick and `ui_shown` (GS-1a), with the semantics of the `.as`
//! ones (`atlas_script_as::ValueWrites`): `value_set_number(name, n)` and `value_set_bool(name,
//! b)` return whether the write was taken and keep it until the call ends well;
//! `value_number(name)` and `value_bool(name)` answer the value at the start of the call;
//! `ui_shown(name)` whether the screen is shown. A name that is not a string, or a value of the
//! other kind (Lua would convert a string to a number, or any value to a boolean), fails the
//! call with `ATL-LUA-0010`. The pause calls (GS-2a) are the `.as` ones too: `pause_game(pause)`
//! keeps its wish until the call ends well and answers whether the run can pause,
//! `game_paused()` whether this tick is paused; a wish that is not a boolean fails the call.
//! `quit_game()` (GS-2b) keeps its wish the same way and answers whether the run can quit.

use std::cell::{Cell, RefCell};

use atlas_core::{AtlasError, Diagnostic};
use atlas_script_as::{
    read_flag, read_number, Frame, GamePause, GameValue, GameValues, GameWishes, ValueWrites,
    GAME_CALLS, VALUE_CALLS,
};
use mlua::{Table, Value};

use super::found;
use crate::errors::BAD_VALUE;
use crate::sandbox::raise;

/// The `ATL-LUA-0010` of the argument `at` of `call`.
pub(super) fn refusal(file: &str, call: &str, at: usize, value: &Value, want: &str) -> mlua::Error {
    raise(AtlasError::coded(Diagnostic::new(
        &BAD_VALUE,
        &[
            ("script", file.to_owned()),
            ("field", format!("the argument {at} of {call}")),
            ("found", found(value)),
            ("expected", want.to_owned()),
        ],
    )))
}

/// The name a call's first argument gives.
pub(super) fn name_of(file: &str, call: &str, value: &Value) -> mlua::Result<String> {
    match value {
        Value::String(s) => Ok(s.to_string_lossy()),
        other => Err(refusal(file, call, 1, other, "a name in a string")),
    }
}

/// Sets the value calls of a tick in `host`; the writes of the running call wait in `writes`.
pub(super) fn value_calls<'scope, 'env: 'scope>(
    scope: &'scope mlua::Scope<'scope, 'env>,
    host: &Table,
    file: &'env str,
    values: Option<&'env dyn GameValues>,
    writes: &'env RefCell<ValueWrites>,
) -> mlua::Result<()> {
    let [set_number, set_bool, number, flag] = VALUE_CALLS;
    let calls = [
        scope.create_function(move |_, (name, value): (Value, Value)| {
            let name = name_of(file, set_number, &name)?;
            let value = match value {
                Value::Number(f) => f,
                Value::Integer(i) => i as f64,
                other => return Err(refusal(file, set_number, 2, &other, "a number")),
            };
            Ok(writes
                .borrow_mut()
                .set(values, &name, GameValue::Number(value)))
        })?,
        scope.create_function(move |_, (name, value): (Value, Value)| {
            let name = name_of(file, set_bool, &name)?;
            let Value::Boolean(value) = value else {
                return Err(refusal(file, set_bool, 2, &value, "a boolean"));
            };
            Ok(writes
                .borrow_mut()
                .set(values, &name, GameValue::Bool(value)))
        })?,
        scope.create_function(move |_, name: Value| {
            Ok(Value::Number(read_number(
                values,
                &name_of(file, number, &name)?,
            )))
        })?,
        scope.create_function(move |_, name: Value| {
            Ok(Value::Boolean(read_flag(
                values,
                &name_of(file, flag, &name)?,
            )))
        })?,
    ];
    for (name, call) in VALUE_CALLS.iter().zip(calls) {
        host.raw_set(*name, call)?;
    }
    Ok(())
}

/// Sets `ui_shown` (called `call`) of a tick in `host`: whether the screen is shown, `false`
/// without an interface.
pub(super) fn shown_call<'scope, 'env: 'scope>(
    scope: &'scope mlua::Scope<'scope, 'env>,
    host: &Table,
    file: &'env str,
    frame: &'env Frame<'env>,
    call: &'static str,
) -> mlua::Result<()> {
    let shown = scope.create_function(move |_, name: Value| {
        let name = name_of(file, call, &name)?;
        Ok(frame.screens.is_some_and(|s| s.shown(&name)))
    })?;
    host.raw_set(call, shown)
}

/// Sets the pause and quit calls of a tick in `host`; the wishes of the running call wait in
/// `wishes`.
pub(super) fn game_calls<'scope, 'env: 'scope>(
    scope: &'scope mlua::Scope<'scope, 'env>,
    host: &Table,
    file: &'env str,
    game: Option<&'env dyn GamePause>,
    wishes: &'env Cell<GameWishes>,
) -> mlua::Result<()> {
    let [pause, paused, quit] = GAME_CALLS;
    let ask = scope.create_function(move |_, value: Value| {
        let Value::Boolean(value) = value else {
            return Err(refusal(file, pause, 1, &value, "a boolean"));
        };
        wishes.set(GameWishes {
            pause: Some(value),
            ..wishes.get()
        });
        Ok(game.is_some())
    })?;
    host.raw_set(pause, ask)?;
    let answer = scope.create_function(move |_, ()| Ok(game.is_some_and(GamePause::paused)))?;
    host.raw_set(paused, answer)?;
    let leave = scope.create_function(move |_, ()| {
        wishes.set(GameWishes {
            quit: true,
            ..wishes.get()
        });
        Ok(game.is_some())
    })?;
    host.raw_set(quit, leave)
}

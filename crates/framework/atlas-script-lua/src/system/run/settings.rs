//! The setting calls of a Lua tick (runtime robustness RR-2), with the semantics of the `.as` ones
//! (`atlas_script_as::SettingWrites`): `setting_set_number(name, n)` and `setting_set_text(name,
//! text)` return whether the change was taken and keep it until the call ends well;
//! `setting_number(name)` and `setting_is(name, text)` answer what the setting holds at the start
//! of the call. A name or a text that is no string, or a number that is none, fails the call with
//! `ATL-LUA-0010`.

use std::cell::RefCell;

use atlas_script_as::{
    read_setting, setting_is, RunSettings, SettingValue, SettingWrites, SETTING_CALLS,
};
use mlua::{Table, Value};

use super::values::{name_of, refusal};

/// The text a call's second argument gives.
fn text_of(file: &str, call: &str, value: &Value) -> mlua::Result<String> {
    match value {
        Value::String(s) => Ok(s.to_string_lossy()),
        other => Err(refusal(file, call, 2, other, "a text in a string")),
    }
}

/// Sets the setting calls of a tick in `host`; the changes of the running call wait in `writes`.
pub(super) fn setting_calls<'scope, 'env: 'scope>(
    scope: &'scope mlua::Scope<'scope, 'env>,
    host: &Table,
    file: &'env str,
    settings: Option<&'env dyn RunSettings>,
    writes: &'env RefCell<SettingWrites>,
) -> mlua::Result<()> {
    let [set_number, set_text, number, is] = SETTING_CALLS;
    let calls = [
        scope.create_function(move |_, (name, value): (Value, Value)| {
            let name = name_of(file, set_number, &name)?;
            let value = match value {
                Value::Number(f) => f,
                Value::Integer(i) => i as f64,
                other => return Err(refusal(file, set_number, 2, &other, "a number")),
            };
            let value = SettingValue::Number(value);
            Ok(Value::Boolean(
                writes.borrow_mut().set(settings, &name, value),
            ))
        })?,
        scope.create_function(move |_, (name, text): (Value, Value)| {
            let name = name_of(file, set_text, &name)?;
            let value = SettingValue::Text(text_of(file, set_text, &text)?);
            Ok(Value::Boolean(
                writes.borrow_mut().set(settings, &name, value),
            ))
        })?,
        scope.create_function(move |_, name: Value| {
            let name = name_of(file, number, &name)?;
            Ok(Value::Number(read_setting(settings, &name)))
        })?,
        scope.create_function(move |_, (name, text): (Value, Value)| {
            let name = name_of(file, is, &name)?;
            let text = text_of(file, is, &text)?;
            Ok(Value::Boolean(setting_is(settings, &name, &text)))
        })?,
    ];
    for (name, call) in SETTING_CALLS.iter().zip(calls) {
        host.raw_set(*name, call)?;
    }
    Ok(())
}

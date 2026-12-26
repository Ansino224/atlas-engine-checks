//! The engine calls of a Lua tick, made from the rows of the table every language shares
//! (`atlas_script::CALLS`): the arguments a script gives become the names and the values of the
//! row, [`Running`] answers, and the answer goes back as a Lua value.
//!
//! An argument of another kind, or a wrong count, fails the call with `ATL-LUA-0010`. The calls
//! that are older than the table keep how they took their arguments ([`Manner`]).

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::Arc;

use atlas_core::{AtlasError, Diagnostic};
use atlas_lang::{Type, Value as Given};
use atlas_script::errors::refused;
use atlas_script::{one_nan, script_category, Arg, Ask, Call, Does, Param, Permissions, Running};
use mlua::{FromLua, IntoLua, Lua, LuaString, MultiValue, Table, Value, Variadic};

use super::run::{expected, found, integral};
use crate::errors::BAD_VALUE;
use crate::sandbox::{raise, Budget};

/// How a call takes its arguments.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Manner {
    /// Every argument, each of its kind, and no other: what a new row gets.
    Exact,
    /// Each of its kind; what is too many is left out.
    Open,
    /// As Lua converts them (a number is a name, `"3"` is a number); what is too many is left
    /// out.
    Lua,
}

impl Manner {
    /// The manner of the calls `flat`, which scripts already count on.
    fn of(flat: &str) -> Self {
        let group = flat.split('_').next().unwrap_or(flat);
        match flat {
            "ui_shown" => Self::Open,
            // The logarithm, not a line of the log.
            "log" => Self::Exact,
            "slot_exists" | "load_slot" | "delete_slot" | "run_from_save" => Self::Lua,
            "pause_game" | "game_paused" | "quit_game" | "spawn" | "despawn" | "preload" | "dt" => {
                Self::Open
            }
            _ => match group {
                "action" | "ui" | "sound" | "save" => Self::Lua,
                "anim" | "pointer" | "value" | "setting" | "log" => Self::Open,
                _ => Self::Exact,
            },
        }
    }
}

/// The rows of `calls` by their flat name, those of one name by the count of their arguments.
fn forms(calls: &'static [Call]) -> BTreeMap<&'static str, Vec<&'static Call>> {
    let mut forms: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for call in calls {
        forms.entry(call.flat).or_default().push(call);
    }
    for rows in forms.values_mut() {
        rows.sort_by_key(|row| row.params.len());
    }
    forms
}

/// The arguments of one call, to check.
struct Args<'a> {
    lua: &'a Lua,
    file: &'a str,
    call: &'static Call,
    manner: Manner,
    values: &'a [Value],
    budget: &'a Budget,
}

/// What a script gives for the argument `arg`, for a refusal.
fn wanted(arg: &Arg) -> String {
    match arg.takes {
        Param::Name if arg.name == "layer" => "a layer name in a string".to_owned(),
        Param::Name if arg.name == "parameter" => "a parameter name".to_owned(),
        Param::Name if arg.name != "text" => "a name in a string".to_owned(),
        Param::Name | Param::Value(Type::Str) => "a text in a string".to_owned(),
        Param::Layers => "layer names in a string".to_owned(),
        Param::Value(Type::I32) => "an integer".to_owned(),
        Param::Value(ty) => expected(ty),
    }
}

/// The value of type `ty` that `value` is. An integer past the range of its type stays as it is,
/// so the call says which one it refuses.
fn given(value: &Value, ty: Type) -> Option<Given> {
    Some(match ty {
        Type::Bool => Given::Bool(value.as_boolean()?),
        Type::I32 => {
            let i = integral(value)?;
            i32::try_from(i).map_or(Given::I64(i), Given::I32)
        }
        Type::I64 => Given::I64(value.as_integer()?),
        Type::U32 => Given::U32(u32::try_from(integral(value)?).ok()?),
        Type::U64 => Given::U64(u64::try_from(integral(value)?).ok()?),
        Type::F32 => Given::F32(number(value)? as f32),
        Type::F64 => Given::F64(number(value)?),
        Type::Str => Given::Str(value.as_string()?.to_string_lossy().into()),
    })
}

/// A number, and nothing that would only convert to one.
fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(f) => Some(one_nan(*f)),
        Value::Integer(i) => Some(*i as f64),
        _ => None,
    }
}

/// Of the forms of a call that take `count` arguments, or the next longer count, the one for
/// what Lua gives: the integers of 64 bits, which are those of Lua, when every value is one, else
/// the last.
fn form_for(forms: &[&'static Call], count: usize, values: &[Value]) -> Option<&'static Call> {
    let enough = forms.iter().find(|call| call.params.len() >= count);
    let long = enough.or(forms.last())?.params.len();
    let mut forms = forms.iter().filter(|call| call.params.len() == long);
    let whole = |arg: &Arg| arg.takes == Param::Value(Type::I64);
    let integers = values.iter().all(Value::is_integer);
    let exact = |call: &&&Call| integers && call.params.iter().all(whole);
    let (mut same, last) = (forms.clone(), forms.next_back());
    same.find(exact).or(last).copied()
}

impl Args<'_> {
    fn value(&self, at: usize) -> &Value {
        self.values.get(at).unwrap_or(&Value::Nil)
    }

    /// The `ATL-LUA-0010` of the argument at `at`.
    fn refusal(&self, at: usize, want: String) -> mlua::Error {
        raise(AtlasError::coded(Diagnostic::new(
            &BAD_VALUE,
            &[
                ("script", self.file.to_owned()),
                (
                    "field",
                    format!("the argument {} of {}", at + 1, self.call.flat),
                ),
                ("found", found(self.value(at))),
                ("expected", want),
            ],
        )))
    }

    /// The argument at `at` as Lua converts it.
    fn converted<T: FromLua>(&self, at: usize) -> mlua::Result<T> {
        T::from_lua(self.value(at).clone(), self.lua).map_err(|error| mlua::Error::BadArgument {
            to: None,
            pos: at + 1,
            name: None,
            cause: Arc::new(error),
        })
    }

    /// The text at `at`, borrowed.
    fn text(&self, at: usize, arg: &Arg) -> mlua::Result<&LuaString> {
        let text = self.value(at).as_string();
        text.ok_or_else(|| self.refusal(at, wanted(arg)))
    }

    /// The names and the values of the row, but for the text of a log line.
    fn read(&self) -> mlua::Result<(Vec<String>, Vec<Given>)> {
        let params = self.call.params;
        if self.manner == Manner::Exact && self.values.len() != params.len() {
            let at = self.values.len().min(params.len());
            return Err(self.refusal(at, format!("{} arguments", params.len())));
        }
        let (mut names, mut values) = (Vec::new(), Vec::new());
        let line = matches!(self.call.does, Does::Line(_));
        for (at, arg) in params.iter().enumerate() {
            match arg.takes {
                Param::Value(Type::Str) if line => {}
                Param::Name | Param::Layers if self.manner == Manner::Lua => {
                    names.push(self.converted(at)?);
                }
                Param::Name | Param::Layers => {
                    names.push(self.text(at, arg)?.to_string_lossy());
                }
                Param::Value(ty) if self.manner == Manner::Lua => values.push(match ty {
                    Type::Bool => Given::Bool(self.converted(at)?),
                    Type::I32 => Given::I32(self.converted(at)?),
                    Type::I64 => Given::I64(self.converted(at)?),
                    Type::U32 => Given::U32(self.converted(at)?),
                    Type::U64 => Given::U64(self.converted(at)?),
                    Type::F32 => Given::F32(self.converted(at)?),
                    Type::F64 => Given::F64(one_nan(self.converted(at)?)),
                    Type::Str => Given::Str(self.converted::<String>(at)?.into()),
                }),
                Param::Value(ty) => {
                    let value = given(self.value(at), ty);
                    values.push(value.ok_or_else(|| self.refusal(at, wanted(arg)))?);
                }
            }
        }
        Ok((names, values))
    }

    /// Makes the call.
    fn make(&self, running: &RefCell<Running<'_>>) -> mlua::Result<MultiValue> {
        // The run copies the names and may keep them, outside the memory of the script.
        for text in self.values.iter().filter_map(Value::as_string) {
            self.budget.charge_bytes(text.as_bytes().len())?;
        }
        let (names, values) = self.read()?;
        if let (Does::Line(level), Some(last)) = (self.call.does, self.call.params.last()) {
            let text = self.text(self.call.params.len() - 1, last)?;
            let category = names.first().map(String::as_str);
            let category = script_category(self.call.flat, category).map_err(raise)?;
            // Borrowed: only a text that is not UTF-8 is copied, to mend it.
            match text.to_str() {
                Ok(text) => running.borrow().line(level, &category, &text),
                Err(_) => running
                    .borrow()
                    .line(level, &category, &text.to_string_lossy()),
            }
            return Ok(MultiValue::new());
        }
        let ask = Ask {
            call: self.call,
            names: &names,
            values: &values,
            world: None,
        };
        let answer = running.borrow_mut().answer(&ask).map_err(raise)?;
        let answer = match answer {
            None => return Ok(MultiValue::new()),
            Some(Given::Bool(b)) => Value::Boolean(b),
            Some(Given::I32(i)) => Value::Integer(i64::from(i)),
            Some(Given::I64(i)) => Value::Integer(i),
            Some(Given::U32(u)) => Value::Integer(i64::from(u)),
            Some(Given::U64(u)) => u.into_lua(self.lua)?,
            Some(Given::F32(f)) => Value::Number(f64::from(f)),
            Some(Given::F64(f)) => Value::Number(f),
            Some(Given::Str(s)) => Value::String(self.lua.create_string(s.as_str())?),
        };
        Ok(MultiValue::from_iter([answer]))
    }
}

/// Sets every call of `calls` in `host` for a tick; one that `allowed` lacks refuses itself.
pub(super) fn set_calls<'scope, 'env: 'scope>(
    scope: &'scope mlua::Scope<'scope, 'env>,
    host: &Table,
    file: &'env str,
    (calls, allowed): (&'static [Call], Permissions),
    running: &'env RefCell<Running<'env>>,
    budget: &'env Budget,
) -> mlua::Result<()> {
    for (flat, forms) in forms(calls) {
        let manner = Manner::of(flat);
        let make = scope.create_function(move |lua, values: Variadic<Value>| {
            // The last nil is no argument: `log_info("text", nil)` is the form of one.
            let count = values
                .iter()
                .rposition(|v| !v.is_nil())
                .map_or(0, |at| at + 1);
            let Some(call) = form_for(&forms, count, &values) else {
                return Ok(MultiValue::new());
            };
            if let Some((why, args)) = refused(allowed, file, call) {
                return Err(raise(AtlasError::coded(Diagnostic::new(why, &args))));
            }
            let args = Args {
                lua,
                file,
                call,
                manner,
                values: &values,
                budget,
            };
            args.make(running)
        })?;
        host.raw_set(flat, make)?;
    }
    Ok(())
}

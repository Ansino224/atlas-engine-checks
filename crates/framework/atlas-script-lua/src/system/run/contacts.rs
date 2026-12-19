//! The contact calls of a Lua tick (GS-3b), with the semantics of the `.as` ones
//! (`atlas_script_as::contact_answer`): they read the contacts of the entity the call runs for.
//! An index or an axis is an integer (a float with no fraction counts), out of range it fails
//! the call with `ATL-SCR-0014`; an argument of another kind, or a layer that is not a string,
//! fails it with `ATL-LUA-0010`.

use std::cell::Cell;

use atlas_core::{AtlasError, Diagnostic};
use atlas_ecs::Entity;
use atlas_script_as::{contact_answer, contact_other_on, ContactAnswer, Contacts, CONTACT_CALLS};
use mlua::{Table, Value, Variadic};

use super::{found, integral};
use crate::errors::BAD_VALUE;
use crate::sandbox::raise;

/// The `ATL-LUA-0010` of the argument `at` of `call`.
fn refusal(file: &str, call: &str, at: usize, value: &Value, want: &str) -> mlua::Error {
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

/// How many arguments each call of [`CONTACT_CALLS`] takes (the layer of `contact_other_on`
/// included).
const ARGUMENTS: [usize; 9] = [0, 1, 1, 1, 1, 2, 2, 2, 1]; // fixed: the order of CONTACT_CALLS

/// Sets the contact calls of a tick in `host`; `current` is the entity of the running call.
pub(super) fn contact_calls<'scope, 'env: 'scope>(
    scope: &'scope mlua::Scope<'scope, 'env>,
    host: &Table,
    file: &'env str,
    contacts: Option<&'env dyn Contacts>,
    current: &'env Cell<Option<Entity>>,
) -> mlua::Result<()> {
    for (name, count) in CONTACT_CALLS.into_iter().zip(ARGUMENTS) {
        let call = scope.create_function(move |_, args: Variadic<Value>| {
            if args.len() != count {
                let at = args.len().min(count);
                let want = format!("{count} arguments");
                return Err(refusal(
                    file,
                    name,
                    at + 1,
                    args.get(at).unwrap_or(&Value::Nil),
                    &want,
                ));
            }
            let int = |at: usize| {
                let value = args.get(at).unwrap_or(&Value::Nil);
                integral(value).ok_or_else(|| refusal(file, name, at + 1, value, "an integer"))
            };
            let entity = current.get();
            if name == CONTACT_CALLS[5] {
                let index = int(0)?;
                let Some(Value::String(layer)) = args.get(1) else {
                    let value = args.get(1).unwrap_or(&Value::Nil);
                    return Err(refusal(file, name, 2, value, "a layer name in a string"));
                };
                let on = contact_other_on(contacts, entity, index, &layer.to_string_lossy());
                return on.map(Value::Boolean).map_err(raise);
            }
            let index = if count > 0 { int(0)? } else { 0 };
            let axis = if count > 1 { int(1)? } else { 0 };
            Ok(
                match contact_answer(contacts, entity, name, index, axis).map_err(raise)? {
                    Some(ContactAnswer::Count(n)) => {
                        Value::Integer(i64::try_from(n).unwrap_or(i64::MAX))
                    }
                    Some(ContactAnswer::Id(id)) => Value::Integer(id),
                    Some(ContactAnswer::Bool(b)) => Value::Boolean(b),
                    Some(ContactAnswer::Number(x)) => Value::Number(x),
                    None => {
                        let what = format!("{name} is not a contact call");
                        return Err(raise(AtlasError::Internal(what)));
                    }
                },
            )
        })?;
        host.raw_set(name, call)?;
    }
    Ok(())
}

//! The spawn calls of a Lua tick (SPN-4), with the semantics of the `.as` ones
//! (`atlas_script_as::SpawnCalls`): `spawn(prefab, x, y, z)` answers the handle of the spawn at
//! once (`-1` when it is refused) and `despawn(id)` whether the request was taken; both wait
//! until the call ends well; `preload(prefab)` asks for its files at once and answers nothing.
//! A prefab that is not a string, a place that is not a number or an
//! id that is not an integer fails the call with `ATL-LUA-0010`.

use std::cell::RefCell;

use atlas_script_as::{SpawnCalls, Spawner, SPAWN_CALLS};
use mlua::{Table, Value};

use super::values::{name_of, refusal};

/// A place argument as a number.
fn number(file: &str, at: usize, value: &Value) -> mlua::Result<f64> {
    match value {
        Value::Number(f) => Ok(*f),
        Value::Integer(i) => Ok(*i as f64),
        other => Err(refusal(file, SPAWN_CALLS[0], at, other, "a number")),
    }
}

/// Sets the spawn calls of a tick in `host`; the requests of the running call wait in `calls`.
pub(super) fn spawn_calls<'scope, 'env: 'scope>(
    scope: &'scope mlua::Scope<'scope, 'env>,
    host: &Table,
    file: &'env str,
    spawns: Option<&'env dyn Spawner>,
    calls: &'env RefCell<SpawnCalls>,
) -> mlua::Result<()> {
    let [spawn, despawn, preload] = SPAWN_CALLS;
    let ask =
        scope.create_function(move |_, (prefab, x, y, z): (Value, Value, Value, Value)| {
            let prefab = name_of(file, spawn, &prefab)?;
            let at = [
                number(file, 2, &x)?,
                number(file, 3, &y)?,
                number(file, 4, &z)?,
            ];
            Ok(calls.borrow_mut().spawn(spawns, &prefab, at))
        })?;
    host.raw_set(spawn, ask)?;
    let remove = scope.create_function(move |_, id: Value| {
        let Value::Integer(id) = id else {
            return Err(refusal(file, despawn, 1, &id, "an entity id (an integer)"));
        };
        Ok(calls.borrow_mut().despawn(spawns, id))
    })?;
    host.raw_set(despawn, remove)?;
    let ask_files = scope.create_function(move |_, prefab: Value| {
        SpawnCalls::preload(spawns, &name_of(file, preload, &prefab)?);
        Ok(())
    })?;
    host.raw_set(preload, ask_files)
}

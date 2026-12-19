//! The body calls of a Lua tick (L-runtime-42, PH-15), with the semantics of the `.as` ones
//! (`atlas_script_as::PhysicsCalls` answers both): the teleports, which say whether they were
//! taken, and the pushes, velocities, casts and hits of `PHYSICS_CALLS`. An argument of another
//! kind, or a wrong count, fails the call with `ATL-LUA-0010`.

use std::cell::{Cell, RefCell};

use atlas_core::{AtlasError, Diagnostic};
use atlas_ecs::Entity;
use atlas_script_as::{
    Bodies, BodyIs, PhysicsAnswer, PhysicsArgs, PhysicsCalls, PhysicsContext, BODY_CALLS,
    PHYSICS_CALLS,
};
use mlua::{Table, Value, Variadic};

use super::{found, integral};
use crate::errors::BAD_VALUE;
use crate::sandbox::raise;

/// The bodies of the run and the call that is running.
#[derive(Clone, Copy)]
pub(super) struct Running<'env> {
    pub(super) bodies: Option<&'env dyn Bodies>,
    pub(super) entity: &'env Cell<Option<Entity>>,
    pub(super) coming: &'env Cell<BodyIs>,
    pub(super) paused: bool,
}

impl<'env> Running<'env> {
    fn context(self) -> PhysicsContext<'env> {
        PhysicsContext {
            bodies: self.bodies,
            entity: self.entity.get(),
            coming: self.coming.get(),
            paused: self.paused,
        }
    }
}

/// The arguments of one call, to check.
struct Args<'a> {
    file: &'a str,
    call: &'a str,
    values: &'a [Value],
}

impl Args<'_> {
    fn refusal(&self, at: usize, want: &str) -> mlua::Error {
        raise(AtlasError::coded(Diagnostic::new(
            &BAD_VALUE,
            &[
                ("script", self.file.to_owned()),
                ("field", format!("the argument {} of {}", at + 1, self.call)),
                ("found", found(self.values.get(at).unwrap_or(&Value::Nil))),
                ("expected", want.to_owned()),
            ],
        )))
    }

    /// Refuses the first argument too many, or the first one missing (nil).
    fn count(&self, count: usize, want: &str) -> mlua::Result<()> {
        if self.values.len() == count {
            return Ok(());
        }
        Err(self.refusal(self.values.len().min(count), want))
    }

    /// The first `count` arguments as numbers.
    fn numbers(&self, count: usize) -> mlua::Result<Vec<f64>> {
        let values = self.values.iter().take(count).enumerate();
        values
            .map(|(at, value)| match value {
                Value::Number(f) => Ok(*f),
                Value::Integer(i) => Ok(*i as f64),
                _ => Err(self.refusal(at, &format!("a number, {count} in all"))),
            })
            .collect()
    }
}

/// Sets the body calls of a tick in `host`; a request waits in `calls` until the call ends well.
pub(super) fn body_calls<'scope, 'env: 'scope>(
    scope: &'scope mlua::Scope<'scope, 'env>,
    host: &Table,
    file: &'env str,
    running: Running<'env>,
    calls: &'env RefCell<PhysicsCalls>,
) -> mlua::Result<()> {
    for (call, count) in BODY_CALLS.into_iter().zip([3, 7]) {
        let taken = scope.create_function(move |_, values: Variadic<Value>| {
            let args = Args {
                file,
                call,
                values: &values,
            };
            args.count(count, &format!("a number, {count} in all"))?;
            let numbers = args.numbers(count)?;
            Ok(calls.borrow_mut().teleport(running.context(), &numbers))
        })?;
        host.raw_set(call, taken)?;
    }
    for (name, call) in PHYSICS_CALLS {
        let numbers = call.numbers();
        let count = numbers + usize::from(call.takes_layers());
        let answer = scope.create_function(move |_, values: Variadic<Value>| {
            let args = Args {
                file,
                call: name,
                values: &values,
            };
            args.count(count, &format!("{count} arguments"))?;
            let given: Vec<f64>;
            let layers: String;
            let given = if call.takes_axis() {
                let axis = values.first().and_then(integral);
                PhysicsArgs::Axis(axis.ok_or_else(|| args.refusal(0, "an integer"))?)
            } else if numbers == 0 {
                PhysicsArgs::Axis(0)
            } else {
                given = args.numbers(numbers)?;
                layers = match values.get(numbers) {
                    Some(Value::String(s)) => s.to_string_lossy(),
                    None => String::new(),
                    Some(_) => return Err(args.refusal(numbers, "layer names in a string")),
                };
                PhysicsArgs::Numbers(&given, &layers)
            };
            let answer = calls.borrow_mut().answer(running.context(), call, given);
            Ok(match answer.map_err(raise)? {
                PhysicsAnswer::Nothing => Value::Nil,
                PhysicsAnswer::Hit(hit) => Value::Boolean(hit),
                PhysicsAnswer::Id(id) => Value::Integer(id),
                PhysicsAnswer::Number(n) => Value::Number(n),
            })
        })?;
        host.raw_set(name, answer)?;
    }
    Ok(())
}

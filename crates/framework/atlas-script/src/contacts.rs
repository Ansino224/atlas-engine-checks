//! The contact calls of a script (GS-3b, [game script calls](../../../docs/design/foundations/game-script-calls.md)
//! section 4.3), the same for the `.as` and Lua scripts. They read the contacts of the entity the
//! call runs for, as the newest physics step left them:
//!
//! - `contact_count()`;
//! - `contact_began(i)`, `contact_ended(i)` (neither: the pair stays), `contact_sensor(i)`;
//! - `contact_other(i)`: the other entity's id, [`entity_id`];
//! - `contact_other_on(i, "layer")`: whether the other entity is on that collision layer (a
//!   name of the project's `collision.layer_names` or a number from 0 to 31, in quotes);
//! - `contact_point(i, axis)`, `contact_normal(i, axis)` with `axis` 0, 1 or 2 for x, y, z (the
//!   normal points from the other entity towards this one), `contact_impulse(i)` (N s).
//!
//! An index outside `0..contact_count()` or an axis outside 0 to 2 fails the call with
//! `ATL-SCR-0014` ([`out_of_range`]). A run without contacts counts none.

use atlas_core::{AtlasError, Diagnostic, Result};
use atlas_ecs::Entity;
use atlas_lang::Value;
use atlas_vm::errors::ARGUMENT_RANGE;

use crate::calls::Answer;
use crate::run::{Ask, Running};

/// One contact of an entity, from its side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contact {
    /// The other entity of the pair.
    pub other: Entity,
    /// The pair began touching or overlapping in the step.
    pub began: bool,
    /// The pair stopped in the step (its point, normal and impulse are zero).
    pub ended: bool,
    /// The pair only senses (a sensor overlap: zero point, normal and impulse).
    pub sensor: bool,
    /// The world point of the contact.
    pub point: [f64; 3],
    /// The unit normal from the other entity towards this one.
    pub normal: [f64; 3],
    /// The sum of the normal impulses of the pair in the step (N s).
    pub impulse: f64,
}

/// The contacts of a run, as scripts read them.
pub trait Contacts {
    /// How many contacts `entity` has after the newest step.
    fn count(&self, entity: Entity) -> usize;
    /// The contact at `index` of `entity`'s list; `None` past its end.
    fn contact(&self, entity: Entity, index: usize) -> Option<Contact>;
    /// Whether `other` is on the collision layer `layer` (a name or a number from 0 to 31;
    /// `false` for an unknown one).
    fn on_layer(&self, other: Entity, layer: &str) -> bool;
}

/// The id a script sees for `entity`: its generation times 2^32 plus its index (a Lua integer
/// holds it; equal ids are the same entity in that tick).
#[must_use]
pub fn entity_id(entity: Entity) -> i64 {
    (i64::from(entity.generation()) << 32) | i64::from(entity.index())
}

/// The `ATL-SCR-0014` of `call` given `value` for its `what`, which takes `range`.
#[must_use]
pub fn out_of_range(call: &str, what: &str, value: i64, range: &str) -> AtlasError {
    AtlasError::coded(Diagnostic::new(
        &ARGUMENT_RANGE,
        &[
            ("call", call.to_owned()),
            ("what", what.to_owned()),
            ("value", value.to_string()),
            ("range", range.to_owned()),
        ],
    ))
}

/// The contact at `index` of `entity` in `contacts` for `call`.
///
/// # Errors
/// `ATL-SCR-0014` when `index` is not one of the entity's contacts (a run without contacts, or
/// a call outside an entity, has none).
fn contact_at(
    contacts: Option<&dyn Contacts>,
    entity: Option<Entity>,
    call: &str,
    index: i64,
) -> Result<Contact> {
    let found = match (contacts, entity, usize::try_from(index)) {
        (Some(contacts), Some(entity), Ok(at)) => contacts.contact(entity, at),
        _ => None,
    };
    found.ok_or_else(|| {
        let count = match (contacts, entity) {
            (Some(contacts), Some(entity)) => contacts.count(entity),
            _ => 0,
        };
        let range = match count {
            0 => "none: the entity has no contact".to_owned(),
            n => format!("0 to {}", n - 1),
        };
        out_of_range(call, "the contact index", index, &range)
    })
}

/// The `axis` component (0, 1 or 2) of `v` for `call`.
///
/// # Errors
/// `ATL-SCR-0014` for another axis.
pub fn axis_of(v: [f64; 3], call: &str, axis: i64) -> Result<f64> {
    usize::try_from(axis)
        .ok()
        .and_then(|at| v.get(at).copied())
        .ok_or_else(|| out_of_range(call, "the axis", axis, "0 to 2"))
}

/// The contact the index of the call names.
pub(crate) fn contact(run: &Running<'_>, ask: &Ask<'_>) -> Result<Contact> {
    contact_at(run.sinks.contacts, run.entity, ask.call.flat, ask.int(0)?)
}

/// `contact_count`.
#[expect(
    clippy::unnecessary_wraps,
    reason = "a row of the table answers like every other"
)]
pub(crate) fn count(run: &mut Running<'_>, _: &Ask<'_>) -> Answer {
    let count = match (run.sinks.contacts, run.entity) {
        (Some(contacts), Some(entity)) => contacts.count(entity),
        _ => 0,
    };
    Ok(Some(Value::I32(i32::try_from(count).unwrap_or(i32::MAX))))
}

/// `contact_other_on`.
pub(crate) fn other_on(run: &mut Running<'_>, ask: &Ask<'_>) -> Answer {
    let (contact, layer) = (contact(run, ask)?, ask.name(0)?);
    let on = run
        .sinks
        .contacts
        .is_some_and(|c| c.on_layer(contact.other, layer));
    Ok(Some(Value::Bool(on)))
}

/// The part of a vector of the contact along the axis the call names.
pub(crate) fn part(run: &Running<'_>, ask: &Ask<'_>, of: fn(&Contact) -> [f64; 3]) -> Answer {
    let vector = of(&contact(run, ask)?);
    axis_of(vector, ask.call.flat, ask.int(1)?).map(|n| Some(Value::F64(n)))
}

#[cfg(test)]
mod tests {
    use super::{axis_of, out_of_range};

    #[test]
    fn an_axis_is_0_1_or_2() {
        let v = [1.0, 2.0, 3.0];
        assert_eq!(axis_of(v, "contact_point", 0).ok(), Some(1.0));
        assert_eq!(axis_of(v, "contact_point", 2).ok(), Some(3.0));
        for bad in [-1, 3, i64::MIN, i64::MAX] {
            let error = axis_of(v, "contact_point", bad).unwrap_err();
            assert_eq!(error.code().to_string(), "ATL-SCR-0014", "{bad}");
        }
    }

    #[test]
    fn the_range_error_names_the_call_the_value_and_the_range() {
        let text = out_of_range("contact_impulse", "the contact index", 4, "0 to 1").to_string();
        for part in ["contact_impulse", "the contact index", "4", "0 to 1"] {
            assert!(text.contains(part), "{text}");
        }
    }
}

//! The random numbers of a script (ATS-22, [grammar](../../../../docs/design/foundations/atlasscript-grammar.md)
//! section 10, rule 9). A number depends on the seed of the run, the step, the script, the entity
//! and how many numbers the call drew before, and on nothing else: not on which entity ran first,
//! nor on the threads. So a replay draws the same ones, and nothing of them is saved.
//!
//! - `random_real()` is a number from 0 up to 1, without 1.
//! - `random_in_circle(radius)` draws a place on the ground around the origin, every part of the
//!   circle as likely, which `random_point(axis)` reads (0, 1, 2 for x, y, z).

use atlas_core::Result;
use atlas_ecs::Entity;
use atlas_lang::Value;
use atlas_math::{det, CounterRng};

use crate::calls::Answer;
use crate::contacts::{axis_of, entity_id};
use crate::entity_calls::RunCalls;
use crate::physics_calls::{bad_number, in_range, one_zero};
use crate::run::{Ask, Running};

/// The stream of a script that runs for no entity.
const NO_ENTITY: u64 = u64::MAX; // fixed: no entity has this identifier

/// What one call of a script drew.
#[derive(Debug, Default)]
pub(crate) struct Draws {
    count: u64,
    /// The last place of `random_in_circle`.
    place: Option<[f64; 3]>,
}

/// The number at `index` of those a call for `entity` draws in the step whose key is `key`.
fn number(key: u64, entity: Option<Entity>, index: u64) -> f64 {
    let stream = entity.map_or(NO_ENTITY, |entity| entity_id(entity).cast_unsigned());
    CounterRng::new(key).f64(stream, index)
}

/// The next number of the call.
fn next(run: &mut Running<'_>) -> f64 {
    let key = run.calls().map_or(0, RunCalls::random_key);
    let index = run.draws.count;
    run.draws.count += 1;
    number(key, run.entity, index)
}

/// `random_real`.
#[expect(
    clippy::unnecessary_wraps,
    reason = "a row of the table answers like every other"
)]
pub(crate) fn real(run: &mut Running<'_>, _: &Ask<'_>) -> Answer {
    Ok(Some(Value::F64(next(run))))
}

/// `random_in_circle`.
pub(crate) fn in_circle(run: &mut Running<'_>, ask: &Ask<'_>) -> Answer {
    let radius = ask.number(0)?;
    in_range(ask.call, &[radius], 0)?;
    if radius < 0.0 {
        return Err(bad_number(ask.call, "the radius", radius, "0 or more"));
    }
    // The root makes a ring as likely as its area.
    let far = radius * next(run).sqrt();
    let angle = std::f64::consts::TAU * next(run);
    run.draws.place = Some([far * det::cos(angle), 0.0, far * det::sin(angle)]);
    Ok(None)
}

/// `random_point`.
pub(crate) fn point(run: &mut Running<'_>, ask: &Ask<'_>) -> Answer {
    let place = drawn(run, ask)?;
    let part = axis_of(place, ask.call.flat, ask.int(0)?)?;
    Ok(Some(Value::F64(one_zero(part))))
}

fn drawn(run: &Running<'_>, ask: &Ask<'_>) -> Result<[f64; 3]> {
    run.draws.place.ok_or_else(|| {
        let what = "the count of places drawn since the script's tick began";
        bad_number(ask.call, what, 0.0, "one or more, by random_in_circle")
    })
}

#[cfg(test)]
mod tests {
    use atlas_ecs::World;

    use super::number;

    #[test]
    fn a_number_is_of_its_key_its_entity_and_its_place() {
        let mut world = World::new();
        let [a, b] = [0, 1].map(|_| world.spawn((0_u8,)).unwrap());
        let mut drawn: Vec<u64> = Vec::new();
        for key in [0, 1, u64::MAX] {
            for entity in [None, Some(a), Some(b)] {
                for index in 0..3 {
                    let n = number(key, entity, index);
                    assert!((0.0..1.0).contains(&n), "{n}");
                    assert_eq!(n.to_bits(), number(key, entity, index).to_bits());
                    drawn.push(n.to_bits());
                }
            }
        }
        drawn.sort_unstable();
        drawn.dedup();
        assert_eq!(drawn.len(), 27, "no two are the same");
    }
}

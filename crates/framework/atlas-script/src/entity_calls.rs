//! The calls about the entity itself and about the run that a first game needs (ATS-22), the same
//! for every script language:
//!
//! - `entity_play("clip")` plays a clip of the entity's `Animator` from its start;
//!   `entity_rotate_y(angle)` turns the entity about the vertical of its parent, to the left for a
//!   positive angle; `entity_face(x, y, z, turn)` turns it about the same axis until its front (-z)
//!   points along a direction of the world, by `turn` at most.
//! - `action_vector("move", axis)` is a vector of the input map: 0 is to the right, 1 forward.
//! - `restart_game()` starts the game again after the tick.
//!
//! Angles are radians. A request waits until the call of the script ends well, and reaches the
//! entity after the fields the call wrote, in the order it was made.

use atlas_core::{err, AtlasError, Result};
use atlas_ecs::{Entity, World};
use atlas_lang::Value;

use crate::calls::Answer;
use crate::contacts::out_of_range;
use crate::errors::ENTITY_REFUSED;
use crate::physics_calls::{bad_number, in_range};
use crate::run::{Ask, Running};

/// A request of a script call about its entity.
#[derive(Clone, Debug, PartialEq)]
pub enum EntityCall {
    /// `entity_play`: the clip, by name.
    Play(String),
    /// `entity_rotate_y`: the angle.
    RotateY(f64),
    /// `entity_face`: a direction of the world and the most it turns, not negative.
    Face([f64; 3], f64),
}

impl EntityCall {
    /// The flat name of the call that asks for it.
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Self::Play(_) => "entity_play",
            Self::RotateY(_) => "entity_rotate_y",
            Self::Face(..) => "entity_face",
        }
    }

    /// The refusal of this request, for `reason` (`ATL-SCR-0080`).
    #[must_use]
    pub fn refused(&self, reason: &str) -> AtlasError {
        refused(self.name(), reason)
    }
}

fn refused(call: &str, reason: &str) -> AtlasError {
    err!(ENTITY_REFUSED, call = call, reason = reason)
}

/// What a run answers and does for its scripts beyond its pause: what
/// [`GamePause::calls`](crate::GamePause::calls) gives.
pub trait RunCalls {
    /// The vector called `name` of the input map in the tick, right and forward; zero for a name
    /// it does not have.
    fn vector(&self, name: &str) -> [f64; 2];
    /// What the random numbers of this script in this step start from.
    fn random_key(&self) -> u64;
    /// Whether the run can start the game again.
    fn can_restart(&self) -> bool;
    /// A call that ended well asked to start the game again after this tick.
    fn restart(&self);
    /// Carries out `call` for `entity` in `world`.
    ///
    /// # Errors
    /// The entity cannot follow it ([`EntityCall::refused`]).
    fn carry_out(&self, world: &mut World, entity: Entity, call: &EntityCall) -> Result<()>;
}

/// A request about the entity, which there must be.
fn ask_for(run: &mut Running<'_>, ask: &Ask<'_>, call: EntityCall) -> Answer {
    if run.entity.is_none() {
        let reason = "the tick declares no component, so it runs for no entity";
        return Err(refused(ask.call.flat, reason));
    }
    run.about.push(call);
    Ok(None)
}

/// `entity_play`.
pub(crate) fn play(run: &mut Running<'_>, ask: &Ask<'_>) -> Answer {
    let clip = ask.name(0)?.to_owned();
    ask_for(run, ask, EntityCall::Play(clip))
}

/// `entity_rotate_y`.
pub(crate) fn rotate_y(run: &mut Running<'_>, ask: &Ask<'_>) -> Answer {
    in_range(ask.call, &ask.numbers()?, 0)?;
    ask_for(run, ask, EntityCall::RotateY(ask.number(0)?))
}

/// `entity_face`.
pub(crate) fn face(run: &mut Running<'_>, ask: &Ask<'_>) -> Answer {
    in_range(ask.call, &ask.numbers()?, 0)?;
    let turn = ask.number(3)?;
    if turn < 0.0 {
        return Err(bad_number(ask.call, "the turn", turn, "0 or more"));
    }
    ask_for(run, ask, EntityCall::Face(ask.point(0)?, turn))
}

/// `action_vector`.
pub(crate) fn vector(run: &mut Running<'_>, ask: &Ask<'_>) -> Answer {
    let name = ask.name(0)?;
    let vector = run.calls().map_or([0.0; 2], |calls| calls.vector(name));
    let axis = ask.int(0)?;
    let part = usize::try_from(axis).ok().and_then(|axis| vector.get(axis));
    let part = part.ok_or_else(|| out_of_range(ask.call.flat, "an axis", axis, "0 or 1"))?;
    Ok(Some(Value::F64(*part)))
}

/// `restart_game`: whether the run can.
#[expect(
    clippy::unnecessary_wraps,
    reason = "a row of the table answers like every other"
)]
pub(crate) fn restart(run: &mut Running<'_>, _: &Ask<'_>) -> Answer {
    let can = run.calls().is_some_and(RunCalls::can_restart);
    run.wishes.restart = can;
    Ok(Some(Value::Bool(can)))
}

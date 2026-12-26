//! What the scripts ask of the bodies between two steps: the requests wait in one queue and are
//! carried out in the order they were asked for, before the next step of the same tick (feature
//! `physics`; L-runtime-42, PH-15).

use atlas_core::Result;
use atlas_ecs::World;
use atlas_input::TickInput;
use atlas_math::{Quat, Real, Vec3};
use atlas_physics::TeleportVelocity;
use atlas_scene::{CharacterController, LocalTransform};

use crate::physics_world::{non_finite_state, Physics};

/// What a script asked of a body since the last step, applied before the next one in the order
/// it was asked for.
#[cfg_attr(
    not(any(feature = "scripts", feature = "lua")),
    expect(dead_code, reason = "only the scripts queue requests")
)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Queued {
    /// To this place, its velocities cleared; without a rotation the entity keeps its own.
    Teleport(Vec3, Option<Quat>),
    /// This linear velocity, the spin kept.
    Velocity(Vec3),
    /// This angular velocity, the linear one kept.
    AngularVelocity(Vec3),
    /// An impulse at the centre of mass.
    Impulse(Vec3),
    /// A force at the centre of mass during the next step.
    Force(Vec3),
}

/// What the scripts asked of a character for its next step; the last of each counts.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Wish {
    /// Where it walks, in place of the input map.
    pub(crate) walk: Option<Walk>,
    /// How high it jumps, in metres.
    pub(crate) jump: Option<Real>,
}

/// A walk in metres per second.
#[cfg_attr(
    not(any(feature = "scripts", feature = "lua")),
    expect(dead_code, reason = "only the scripts ask a character to walk")
)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Walk {
    /// To its right and to its front.
    Own(Real, Real),
    /// Along the axes of the world.
    World(Vec3),
}

impl Walk {
    /// The velocity of a character that stands at `rotation`.
    pub(crate) fn velocity(self, rotation: Quat) -> Vec3 {
        match self {
            Self::Own(right, forward) => {
                rotation * Vec3::X * right + rotation * Vec3::NEG_Z * forward
            }
            Self::World(velocity) => velocity,
        }
    }
}

/// What the input map asks of every character in a tick.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct CharacterInput {
    walk: [f64; 2],
    jump: bool,
    drop: bool,
}

impl CharacterInput {
    pub(crate) fn of(input: &TickInput) -> Self {
        Self {
            walk: input.vector("move"),
            jump: input.pressed("jump"),
            drop: input.down("drop"),
        }
    }
}

impl Wish {
    /// The velocity, the jump speed and the drop of a `character` that stands at `rotation`: of
    /// the script where it asked, else of the `input`. A script that walks a character takes the
    /// place of the whole input map.
    pub(crate) fn over(
        self,
        input: CharacterInput,
        character: &CharacterController,
        rotation: Quat,
    ) -> (Vec3, Real, bool) {
        let input = if self.walk.is_none() {
            input
        } else {
            CharacterInput::default()
        };
        let [right, forward] = input.walk.map(|part| part as Real);
        let velocity = self.walk.map_or_else(
            || Walk::Own(right, forward).velocity(rotation) * character.speed,
            |walk| walk.velocity(rotation),
        );
        // The speed that rises as high as the script asked against the gravity.
        let up = |height: Real| (2.0 * character.gravity * height).max(0.0).sqrt();
        let jump = self.jump.map_or(
            if input.jump {
                character.jump_speed
            } else {
                0.0
            },
            up,
        );
        (velocity, jump, input.drop)
    }
}

impl Physics {
    /// What the scripts ask of the character of `entity` for its next step.
    #[cfg(any(feature = "scripts", feature = "lua"))]
    pub(crate) fn wish(&mut self, entity: atlas_ecs::Entity) -> &mut Wish {
        self.wishes.entry(entity).or_default()
    }

    /// Queues a request for the body of `entity` for the next step (the scripts' body calls,
    /// L-runtime-42 and PH-15).
    #[cfg(any(feature = "scripts", feature = "lua"))]
    pub(crate) fn queue(&mut self, entity: atlas_ecs::Entity, request: Queued) {
        self.queued.push((entity, request));
    }

    /// Carries out the queued requests in the order they were asked for: a teleport with
    /// [`teleport`](Self::teleport) and its velocity cleared, a push on the body. One whose
    /// entity has no body (it lost it since, or was refused one) is dropped, and so is a push
    /// of a body whose state is no longer finite, which the step takes out of the world and
    /// names. The step calls it after the sync, before it moves.
    ///
    /// # Errors
    /// The backend's errors for a bad value (the requests are checked when they are asked for).
    pub(crate) fn apply_queued(&mut self, world: &mut World) -> Result<()> {
        for (entity, request) in std::mem::take(&mut self.queued) {
            let Some(body) = self.body_of(entity) else {
                continue;
            };
            if let Queued::Teleport(position, rotation) = request {
                let rotation = rotation
                    .or_else(|| world.get::<LocalTransform>(entity).map(|l| l.0.rotation))
                    .unwrap_or(Quat::IDENTITY);
                self.teleport(world, entity, position, rotation, TeleportVelocity::Clear)?;
                continue;
            }
            let state = self.backend().body(body)?;
            if non_finite_state(&state).is_some() {
                continue;
            }
            match request {
                Queued::Velocity(linear) => {
                    self.backend_mut()
                        .set_velocity(body, linear, state.angular_velocity)?;
                }
                Queued::AngularVelocity(angular) => {
                    self.backend_mut()
                        .set_velocity(body, state.linear_velocity, angular)?;
                }
                Queued::Impulse(impulse) => self.backend_mut().apply_impulse(body, impulse)?,
                Queued::Force(force) => self.backend_mut().apply_force(body, force)?,
                Queued::Teleport(..) => {}
            }
        }
        Ok(())
    }
}

//! What the scripts ask of the bodies between two steps: the requests wait in one queue and are
//! carried out in the order they were asked for, before the next step of the same tick (feature
//! `physics`; L-runtime-42, PH-15).

use atlas_core::Result;
use atlas_ecs::World;
use atlas_math::{Quat, Vec3};
use atlas_physics::TeleportVelocity;
use atlas_scene::LocalTransform;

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

impl Physics {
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

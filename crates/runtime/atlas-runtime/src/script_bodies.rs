//! The physics bodies of a run as its `.as` and Lua scripts move and query them (features
//! `physics` and `scripts` or `lua`): the requests of the calls that ended well (teleports,
//! L-runtime-42; pushes, PH-15) are queued on the run's [`Physics`] when the script's system
//! ends, in call order, for the step of the same tick; the velocities and the casts answer from
//! the world the newest step left.

use std::cell::RefCell;

use atlas_core::{Resources, Result};
use atlas_ecs::{Entity, World};
use atlas_math::{Quat, Real, Vec3};
use atlas_physics::{BodyKind, CharacterState, QueryFilter, Shape};
use atlas_scene::{CharacterController, RigidBody};
use atlas_script::{BodyCall, BodyIs, BodyMotion, Cast, CastShape, Hit};

use crate::physics::{asks_for_body, layer_mask, Physics};
use crate::physics_desc::enabled;
use crate::physics_requests::{Queued, Walk};
use crate::script_contacts::widen;

/// The body requests of one script system's run.
pub(crate) struct ScriptBodies<'a> {
    physics: Option<&'a Physics>,
    calls: RefCell<Vec<(Entity, BodyCall)>>,
}

impl<'a> ScriptBodies<'a> {
    /// The bodies of `physics` (`None`: the run has no physics, every request is refused).
    pub(crate) fn new(physics: Option<&'a Physics>) -> Self {
        Self {
            physics,
            calls: RefCell::new(Vec::new()),
        }
    }

    /// The requests, in arrival order, to hand to [`queue`] once the script ran.
    pub(crate) fn into_calls(self) -> Vec<(Entity, BodyCall)> {
        self.calls.into_inner()
    }
}

/// A vector of a script in the engine's numbers.
fn real([x, y, z]: [f64; 3]) -> Vec3 {
    Vec3::new(x as Real, y as Real, z as Real)
}

/// A vector of the engine as a script reads it.
fn script(v: Vec3) -> [f64; 3] {
    v.to_array().map(widen)
}

impl atlas_script::Bodies for ScriptBodies<'_> {
    fn kind(&self, entity: Entity) -> BodyIs {
        let Some(physics) = self.physics else {
            return BodyIs::None;
        };
        let body = physics.body_of(entity);
        let Some(Ok(state)) = body.map(|body| physics.backend().body(body)) else {
            return BodyIs::None;
        };
        match state.kind {
            _ if physics.character(entity).is_some() => BodyIs::Character,
            BodyKind::Static => BodyIs::Static,
            BodyKind::Kinematic => BodyIs::Kinematic,
            BodyKind::Dynamic => BodyIs::Dynamic,
        }
    }

    fn has(&self, entity: Entity) -> bool {
        self.physics.is_some_and(|p| p.body_of(entity).is_some())
    }

    fn coming(&self, world: &World, entity: Entity) -> BodyIs {
        let known = self.physics.is_none_or(|p| p.knows(entity));
        if known || !asks_for_body(world, entity) {
            return BodyIs::None;
        }
        if enabled::<CharacterController>(world, entity) {
            return BodyIs::Character;
        }
        match world.get::<RigidBody>(entity).map(|b| b.kind.as_str()) {
            Some("dynamic") => BodyIs::Dynamic,
            Some("kinematic") => BodyIs::Kinematic,
            Some("static") => BodyIs::Static,
            _ => BodyIs::None,
        }
    }

    fn motion(&self, entity: Entity) -> BodyMotion {
        self.physics
            .and_then(|p| p.backend().body(p.body_of(entity)?).ok())
            .map_or_else(BodyMotion::default, |state| BodyMotion {
                linear: script(state.linear_velocity),
                angular: script(state.angular_velocity),
            })
    }

    fn grounded(&self, entity: Entity) -> bool {
        let character = self.physics.and_then(|p| p.character(entity));
        character.is_some_and(CharacterState::grounded)
    }

    fn cast(&self, own: Option<Entity>, cast: &Cast<'_>) -> Result<Option<Hit>> {
        let Some(physics) = self.physics else {
            return Ok(None);
        };
        let filter = QueryFilter {
            exclude: own.and_then(|entity| physics.body_of(entity)),
            mask: layer_mask(cast.layers, physics.layer_names(), u32::MAX)?,
            ..QueryFilter::default()
        };
        let backend = physics.backend();
        let (origin, direction) = (real(cast.origin), real(cast.direction));
        let distance = cast.distance as Real;
        let shape = match cast.shape {
            CastShape::Ray => None,
            CastShape::Sphere(radius) => Some(Shape::Sphere {
                radius: radius as Real,
            }),
            CastShape::Box(half) => Some(Shape::Box {
                half_extents: real(half),
            }),
            CastShape::Capsule(half_height, radius) => Some(Shape::Capsule {
                half_height: half_height as Real,
                radius: radius as Real,
            }),
        };
        let found = match shape {
            None => backend
                .cast_ray(origin, direction, distance, filter)?
                .map(|hit| (hit.body, hit.distance, hit.point, hit.normal)),
            Some(shape) => backend
                .cast_shape(&shape, origin, Quat::IDENTITY, direction, distance, filter)?
                .map(|hit| (hit.body, hit.distance, hit.point, hit.normal)),
        };
        Ok(found.and_then(|(body, distance, point, normal)| {
            Some(Hit {
                entity: physics.entity_of(body)?,
                distance: widen(distance),
                point: script(point),
                normal: script(normal),
            })
        }))
    }

    fn send(&self, entity: Entity, calls: Vec<BodyCall>) {
        self.calls
            .borrow_mut()
            .extend(calls.into_iter().map(|call| (entity, call)));
    }
}

/// Queues `calls` on the run's [`Physics`], in order (a run without physics has none).
pub(crate) fn queue(resources: &mut Resources, calls: Vec<(Entity, BodyCall)>) {
    let Some(physics) = resources.get_mut::<Physics>() else {
        return;
    };
    for (entity, call) in calls {
        let request = match call {
            BodyCall::Teleport(to) => {
                let turn = |[x, y, z, w]: [f64; 4]| {
                    Quat::from_xyzw(x as Real, y as Real, z as Real, w as Real)
                };
                Queued::Teleport(real(to.position), to.rotation.map(turn))
            }
            BodyCall::Velocity(v) => Queued::Velocity(real(v)),
            BodyCall::AngularVelocity(v) => Queued::AngularVelocity(real(v)),
            BodyCall::Impulse(v) => Queued::Impulse(real(v)),
            BodyCall::Force(v) => Queued::Force(real(v)),
            BodyCall::Stride([right, forward]) => {
                let walk = Walk::Own(right as Real, forward as Real);
                physics.wish(entity).walk = Some(walk);
                continue;
            }
            BodyCall::Walk(v) => {
                physics.wish(entity).walk = Some(Walk::World(real(v)));
                continue;
            }
            BodyCall::Jump(height) => {
                physics.wish(entity).jump = Some(height as Real);
                continue;
            }
        };
        physics.queue(entity, request);
    }
}

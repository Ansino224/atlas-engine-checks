//! The character controller (P3): a capsule moved through the casts of [`PhysicsBackend`]
//! only, so it behaves the same on every backend (quality plan decision 5; Jolt's
//! `CharacterVirtual` is the model, read in source).
//!
//! One [`CharacterController::step`] does, in order:
//! 1. **moving ground**: when the character stood on a body, it moves with that body's change
//!    of pose since the last step (a platform carries it);
//!    **Depenetration** (EP-4) follows: when the capsule, grown by a quarter of the skin,
//!    overlaps a body (it was spawned or teleported there, or a body moved onto it), it is
//!    moved out along the shortest way (the normal of a sweep that starts inside the body,
//!    which the trait's casts give), as far as an overlap search finds plus the rest of the
//!    skin, one body per pass, at most `depenetration_speed * dt` per step so it never jumps; a
//!    character on the ground is never moved down. While still inside after that, the step
//!    only walks: it keeps its ground and vertical speed and does not jump;
//! 2. **jump and gravity**: on the ground a jump sets the speed along `up`, in the air gravity
//!    pulls along `-up`, `fall_multiplier` times harder once the character no longer rises;
//! 3. **walk**: the wanted velocity, flattened onto the plane across `up`, is swept with
//!    collide-and-slide; a walkable surface turns the motion along it (up a ramp), a wall or a
//!    slope steeper than `max_slope` only takes the part along it, on the ground and in the air
//!    (a walk never climbs a steep slope); when a wall blocks a walk on the ground, a **step**
//!    is tried (up by `max_step`, across, down) and kept when it gets further and lands on
//!    walkable ground, or on an edge at most `max_step` above the capsule's lowest point with a
//!    walkable tread just past it (a ray, so a tread narrower than the capsule is climbed);
//! 4. **vertical move** in the air (collide-and-slide along `up`), or **stick to the floor** on
//!    the ground (a sweep down by `snap` that keeps the character on a ramp going down; the
//!    edge of a walkable top holds it, a slope steeper than `max_slope` never does);
//! 5. **pushes** (PH-8): each dynamic body the walk ran into (once per body, in the order met;
//!    not a surface it could stand on, and none when a step up was taken) gets a
//!    [`CharacterPush`] across `up`, against the surface it met: the impulse that stops the walk's speed into it shared by the two masses
//!    (`m_c * m_b / (m_c + m_b) * v`), at most `push_strength * dt`. The step returns them and
//!    the caller applies them ([`CharacterPush::apply`]) between steps, so no backend call
//!    runs inside a step and a light box moves in the tick it is met while a heavy one is held
//!    by its friction.
//!
//! One-way colliders (PH-14) hold it from their side only, and a surface that moves carries it
//! along at the end of the step. With [`CharacterMove::drop`] it goes down through the one-way
//! collider it stands on, and through those it meets while that is asked for.
//!
//! The capsule always keeps `skin` metres from what it touches, so a sweep never starts inside
//! geometry. All maths is plain arithmetic and square roots on the step's inputs, so the same
//! world and inputs give the same result on every run and thread count.

use atlas_core::{err, Result};
use atlas_math::{det, Quat, Real, Vec3};

use crate::errors::INVALID_VALUE;
use crate::{BodyId, BodyKind, OneWayQuery, PhysicsBackend, QueryFilter, Shape, ShapeHit};

/// Collide-and-slide iterations of one sweep.
const MAX_SLIDES: usize = 4; // fixed: Jolt and Godot use 4 to 5; a corner needs two
/// How a sweep treats what it meets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// The walk, on the ground and in the air: a walkable surface turns the motion along it,
    /// anything else is a wall.
    Walk,
    /// The across part of a step: everything is a wall (never climbed over).
    Flat,
    /// The vertical move in the air: the motion slides along every surface.
    Free,
}

/// Lengths below this are no motion: `1e-9` in f64, `1e-5` with `precision-f32`, whose
/// rounding of metre values is about `1e-7` (L-physics-06).
// fixed: far below a millimetre, above rounding of metre values in each precision
const EPSILON: Real = if Real::MANTISSA_DIGITS > f32::MANTISSA_DIGITS {
    1e-9
} else {
    1e-5
};
/// Bodies a step moves the character out of (one per pass).
const MAX_DEPENETRATIONS: usize = 4; // fixed: a corner of two walls and a floor, plus one
/// The part of the skin closer than which the character counts as inside what it touches: a
/// capsule capped short of the skin is moved the rest of the way on the next step, and one
/// resting a whole skin away (or on a 45-degree slope) is never touched.
const PADDING: Real = 0.25; // fixed: below cos(45 deg) of a slope rest, above rounding
/// Halvings that find how far along the way out a body ends.
const BISECTIONS: usize = 12; // fixed: 1/4096 of a step's reach, about 20 um at 5 m/s and 60 Hz
/// How deep (m) the capsule may be in a one-way collider and still stand on it.
const ONE_WAY_DEPTH: Real = 2e-3; // fixed: above rounding in both precisions, below what is seen

/// What a character is and how it moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CharacterSettings {
    /// Radius of the capsule (m).
    pub radius: Real,
    /// Half the length of the capsule's straight part (m); the character is
    /// `2 * (half_height + radius)` tall.
    pub half_height: Real,
    /// The padding kept between the capsule and what it touches (m).
    pub skin: Real,
    /// The highest step walked up (m).
    pub max_step: Real,
    /// The steepest slope walked on (radians from `up`, below a right angle).
    pub max_slope: Real,
    /// How far down the character is pulled to stay on the floor while walking (m).
    pub snap: Real,
    /// Gravity along `-up` while in the air (m/s2).
    pub gravity: Real,
    /// How many times `gravity` pulls once the character no longer rises (1: the same up and
    /// down; above 1, a jump comes down faster than it went up, as games do for feel).
    pub fall_multiplier: Real,
    /// The character's up (any length; a planet's local up, for example).
    pub up: Vec3,
    /// The character's mass (kg), which a push shares with the body pushed.
    pub mass: Real,
    /// The largest force a push gives a body (N; 0 never pushes): one push is at most
    /// `push_strength * dt`.
    pub push_strength: Real,
    /// How fast the character is moved out of geometry it starts a step inside (m/s; 0 never
    /// moves it): one step moves it at most `depenetration_speed * dt`.
    pub depenetration_speed: Real,
}

impl Default for CharacterSettings {
    /// A person: 1.8 m tall, 70 kg, pushing with up to 100 N (Jolt's `CharacterVirtual`
    /// defaults, unverified: not in the local clones).
    fn default() -> Self {
        Self {
            radius: 0.3,
            half_height: 0.6,
            skin: 0.02,
            max_step: 0.35,
            max_slope: std::f64::consts::FRAC_PI_4 as Real,
            snap: 0.3,
            gravity: 9.81,
            fall_multiplier: 1.0,
            up: Vec3::Y,
            mass: 70.0,
            push_strength: 100.0,
            depenetration_speed: 5.0,
        }
    }
}

/// A push the character gives a dynamic body it walked into: apply it between steps with
/// [`CharacterPush::apply`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CharacterPush {
    /// The body pushed.
    pub body: BodyId,
    /// The change of momentum (N s), across the character's up.
    pub impulse: Vec3,
    /// Where it is applied: the contact point on the body.
    pub point: Vec3,
}

impl CharacterPush {
    /// Applies the push to `world` ([`PhysicsBackend::apply_impulse_at_point`]).
    ///
    /// # Errors
    /// The backend's errors: the body is gone (`ATL-PHYS-0001`).
    pub fn apply(&self, world: &mut dyn PhysicsBackend) -> Result<()> {
        world.apply_impulse_at_point(self.body, self.impulse, self.point)
    }
}

fn bad(what: &str) -> atlas_core::AtlasError {
    err!(INVALID_VALUE, what = what)
}

fn positive(what: &str, value: Real) -> Result<()> {
    if value.is_finite() && value > 0.0 {
        Ok(())
    } else {
        Err(bad(what))
    }
}

fn not_negative(what: &str, value: Real) -> Result<()> {
    if value.is_finite() && value >= 0.0 {
        Ok(())
    } else {
        Err(bad(what))
    }
}

/// A `Real` of either precision as an `f64` (widening `f32` is exact).
fn wide<T: Into<f64>>(value: T) -> f64 {
    value.into()
}

impl CharacterSettings {
    /// Checks every value.
    ///
    /// # Errors
    /// `ATL-PHYS-0002` naming the bad value.
    pub fn validate(&self) -> Result<()> {
        positive("character radius", self.radius)?;
        positive("character half height", self.half_height)?;
        positive("character skin", self.skin)?;
        not_negative("character step height", self.max_step)?;
        not_negative("character snap distance", self.snap)?;
        not_negative("character gravity", self.gravity)?;
        positive("character fall multiplier", self.fall_multiplier)?;
        positive("character mass", self.mass)?;
        not_negative("character push strength", self.push_strength)?;
        not_negative("character depenetration speed", self.depenetration_speed)?;
        if !self.max_slope.is_finite()
            || self.max_slope < 0.0
            || wide(self.max_slope) >= std::f64::consts::FRAC_PI_2
        {
            return Err(bad("character slope limit"));
        }
        if !self.up.is_finite() || self.up.length_squared() <= EPSILON {
            return Err(bad("character up"));
        }
        Ok(())
    }
}

/// The body a character stands on and its pose when the character last saw it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ground {
    /// The body.
    pub body: BodyId,
    /// The surface normal under the character.
    pub normal: Vec3,
    /// The body's position at the end of the last step.
    pub position: Vec3,
    /// The body's rotation at the end of the last step.
    pub rotation: Quat,
}

/// Where a character is and how it moves between steps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CharacterState {
    /// The centre of the capsule.
    pub position: Vec3,
    /// Speed along `up` (m/s); 0 on the ground.
    pub vertical_speed: Real,
    /// What it stands on; `None` in the air.
    pub ground: Option<Ground>,
}

impl CharacterState {
    /// A character in the air at `position`, not moving.
    #[must_use]
    pub fn new(position: Vec3) -> Self {
        Self {
            position,
            vertical_speed: 0.0,
            ground: None,
        }
    }

    /// Whether it stands on walkable ground.
    #[must_use]
    pub fn grounded(&self) -> bool {
        self.ground.is_some()
    }
}

/// What the character wants to do in one step.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CharacterMove {
    /// The wanted velocity (m/s); only its part across `up` is used.
    pub velocity: Vec3,
    /// Jump with this speed along `up` when on the ground (0: no jump).
    pub jump_speed: Real,
    /// Go down through the one-way collider it stands on (in place of a jump) and through
    /// those it meets while this is set; nothing happens on solid ground.
    pub drop: bool,
}

/// A character controller of fixed settings. It holds no state: one controller can move many
/// characters, each with its own [`CharacterState`].
#[derive(Clone, Debug, PartialEq)]
pub struct CharacterController {
    settings: CharacterSettings,
    up: Vec3,
    rotation: Quat,
    shape: Shape,
    /// The capsule grown by `PADDING * skin`: what depenetration looks for.
    padded: Shape,
    cos_slope: f64,
}

impl CharacterController {
    /// A controller for `settings`.
    ///
    /// # Errors
    /// `ATL-PHYS-0002` for a bad setting.
    pub fn new(settings: CharacterSettings) -> Result<Self> {
        settings.validate()?;
        let up = settings.up.normalize();
        Ok(Self {
            settings,
            up,
            rotation: Quat::from_rotation_arc(Vec3::Y, up),
            shape: Shape::Capsule {
                half_height: settings.half_height,
                radius: settings.radius,
            },
            padded: Shape::Capsule {
                half_height: settings.half_height,
                radius: settings.radius + settings.skin * PADDING,
            },
            cos_slope: det::cos(wide(settings.max_slope)),
        })
    }

    /// The settings.
    #[must_use]
    pub fn settings(&self) -> CharacterSettings {
        self.settings
    }

    /// The capsule that is swept (along the body Y axis, turned to `up` by
    /// [`CharacterController::rotation`]).
    #[must_use]
    pub fn shape(&self) -> Shape {
        self.shape.clone()
    }

    /// The rotation that turns the capsule's axis to `up`.
    #[must_use]
    pub fn rotation(&self) -> Quat {
        self.rotation
    }

    /// The unit up.
    #[must_use]
    pub fn up(&self) -> Vec3 {
        self.up
    }

    /// Moves `state` by one step of `dt` seconds through `world` (queried as its last step left
    /// it; `filter` leaves out the character's own body, and a body it does not let through is
    /// neither met nor pushed; its `one_way` is set here) and gives the pushes of the walk, for
    /// the caller to apply between steps ([`CharacterPush::apply`]).
    ///
    /// # Errors
    /// `ATL-PHYS-0002` for a negative or non-finite `dt`, a non-finite move or position, or a
    /// negative jump speed; the errors of the world's casts.
    pub fn step(
        &self,
        world: &dyn PhysicsBackend,
        state: &mut CharacterState,
        wanted: CharacterMove,
        dt: Real,
        filter: QueryFilter,
    ) -> Result<Vec<CharacterPush>> {
        not_negative("controller time step", dt)?;
        not_negative("jump speed", wanted.jump_speed)?;
        if !wanted.velocity.is_finite() || !state.position.is_finite() {
            return Err(bad("character move"));
        }
        let up = self.up;
        let skin = self.settings.skin;
        let grounded = state.ground.is_some();
        let sided = QueryFilter {
            one_way: OneWayQuery::Sided {
                margin: ONE_WAY_DEPTH,
            },
            ..filter
        };
        let (mut position, inside) =
            self.depenetrate(world, carried(world, state), grounded, dt, sided)?;
        let ignored = QueryFilter {
            one_way: OneWayQuery::Ignored,
            ..filter
        };
        let through = wanted.drop
            && !inside
            && (!grounded || self.probe(world, position, 2.0 * skin, ignored)?.is_none());
        let filter = if through { ignored } else { sided };
        if through && grounded {
            // At once deeper than what still stands on it, on a slope too.
            let down = -up * (skin + 4.0 * ONE_WAY_DEPTH);
            position = self
                .slide(world, position, down, Mode::Free, filter, None)?
                .0;
        }
        let jump = grounded && wanted.jump_speed > 0.0 && !inside && !through;
        let mut speed = if jump {
            wanted.jump_speed
        } else if grounded {
            0.0
        } else {
            state.vertical_speed - self.pull(state.vertical_speed) * dt
        };
        let walking = grounded && !jump && !through;
        let across = wanted.velocity - up * wanted.velocity.dot(up);
        let (walked, met) = self.walk(world, position, across * dt, walking, filter)?;
        position = walked;
        if inside {
            // Still inside geometry: only the way out and the walk move it; it keeps its
            // ground (at the ground's new pose) and its vertical speed until it is out.
            state.ground = state
                .ground
                .and_then(|g| world.body(g.body).ok().map(|b| on(g.body, g.normal, b)));
            state.position = position;
            return self.pushes(world, &met, across, dt);
        }
        let ground = if walking {
            self.probe(world, position, self.settings.snap + skin, filter)?
        } else {
            let wanted_rise = speed * dt;
            let motion = up * wanted_rise;
            let (moved, _) = self.slide(world, position, motion, Mode::Free, filter, None)?;
            let rose = (moved - position).dot(up);
            position = moved;
            if speed > 0.0 && rose < wanted_rise - EPSILON {
                speed = 0.0;
            }
            if speed <= 0.0 {
                self.probe(world, position, 2.0 * skin, filter)?
            } else {
                None
            }
        };
        state.ground = match ground {
            Some(hit) => {
                position -= up * (hit.distance - skin);
                speed = 0.0;
                let belt = hit.surface_velocity;
                let along = (belt - hit.normal * belt.dot(hit.normal)) * dt;
                position = self
                    .slide(world, position, along, Mode::Walk, filter, None)?
                    .0;
                Some(on(hit.body, hit.normal, world.body(hit.body)?))
            }
            None => None,
        };
        state.position = position;
        state.vertical_speed = speed;
        self.pushes(world, &met, across, dt)
    }

    /// `start` moved out of the bodies the capsule (grown by a quarter of the skin) overlaps
    /// there, one body per pass: along the normal of a sweep that starts inside it (the
    /// shortest way out), to where an overlap no longer finds that body, plus the rest of the
    /// skin; at most `depenetration_speed * dt` in all. A `grounded` character is never moved
    /// down (into the floor it stands on). Gives the place and whether it is still inside.
    fn depenetrate(
        &self,
        world: &dyn PhysicsBackend,
        start: Vec3,
        grounded: bool,
        dt: Real,
        filter: QueryFilter,
    ) -> Result<(Vec3, bool)> {
        let up = self.up;
        // The padding is as much deeper in a one-way collider as the capsule.
        let padded = QueryFilter {
            one_way: OneWayQuery::Sided {
                margin: ONE_WAY_DEPTH + self.settings.skin * PADDING,
            },
            ..filter
        };
        let mut position = start;
        let mut reach = self.settings.depenetration_speed * dt;
        let mut inside = false;
        for _ in 0..MAX_DEPENETRATIONS {
            if reach <= EPSILON {
                break;
            }
            let found = world.overlap(&self.padded, position, self.rotation, padded)?;
            inside = !found.is_empty();
            if !inside {
                break;
            }
            // A sweep that starts inside a body and does not leave it hits it at once, with the
            // normal of the shortest way out; one of `up` and `-up` does not leave it.
            let mut hit = None;
            for direction in [up, -up] {
                let cast = world.cast_shape(
                    &self.padded,
                    position,
                    self.rotation,
                    direction,
                    self.settings.skin,
                    padded,
                )?;
                hit = cast.filter(|h| h.distance <= EPSILON && found.contains(&h.body));
                if hit.is_some() {
                    break;
                }
            }
            let Some(hit) = hit else {
                break;
            };
            let mut way = hit.normal;
            if grounded {
                way -= up * way.dot(up).min(0.0);
            }
            if way.length_squared() <= EPSILON {
                break;
            }
            let way = way.normalize();
            let clear = |t: Real| -> Result<bool> {
                let found =
                    world.overlap(&self.padded, position + way * t, self.rotation, padded)?;
                Ok(!found.contains(&hit.body))
            };
            let travel = if clear(reach)? {
                let (mut held, mut free) = (0.0, reach);
                for _ in 0..BISECTIONS {
                    let mid = 0.5 * (held + free);
                    if clear(mid)? {
                        free = mid;
                    } else {
                        held = mid;
                    }
                }
                (free + self.settings.skin * (1.0 - PADDING)).min(reach)
            } else {
                reach
            };
            position += way * travel;
            reach -= travel;
        }
        Ok((position, inside))
    }

    /// The pushes of the dynamic bodies in `met` (once per body, in order) for a walk at
    /// `velocity` (m/s, across `up`) during `dt` seconds.
    fn pushes(
        &self,
        world: &dyn PhysicsBackend,
        met: &[ShapeHit],
        velocity: Vec3,
        dt: Real,
    ) -> Result<Vec<CharacterPush>> {
        let mut out: Vec<CharacterPush> = Vec::new();
        let cap = self.settings.push_strength * dt;
        if cap <= 0.0 {
            return Ok(out);
        }
        let mass = self.settings.mass;
        for hit in met {
            // A surface it could stand on is walked onto, not pushed (the edge of a low box).
            if self.walkable(hit.normal) || out.iter().any(|p| p.body == hit.body) {
                continue;
            }
            let body = world.body(hit.body)?;
            if body.kind != BodyKind::Dynamic || body.mass <= 0.0 {
                continue;
            }
            // Against the surface met, across `up`: a walk pushes sideways, never into the
            // floor or up into the air.
            let across = hit.normal - self.up * hit.normal.dot(self.up);
            if across.length_squared() <= EPSILON {
                continue;
            }
            let into = -across.normalize();
            let closing = (velocity - body.linear_velocity).dot(into);
            if closing <= EPSILON {
                continue;
            }
            let shared = mass * body.mass / (mass + body.mass);
            out.push(CharacterPush {
                body: hit.body,
                impulse: into * (shared * closing).min(cap),
                point: hit.point,
            });
        }
        Ok(out)
    }

    /// The gravity at a vertical speed: `gravity` while rising, times `fall_multiplier` after.
    fn pull(&self, vertical_speed: Real) -> Real {
        if vertical_speed > 0.0 {
            self.settings.gravity
        } else {
            self.settings.gravity * self.settings.fall_multiplier
        }
    }

    fn walkable(&self, normal: Vec3) -> bool {
        wide(normal.dot(self.up)) >= self.cos_slope
    }

    fn sweep(
        &self,
        world: &dyn PhysicsBackend,
        from: Vec3,
        direction: Vec3,
        distance: Real,
        filter: QueryFilter,
    ) -> Result<Option<ShapeHit>> {
        world.cast_shape(
            &self.shape,
            from,
            self.rotation,
            direction,
            distance,
            filter,
        )
    }

    /// Collide-and-slide of `motion` from `start`: the place reached and whether a wall (or a
    /// slope too steep) took part of a walk; every hit is added to `met` when given.
    fn slide(
        &self,
        world: &dyn PhysicsBackend,
        start: Vec3,
        motion: Vec3,
        mode: Mode,
        filter: QueryFilter,
        mut met: Option<&mut Vec<ShapeHit>>,
    ) -> Result<(Vec3, bool)> {
        let up = self.up;
        let skin = self.settings.skin;
        let mut position = start;
        let mut remaining = motion;
        let mut blocked = false;
        for _ in 0..MAX_SLIDES {
            let length = remaining.length();
            if length <= EPSILON {
                break;
            }
            let direction = remaining / length;
            let Some(hit) = self.sweep(world, position, direction, length + skin, filter)? else {
                position += remaining;
                break;
            };
            if let Some(met) = met.as_deref_mut() {
                met.push(hit);
            }
            let travel = (hit.distance - skin).clamp(0.0, length);
            position += direction * travel;
            remaining = direction * (length - travel);
            let mut plane = hit.normal;
            let wall = match mode {
                Mode::Walk => !self.walkable(plane),
                Mode::Flat => true,
                Mode::Free => false,
            };
            if wall {
                // A wall: only the part of the walk along it is kept, never a climb.
                blocked = true;
                plane -= up * plane.dot(up);
                if plane.length_squared() <= EPSILON {
                    break;
                }
                plane = plane.normalize();
            }
            let into = remaining.dot(plane);
            if into < 0.0 {
                remaining -= plane * into;
            }
        }
        Ok((position, blocked))
    }

    /// The walk across `up`, with a step up when a wall blocks it: where it ends and what the
    /// slide met (nothing when the step up was taken: the character climbed it).
    fn walk(
        &self,
        world: &dyn PhysicsBackend,
        start: Vec3,
        motion: Vec3,
        walking: bool,
        filter: QueryFilter,
    ) -> Result<(Vec3, Vec<ShapeHit>)> {
        let mut met = Vec::new();
        if motion.length_squared() <= EPSILON * EPSILON {
            return Ok((start, met));
        }
        // In the air too: a walk that slid along a steep slope would climb it.
        let (slid, blocked) =
            self.slide(world, start, motion, Mode::Walk, filter, Some(&mut met))?;
        if !(walking && blocked && self.settings.max_step > 0.0) {
            return Ok((slid, met));
        }
        let Some(stepped) = self.step_up(world, start, motion, filter)? else {
            return Ok((slid, met));
        };
        let direction = motion.normalize();
        let gain = |p: Vec3| (p - start).dot(direction);
        Ok(if gain(stepped) > gain(slid) + EPSILON {
            (stepped, Vec::new())
        } else {
            (slid, met)
        })
    }

    /// Up by at most `max_step`, across by `motion`, down onto walkable ground: where that
    /// lands, or `None` when it finds no walkable ground.
    fn step_up(
        &self,
        world: &dyn PhysicsBackend,
        start: Vec3,
        motion: Vec3,
        filter: QueryFilter,
    ) -> Result<Option<Vec3>> {
        let up = self.up;
        let skin = self.settings.skin;
        let max_step = self.settings.max_step;
        let rise = match self.sweep(world, start, up, max_step + skin, filter)? {
            Some(hit) => (hit.distance - skin).max(0.0),
            None => max_step,
        };
        if rise <= EPSILON {
            return Ok(None);
        }
        let (moved, _) = self.slide(world, start + up * rise, motion, Mode::Flat, filter, None)?;
        let down = rise + 2.0 * skin;
        let Some(hit) = self.sweep(world, moved, -up, down, filter)? else {
            return Ok(None);
        };
        if !self.walkable(hit.normal) {
            // The capsule rests on the edge of the step. The edge is a step only when it is at
            // most `max_step` above the capsule's lowest point before the step (a flat tread
            // meets that through the rise; an edge grazed by the capsule's side may be higher).
            let bottom = start - up * (self.settings.half_height + self.settings.radius);
            if (hit.point - bottom).dot(up) > max_step {
                return Ok(None);
            }
            // Its tread must be walkable (Jolt's forward test, made with a ray at the edge: a
            // capsule a radius ahead meets the next riser when the tread is narrower).
            if !self.on_edge(world, &hit, filter)? {
                return Ok(None);
            }
        }
        Ok(Some(moved - up * (hit.distance - skin)))
    }

    /// Whether a contact too steep to walk on is the edge of a walkable top: the surface just
    /// past the contact (a skin into the body along its normal), found by a ray within a skin
    /// of the contact's height, is walkable. Not a steep slope, nor the top of a wall whose
    /// face was touched; a ray that starts inside a body hits at 0 and is refused.
    fn on_edge(
        &self,
        world: &dyn PhysicsBackend,
        hit: &ShapeHit,
        filter: QueryFilter,
    ) -> Result<bool> {
        let up = self.up;
        let skin = self.settings.skin;
        let lift = self.settings.max_step + skin;
        let above = hit.point - hit.normal * skin + up * lift;
        let top = world.cast_ray(above, -up, lift + skin, filter)?;
        Ok(top.is_some_and(|t| t.distance >= lift - skin && self.walkable(t.normal)))
    }

    /// The ground within `distance` below `position`: a walkable surface; an edge (see
    /// [`Self::on_edge`]) with walkable ground right below the capsule's centre (within a
    /// step); or, when the sweep meets a steep slope first, the walkable ground the capsule
    /// already stands on (within two skins below it). A steep slope never holds it up.
    fn probe(
        &self,
        world: &dyn PhysicsBackend,
        position: Vec3,
        distance: Real,
        filter: QueryFilter,
    ) -> Result<Option<ShapeHit>> {
        let up = self.up;
        let (radius, skin) = (self.settings.radius, self.settings.skin);
        let Some(hit) = self.sweep(world, position, -up, distance, filter)? else {
            return Ok(None);
        };
        if self.walkable(hit.normal) {
            return Ok(Some(hit));
        }
        let foot = position - up * self.settings.half_height;
        if self.on_edge(world, &hit, filter)? {
            let reach = radius + hit.distance + self.settings.max_step;
            let below = world.cast_ray(foot, -up, reach, filter)?;
            return Ok(below.filter(|b| self.walkable(b.normal)).map(|_| hit));
        }
        let below = world.cast_ray(foot, -up, radius + 2.0 * skin, filter)?;
        Ok(below.filter(|b| self.walkable(b.normal)).map(|b| ShapeHit {
            body: b.body,
            distance: b.distance - radius,
            point: b.point,
            normal: b.normal,
            surface_velocity: b.surface_velocity,
        }))
    }
}

/// Standing on `body` (now as `state` gives it) on a surface of `normal`.
fn on(body: BodyId, normal: Vec3, state: crate::BodyState) -> Ground {
    Ground {
        body,
        normal,
        position: state.position,
        rotation: state.rotation,
    }
}

/// Where the ground the character stood on has carried it since the last step.
fn carried(world: &dyn PhysicsBackend, state: &CharacterState) -> Vec3 {
    let Some(ground) = state.ground else {
        return state.position;
    };
    match world.body(ground.body) {
        Ok(now) if now.position != ground.position || now.rotation != ground.rotation => {
            let local = ground.rotation.inverse() * (state.position - ground.position);
            now.position + now.rotation * local
        }
        _ => state.position,
    }
}

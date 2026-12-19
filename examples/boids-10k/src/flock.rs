//! Flocking simulation on the Atlas ECS and spatial grid.
//!
//! Each tick: gather the positions and velocities from the ECS chunks, rebuild a uniform grid,
//! ask it for the neighbours of every boid (`query_radius_all`, in cell order), steer, and
//! integrate back into the ECS. Everything is deterministic and independent of the thread count.

use std::time::{Duration, Instant};

use atlas_core::Result;
use atlas_ecs::World;
use atlas_jobs::JobSystem;
use atlas_math::{Pcg32, Real, StateHasher, Vec3};
use atlas_spatial::{BoxN, UniformGrid};

/// Position component.
#[derive(Clone, Copy, Debug)]
struct Position(Vec3);

/// Velocity component.
#[derive(Clone, Copy, Debug)]
struct Velocity(Vec3);

/// Parameters of the flock and of the world it lives in. Lengths are in metres, times in
/// seconds.
#[derive(Clone, Debug)]
pub struct FlockParams {
    /// Number of boids.
    pub count: usize,
    /// Half the side of the cubic world.
    pub world_half: Real,
    /// Distance from a wall where steering back starts.
    pub wall_margin: Real,
    /// Strength of the steering away from walls.
    pub wall_force: Real,
    /// Radius in which a boid sees its neighbours.
    pub perception: Real,
    /// Radius below which neighbours push a boid away.
    pub separation_distance: Real,
    /// Maximum speed.
    pub max_speed: Real,
    /// Minimum speed (boids never stop).
    pub min_speed: Real,
    /// Maximum steering acceleration.
    pub max_force: Real,
    /// Weight of the separation rule.
    pub weight_separation: Real,
    /// Weight of the alignment rule.
    pub weight_alignment: Real,
    /// Weight of the cohesion rule.
    pub weight_cohesion: Real,
    /// Fixed time step.
    pub dt: Real,
}

impl Default for FlockParams {
    fn default() -> Self {
        Self {
            count: 10_000,
            world_half: 50.0,
            wall_margin: 8.0,
            wall_force: 40.0,
            perception: 5.0,
            separation_distance: 1.6,
            max_speed: 12.0,
            min_speed: 5.0,
            max_force: 30.0,
            weight_separation: 2.5,
            weight_alignment: 2.0,
            weight_cohesion: 1.2,
            dt: 1.0 / 60.0,
        }
    }
}

/// Time spent in each phase of one step.
#[derive(Clone, Copy, Debug, Default)]
pub struct StepTimings {
    /// Copying positions and velocities out of the ECS.
    pub gather: Duration,
    /// Building the spatial grid.
    pub grid: Duration,
    /// Neighbour queries for every boid.
    pub query: Duration,
    /// Computing the steering of every boid.
    pub steer: Duration,
    /// Writing the new state back into the ECS.
    pub integrate: Duration,
}

impl StepTimings {
    /// Total time of the step.
    #[must_use]
    pub fn total(&self) -> Duration {
        self.gather + self.grid + self.query + self.steer + self.integrate
    }
}

/// A flock of boids stored as ECS entities.
pub struct Flock {
    world: World,
    params: FlockParams,
    ticks: u64,
    /// Snapshot of the ECS state in iteration order, refreshed by every step.
    positions: Vec<Vec3>,
    velocities: Vec<Vec3>,
    next: Vec<Vec3>,
}

impl Flock {
    /// Creates a flock with random positions and headings from `seed`.
    ///
    /// # Errors
    /// If the entities cannot be spawned.
    pub fn new(params: &FlockParams, seed: u64) -> Result<Self> {
        let mut rng = Pcg32::new(seed, 0);
        let mut world = World::new();
        let span = params.world_half * 0.8;
        let mut positions = Vec::with_capacity(params.count);
        let mut velocities = Vec::with_capacity(params.count);
        let mut bundles = Vec::with_capacity(params.count);
        for _ in 0..params.count {
            let p = Vec3::new(
                (rng.next_f64() * 2.0 - 1.0) * span,
                (rng.next_f64() * 2.0 - 1.0) * span,
                (rng.next_f64() * 2.0 - 1.0) * span,
            );
            let heading = loop {
                let h = Vec3::new(
                    rng.next_f64() * 2.0 - 1.0,
                    rng.next_f64() * 2.0 - 1.0,
                    rng.next_f64() * 2.0 - 1.0,
                );
                let len2 = h.length_squared();
                if len2 > 1e-6 && len2 <= 1.0 {
                    break h / len2.sqrt();
                }
            };
            let cruise = 0.5 * (params.min_speed + params.max_speed);
            let v = heading * cruise;
            positions.push(p);
            velocities.push(v);
            bundles.push((Position(p), Velocity(v)));
        }
        world.spawn_batch(bundles)?;
        Ok(Self {
            world,
            params: params.clone(),
            ticks: 0,
            positions,
            velocities,
            next: Vec::with_capacity(params.count),
        })
    }

    /// Returns the number of boids.
    #[must_use]
    pub fn len(&self) -> usize {
        self.world.len()
    }

    /// Returns the number of steps taken.
    #[must_use]
    pub fn ticks(&self) -> u64 {
        self.ticks
    }

    /// Returns the parameters.
    #[must_use]
    pub fn params(&self) -> &FlockParams {
        &self.params
    }

    /// Returns the positions in ECS iteration order (as of the last step).
    #[must_use]
    pub fn positions(&self) -> &[Vec3] {
        &self.positions
    }

    /// Returns the velocities in ECS iteration order (as of the last step).
    #[must_use]
    pub fn velocities(&self) -> &[Vec3] {
        &self.velocities
    }

    /// Hash of the full state, for determinism checks.
    #[must_use]
    pub fn state_hash(&self) -> u64 {
        let mut hash = StateHasher::new();
        for v in self.positions.iter().chain(&self.velocities) {
            for c in [v.x, v.y, v.z] {
                hash.write_f64(c);
            }
        }
        hash.finish()
    }

    /// Order parameter of the flock: 0 for random headings, 1 when every boid flies the same
    /// way.
    #[must_use]
    pub fn alignment(&self) -> Real {
        let sum = self
            .velocities
            .iter()
            .fold(Vec3::ZERO, |s, v| s + v.normalize_or_zero());
        sum.length() / self.velocities.len().max(1) as Real
    }

    #[cfg(test)]
    /// Velocities after one steering pass computed by looking at every other boid (no spatial
    /// structure). The reference the grid-based step is tested against.
    #[must_use]
    pub fn reference_step(&self) -> Vec<Vec3> {
        let r2 = self.params.perception * self.params.perception;
        (0..self.positions.len())
            .map(|i| {
                let near = (0..self.positions.len())
                    .filter(|&j| {
                        j != i && (self.positions[j] - self.positions[i]).length_squared() <= r2
                    })
                    .map(|j| (self.positions[j], self.velocities[j]));
                let accel = steering(self.positions[i], self.velocities[i], near, &self.params);
                limit_speed(self.velocities[i] + accel * self.params.dt, &self.params)
            })
            .collect()
    }

    /// Advances the flock by one fixed step.
    ///
    /// # Errors
    /// If the grid cannot be built or a query is invalid.
    pub fn step(&mut self, jobs: &JobSystem) -> Result<StepTimings> {
        let mut timings = StepTimings::default();

        let started = Instant::now();
        self.positions.clear();
        self.velocities.clear();
        let (positions, velocities) = (&mut self.positions, &mut self.velocities);
        self.world
            .for_each_chunk::<(&Position, &Velocity)>(|_, (ps, vs)| {
                positions.extend(ps.iter().map(|p| p.0));
                velocities.extend(vs.iter().map(|v| v.0));
            })?;
        timings.gather = started.elapsed();

        let started = Instant::now();
        let half = self.params.world_half;
        let items: Vec<(u32, [Real; 3])> = self
            .positions
            .iter()
            .enumerate()
            .map(|(i, p)| (u32::try_from(i).unwrap_or(u32::MAX), p.to_array()))
            .collect();
        let domain = BoxN::new([-half; 3], [half; 3]);
        let grid =
            UniformGrid::<3, u32>::build_parallel(jobs, domain, self.params.perception, &items)?;
        timings.grid = started.elapsed();

        let started = Instant::now();
        let batch = grid.query_radius_all(jobs, self.params.perception);
        timings.query = started.elapsed();

        let started = Instant::now();
        let (positions, velocities, params) = (&self.positions, &self.velocities, &self.params);
        let ids = grid.ids();
        let steered: Vec<(u32, Vec3)> =
            jobs.parallel_reduce(
                ids.len(),
                256,
                Vec::new(),
                |range| {
                    range
                        .map(|k| {
                            let id = ids[k];
                            let near = batch.results(k).iter().filter(|&&other| other != id).map(
                                |&other| (positions[other as usize], velocities[other as usize]),
                            );
                            let i = id as usize;
                            let accel = steering(positions[i], velocities[i], near, params);
                            (id, limit_speed(velocities[i] + accel * params.dt, params))
                        })
                        .collect::<Vec<_>>()
                },
                |mut all, part| {
                    all.extend(part);
                    all
                },
            );
        self.next.clear();
        self.next.resize(self.positions.len(), Vec3::ZERO);
        for (id, velocity) in steered {
            self.next[id as usize] = velocity;
        }
        timings.steer = started.elapsed();

        let started = Instant::now();
        let (next, params) = (&self.next, &self.params);
        let mut index = 0;
        self.positions.clear();
        self.velocities.clear();
        let (mirror_p, mirror_v) = (&mut self.positions, &mut self.velocities);
        self.world
            .for_each_chunk::<(&mut Position, &mut Velocity)>(|_, (ps, vs)| {
                for (p, v) in ps.iter_mut().zip(vs.iter_mut()) {
                    let (position, velocity) = advance(p.0, next[index], params);
                    p.0 = position;
                    v.0 = velocity;
                    mirror_p.push(position);
                    mirror_v.push(velocity);
                    index += 1;
                }
            })?;
        timings.integrate = started.elapsed();

        self.world.advance_tick();
        self.ticks += 1;
        Ok(timings)
    }
}

/// Steering acceleration of one boid from the neighbours it sees (position and velocity of each)
/// and the walls.
fn steering(
    position: Vec3,
    velocity: Vec3,
    near: impl Iterator<Item = (Vec3, Vec3)>,
    params: &FlockParams,
) -> Vec3 {
    let separation_sq = params.separation_distance * params.separation_distance;
    let (mut count, mut sum_position, mut sum_velocity, mut push) =
        (0.0, Vec3::ZERO, Vec3::ZERO, Vec3::ZERO);
    for (other_position, other_velocity) in near {
        let away = position - other_position;
        let distance_sq = away.length_squared();
        count += 1.0;
        sum_position += other_position;
        sum_velocity += other_velocity;
        if distance_sq > 0.0 && distance_sq < separation_sq {
            push += away / distance_sq;
        }
    }
    let mut accel = wall_acceleration(position, params);
    if count > 0.0 {
        accel += params.weight_separation * push
            + params.weight_alignment * (sum_velocity / count - velocity)
            + params.weight_cohesion * (sum_position / count - position);
    }
    accel.clamp_length_max(params.max_force)
}

/// Steering away from the walls: grows linearly inside the margin.
fn wall_acceleration(position: Vec3, params: &FlockParams) -> Vec3 {
    let limit = params.world_half - params.wall_margin;
    let axis = |p: Real| {
        if p > limit {
            -params.wall_force * (p - limit) / params.wall_margin
        } else if p < -limit {
            params.wall_force * (-limit - p) / params.wall_margin
        } else {
            0.0
        }
    };
    Vec3::new(axis(position.x), axis(position.y), axis(position.z))
}

/// Keeps the speed between the minimum and the maximum; a stopped boid restarts along +X.
fn limit_speed(velocity: Vec3, params: &FlockParams) -> Vec3 {
    let length = velocity.length();
    if length == 0.0 {
        Vec3::X * params.min_speed
    } else if length < params.min_speed {
        velocity * (params.min_speed / length)
    } else if length > params.max_speed {
        velocity * (params.max_speed / length)
    } else {
        velocity
    }
}

/// Moves a boid and bounces it off the walls (the speed is preserved).
fn advance(position: Vec3, velocity: Vec3, params: &FlockParams) -> (Vec3, Vec3) {
    let half = params.world_half;
    let mut p = position + velocity * params.dt;
    let mut v = velocity;
    for axis in 0..3 {
        if p[axis] > half {
            p[axis] = half;
            v[axis] = -v[axis].abs();
        } else if p[axis] < -half {
            p[axis] = -half;
            v[axis] = v[axis].abs();
        }
    }
    (p, v)
}

#[cfg(test)]
mod tests {
    use atlas_jobs::JobSystem;
    use atlas_math::{Real, Vec3};

    use super::{Flock, FlockParams};

    fn jobs(threads: usize) -> JobSystem {
        JobSystem::new(threads).unwrap()
    }

    fn small(count: usize) -> FlockParams {
        FlockParams {
            count,
            ..FlockParams::default()
        }
    }

    #[test]
    fn the_same_seed_gives_the_same_flock_and_other_seeds_differ() {
        let a = Flock::new(&small(500), 7).unwrap();
        let b = Flock::new(&small(500), 7).unwrap();
        let c = Flock::new(&small(500), 8).unwrap();
        assert_eq!(a.state_hash(), b.state_hash());
        assert_ne!(a.state_hash(), c.state_hash());
        assert_eq!(a.len(), 500);
    }

    #[test]
    fn the_result_does_not_depend_on_the_number_of_threads() {
        let params = small(2_000);
        let mut one = Flock::new(&params, 3).unwrap();
        let mut four = Flock::new(&params, 3).unwrap();
        let (j1, j4) = (jobs(1), jobs(4));
        for _ in 0..30 {
            one.step(&j1).unwrap();
            four.step(&j4).unwrap();
        }
        assert_eq!(one.state_hash(), four.state_hash());
        assert_ne!(
            one.state_hash(),
            Flock::new(&params, 3).unwrap().state_hash()
        );
    }

    #[test]
    fn the_grid_finds_the_same_neighbours_as_brute_force() {
        let params = small(300);
        let mut flock = Flock::new(&params, 5).unwrap();
        let reference = flock.reference_step();
        flock.step(&jobs(2)).unwrap();
        let fast = flock.velocities();
        assert_eq!(fast.len(), reference.len());
        for (i, (a, b)) in fast.iter().zip(&reference).enumerate() {
            assert!(
                (*a - *b).length() < 1e-9,
                "boid {i}: grid {a:?} against brute force {b:?}"
            );
        }
    }

    #[test]
    fn boids_stay_inside_the_world_and_respect_the_speed_limits() {
        let params = small(1_000);
        let mut flock = Flock::new(&params, 11).unwrap();
        let pool = jobs(2);
        for _ in 0..300 {
            flock.step(&pool).unwrap();
        }
        for p in flock.positions() {
            assert!(
                p.abs().max_element() <= params.world_half + 1e-9,
                "outside: {p:?}"
            );
        }
        for v in flock.velocities() {
            let speed = v.length();
            assert!(speed <= params.max_speed + 1e-9, "too fast: {speed}");
            assert!(speed >= params.min_speed - 1e-9, "too slow: {speed}");
        }
    }

    #[test]
    fn flocking_emerges_from_random_headings() {
        // A dense world (about 16 neighbours each): in the default 100 m box 2000 boids are too
        // sparse to see each other.
        let params = FlockParams {
            count: 2_000,
            world_half: 20.0,
            ..FlockParams::default()
        };
        let mut flock = Flock::new(&params, 21).unwrap();
        let before = flock.alignment();
        let pool = jobs(4);
        for _ in 0..400 {
            flock.step(&pool).unwrap();
        }
        let after = flock.alignment();
        assert!(
            before < 0.15,
            "random headings start unaligned, got {before}"
        );
        assert!(
            after > before + 0.3,
            "the flock should align: {before} to {after}"
        );
    }

    #[test]
    fn stepping_keeps_the_population_and_counts_ticks() {
        let mut flock = Flock::new(&small(100), 1).unwrap();
        let pool = jobs(1);
        for _ in 0..5 {
            flock.step(&pool).unwrap();
        }
        assert_eq!(flock.len(), 100);
        assert_eq!(flock.ticks(), 5);
        let _: Real = flock.params().world_half;
        let _ = Vec3::ZERO;
    }

    #[test]
    fn a_lone_boid_keeps_a_straight_course_away_from_the_walls() {
        let params = FlockParams {
            count: 1,
            ..FlockParams::default()
        };
        let mut flock = Flock::new(&params, 2).unwrap();
        let before = flock.velocities()[0];
        flock.step(&jobs(1)).unwrap();
        let after = flock.velocities()[0];
        if flock.positions()[0].abs().max_element() < params.world_half - params.wall_margin - 1.0 {
            assert!(
                (after - before).length() < 1e-9,
                "no neighbours and no wall: no steering"
            );
        }
    }
}

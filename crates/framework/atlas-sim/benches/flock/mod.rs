//! A flock for the `schedule` bench (target T-71), checked by `tests/flock_case.rs`: each tick every
//! agent finds its neighbours with a uniform grid and steers by them, as the example `boids-10k`.

use atlas_core::Result;
use atlas_ecs::World;
use atlas_jobs::JobSystem;
use atlas_math::{Real, Seed, Vec3};
use atlas_sim::{SimConfig, Simulation, System};
use atlas_spatial::{BoxN, UniformGrid};

/// Distance at which an agent sees another one, metres.
pub const SIGHT: Real = 5.0;

pub struct Place(pub Vec3);
pub struct Speed(pub Vec3);

/// `count` agents in a cube of side `2 * half` metres. None is ever created or removed later, so
/// the index of an entity is its place in the lists of a tick.
pub fn flock(count: usize, half: Real, threads: usize) -> Result<Simulation> {
    let mut sim = Simulation::new(SimConfig {
        seed: Seed::new(1),
        rate_hz: 64,
        threads,
    })?;
    let mut rng = Seed::new(1).derive(1).rng();
    let mut vector = |limit: Real| {
        Vec3::new(rng.next_f64(), rng.next_f64(), rng.next_f64()) * (2.0 * limit)
            - Vec3::splat(limit)
    };
    let agents = (0..count)
        .map(|_| (Place(vector(half)), Speed(vector(6.0))))
        .collect();
    sim.world.spawn_bulk(agents)?;
    sim.add(System::new("flock", move |ctx| {
        tick(ctx.world, ctx.jobs, half, ctx.dt)
    }));
    Ok(sim)
}

fn tick(world: &mut World, jobs: &JobSystem, half: Real, dt: Real) -> Result<()> {
    let mut places = Vec::with_capacity(world.len());
    let mut speeds = Vec::with_capacity(world.len());
    world.for_each_chunk::<(&Place, &Speed)>(|entities, (p, v)| {
        places.extend(
            entities
                .iter()
                .zip(p)
                .map(|(e, p)| (e.index(), p.0.to_array())),
        );
        speeds.extend(v.iter().map(|v| v.0));
    })?;
    let cube = BoxN::new([-half; 3], [half; 3]);
    let grid = UniformGrid::build_parallel(jobs, cube, SIGHT, &places)?;
    let near = grid.query_radius_all(jobs, SIGHT);
    let agent = |id: u32| (Vec3::from(places[id as usize].1), speeds[id as usize]);

    // By place in the grid, then by agent.
    let mut steered = vec![Vec3::ZERO; places.len()];
    jobs.parallel_map_into(grid.ids(), &mut steered, 256, |k, &id| {
        let (place, speed) = agent(id);
        let others = near.results(k).iter().filter(|&&other| other != id);
        steer(place, speed, others.map(|&other| agent(other)), dt)
    });
    let mut next = vec![Vec3::ZERO; places.len()];
    for (&id, speed) in grid.ids().iter().zip(steered) {
        next[id as usize] = speed;
    }
    world.par_for_each_chunk::<(&mut Place, &mut Speed)>(jobs, |entities, (p, v)| {
        for ((entity, place), speed) in entities.iter().zip(p).zip(v) {
            (place.0, speed.0) = advance(place.0, next[entity.index() as usize], half, dt);
        }
    })
}

/// The speed of an agent after it has seen the place and speed of its neighbours: away from the
/// close ones, along with all of them and towards their middle.
pub fn steer(place: Vec3, speed: Vec3, near: impl Iterator<Item = (Vec3, Vec3)>, dt: Real) -> Vec3 {
    let (mut count, mut middle, mut along, mut away) = (0.0, Vec3::ZERO, Vec3::ZERO, Vec3::ZERO);
    for (other, its_speed) in near {
        let apart = place - other;
        let distance_squared = apart.length_squared();
        count += 1.0;
        middle += other;
        along += its_speed;
        if distance_squared > 0.0 && distance_squared < 2.56 {
            away += apart / distance_squared;
        }
    }
    if count == 0.0 {
        return speed;
    }
    let pull = away * 2.5 + (along / count - speed) * 2.0 + (middle / count - place) * 1.2;
    (speed + pull.clamp_length_max(30.0) * dt).clamp_length_max(12.0)
}

/// Moves an agent and turns it back at the walls.
pub fn advance(place: Vec3, speed: Vec3, half: Real, dt: Real) -> (Vec3, Vec3) {
    let (mut place, mut speed) = (place + speed * dt, speed);
    for axis in 0..3 {
        if place[axis].abs() > half {
            place[axis] = place[axis].clamp(-half, half);
            speed[axis] = -speed[axis];
        }
    }
    (place, speed)
}

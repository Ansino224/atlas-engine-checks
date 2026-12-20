//! The arena scenario: agents travelling between random goals in a square arena.
//!
//! Every agent walks towards its goal at a fixed speed; when it arrives it draws a new goal
//! from a counter-based generator keyed by (seed, tick, agent), so the draw never depends on
//! the order or the thread that processes the agent. A second system replaces a few agents now
//! and then, which exercises structural changes through deferred commands.

use atlas_core::Result;
use atlas_ecs::World;
use atlas_math::{CounterRng, Pcg32, Seed};
use atlas_reflect::{reflect, TypeRegistry, Value};
use atlas_sim::{SimConfig, Simulation, System};

/// Simulation ticks per second.
pub const RATE_HZ: u32 = 64; // fixed: the arena is specified at 64 ticks per second

/// An agent: where it is, where it is going, and how many goals it has reached.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Agent {
    /// Position, metres.
    pub x: f64,
    /// Position, metres.
    pub y: f64,
    /// Goal position, metres.
    pub goal_x: f64,
    /// Goal position, metres.
    pub goal_y: f64,
    /// Goals reached so far.
    pub arrivals: u64,
}
reflect!(Agent {
    x: f64,
    y: f64,
    goal_x: f64,
    goal_y: f64,
    arrivals: u64
});

/// Parameters of the arena. Lengths are in metres, speeds in metres per second.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArenaParams {
    /// Number of agents.
    pub agents: usize,
    /// Side of the square arena.
    pub size: f64,
    /// Walking speed.
    pub speed: f64,
    /// Distance at which a goal counts as reached.
    pub arrive_radius: f64,
    /// Agents replaced every 32 ticks.
    pub churn: usize,
}

impl Default for ArenaParams {
    fn default() -> Self {
        Self {
            agents: 20_000,
            size: 1000.0,
            speed: 12.0,
            arrive_radius: 2.0,
            churn: 20,
        }
    }
}

/// Returns the registry that describes the example's components (needed to hash a world).
///
/// # Errors
/// If the component cannot be registered.
pub fn registry() -> Result<TypeRegistry> {
    let mut registry = TypeRegistry::new();
    registry.register_component::<Agent>()?;
    Ok(registry)
}

/// Moves one agent for `dt` seconds; draws a new goal when it arrives.
fn travel(
    agent: &mut Agent,
    index: u32,
    tick: u64,
    dt: f64,
    params: &ArenaParams,
    rng: CounterRng,
) {
    let (dx, dy) = (agent.goal_x - agent.x, agent.goal_y - agent.y);
    let distance = (dx * dx + dy * dy).sqrt();
    if distance <= params.arrive_radius {
        agent.arrivals += 1;
        let key = u64::from(index);
        agent.goal_x = rng.f64(tick * 2, key) * params.size;
        agent.goal_y = rng.f64(tick * 2 + 1, key) * params.size;
    } else {
        let step = (params.speed * dt).min(distance);
        agent.x += dx / distance * step;
        agent.y += dy / distance * step;
    }
}

/// Builds the simulation of an arena with `threads` worker threads.
///
/// # Errors
/// If the simulation or the agents cannot be created.
pub fn build(params: &ArenaParams, seed: u64, threads: usize) -> Result<Simulation> {
    let mut sim = Simulation::new(SimConfig {
        seed: Seed::new(seed),
        rate_hz: RATE_HZ,
        threads,
    })?;
    let mut rng = Seed::new(seed).derive(1).rng();
    let agents: Vec<_> = (0..params.agents)
        .map(|_| {
            let (x, y) = (rng.next_f64() * params.size, rng.next_f64() * params.size);
            (Agent {
                x,
                y,
                goal_x: rng.next_f64() * params.size,
                goal_y: rng.next_f64() * params.size,
                arrivals: 0,
            },)
        })
        .collect();
    sim.world.spawn_batch(agents)?;

    let (travel_params, counter) = (*params, CounterRng::new(seed));
    sim.add(System::new("travel", move |ctx| {
        let (dt, tick) = (ctx.dt, ctx.tick);
        ctx.world
            .par_for_each_chunk::<(&mut Agent,)>(ctx.jobs, move |entities, (agents,)| {
                for (entity, agent) in entities.iter().zip(agents.iter_mut()) {
                    travel(agent, entity.index(), tick, dt, &travel_params, counter);
                }
            })
    }));

    let churn = *params;
    sim.add(
        System::new("churn", move |ctx| {
            // Victims are spread evenly over the entities in storage order (a random start, then
            // a fixed stride): no sort and no list of the whole population, which used to take
            // longer than the rest of the tick put together and ran on one thread. They are
            // distinct, so the population stays constant, and the choice is the same on every
            // run because the storage order is.
            let population = ctx.world.len();
            let count = churn.churn.min(population);
            if count == 0 {
                return Ok(());
            }
            let stride = population / count;
            let start = ctx.rng.next_u32() as usize % stride;
            for k in 0..count {
                if let Some(victim) = ctx.world.nth_entity(start + k * stride) {
                    ctx.commands.despawn(victim);
                }
                let (x, y) = (
                    ctx.rng.next_f64() * churn.size,
                    ctx.rng.next_f64() * churn.size,
                );
                ctx.commands.spawn((Agent {
                    x,
                    y,
                    goal_x: x,
                    goal_y: y,
                    arrivals: 0,
                },));
            }
            Ok(())
        })
        .every(32),
    );
    Ok(sim)
}

/// Draws the next scripted input: "send agent number `pick` to this goal".
pub fn scripted_input(rng: &mut Pcg32, params: &ArenaParams) -> Value {
    Value::Struct(vec![
        ("pick".into(), Value::UInt(u64::from(rng.next_u32()))),
        ("goal_x".into(), Value::Float(rng.next_f64() * params.size)),
        ("goal_y".into(), Value::Float(rng.next_f64() * params.size)),
    ])
}

/// Applies an input made by [`scripted_input`]; returns whether it changed an agent. The agent
/// is the one at position `pick` (modulo the population) in storage order, which is the same on
/// every run of the same simulation. (Sorting the whole population by id to pick the n-th made
/// each input cost more than a hundred ticks.)
pub fn apply_input(world: &mut World, input: &Value) -> bool {
    let (Some(Value::UInt(pick)), Some(Value::Float(gx)), Some(Value::Float(gy))) = (
        input.field("pick"),
        input.field("goal_x"),
        input.field("goal_y"),
    ) else {
        return false;
    };
    let population = world.len();
    if population == 0 {
        return false;
    }
    let slot = usize::try_from(*pick % population as u64).unwrap_or(0);
    let Some(entity) = world.nth_entity(slot) else {
        return false;
    };
    world.get_mut::<Agent>(entity).is_some_and(|agent| {
        agent.goal_x = *gx;
        agent.goal_y = *gy;
        true
    })
}

#[cfg(test)]
mod tests {
    use super::{apply_input, build, scripted_input, Agent, ArenaParams};
    use atlas_math::Pcg32;

    fn small() -> ArenaParams {
        ArenaParams {
            agents: 300,
            ..ArenaParams::default()
        }
    }

    fn agents(sim: &atlas_sim::Simulation) -> Vec<Agent> {
        let mut ids: Vec<_> = sim.world.iter_entities().collect();
        ids.sort_unstable();
        ids.into_iter()
            .filter_map(|id| sim.world.get::<Agent>(id).copied())
            .collect()
    }

    #[test]
    fn agents_stay_inside_the_arena_and_reach_goals() {
        let params = small();
        let mut sim = build(&params, 7, 2).unwrap();
        for _ in 0..640 {
            sim.step().unwrap();
        }
        let all = agents(&sim);
        assert_eq!(all.len(), params.agents);
        for a in &all {
            assert!((0.0..=params.size).contains(&a.x), "x {}", a.x);
            assert!((0.0..=params.size).contains(&a.y), "y {}", a.y);
        }
        assert!(all.iter().any(|a| a.arrivals > 0), "nobody reached a goal");
    }

    #[test]
    fn churn_replaces_agents_without_changing_the_population() {
        let params = small();
        let mut sim = build(&params, 3, 1).unwrap();
        for _ in 0..200 {
            sim.step().unwrap();
        }
        assert_eq!(sim.world.len(), params.agents);
    }

    #[test]
    fn an_input_redirects_one_agent_and_the_same_pick_finds_the_same_agent() {
        let params = small();
        let mut a = build(&params, 5, 1).unwrap();
        let mut b = build(&params, 5, 4).unwrap();
        let input = scripted_input(&mut Pcg32::new(9, 0), &params);
        assert!(apply_input(&mut a.world, &input));
        assert!(apply_input(&mut b.world, &input));
        assert_eq!(agents(&a), agents(&b));
        let changed = agents(&a)
            .iter()
            .zip(agents(&build(&params, 5, 1).unwrap()))
            .filter(|(x, y)| **x != *y)
            .count();
        assert_eq!(changed, 1);
    }

    #[test]
    fn a_malformed_input_changes_nothing() {
        let mut sim = build(&small(), 1, 1).unwrap();
        assert!(!apply_input(&mut sim.world, &atlas_reflect::Value::Null));
    }
}

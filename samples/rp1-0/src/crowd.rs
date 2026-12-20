//! The crowd of the sample: agents that walk over a tile map to seeded goals, one rule for all.
//! The map is data of the scene (`Tiles`), the grid comes from it without a bake, and everything
//! an agent does follows from the run's seed and the tick, never from the thread count.

use atlas_core::{AtlasError, Result};
use atlas_nav::{find_paths_batch, Cell, NavGrid, PathResult, Query, QueryLimits, BLOCKED};
use atlas_runtime::project::{reflect, LocalTransform, Project, SimContext, System};
use atlas_runtime::scene_draw::Look;
use atlas_runtime::SceneId;

/// The crowd: how many agents, how they walk, and what became of their goals so far.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Crowd {
    /// Agents made on the first tick.
    pub agents: u32,
    /// Goals each agent walks to, one after the other.
    pub goals: u32,
    /// Metres per second on open ground.
    pub speed: f64,
    /// Paths searched in one tick at most; the other agents that need one wait their turn.
    pub plans_per_tick: u32,
    /// Goals reached so far.
    pub reached: u32,
    /// Goals no way led to so far.
    pub unreachable: u32,
    /// Agents that have settled all their goals.
    pub resting: u32,
}
reflect!(Crowd {
    agents: u32,
    goals: u32,
    speed: f64,
    plans_per_tick: u32,
    reached: u32[default(0)],
    unreachable: u32[default(0)],
    resting: u32[default(0)],
});

/// The tile map as text, one letter a tile: `#` wall, `.` open ground, `~` mud.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tiles {
    /// Metres along a side of a tile.
    pub size: f64,
    /// The rows from the origin along z, each along x.
    pub rows: Vec<String>,
}
reflect!(Tiles {
    size: f64,
    rows: Vec<String>,
});

/// One walker.
#[derive(Clone, Debug)]
pub struct Agent {
    /// The tile it walks to.
    pub goal: Cell,
    /// Goals it reached.
    pub reached: u32,
    /// Goals no way led to.
    pub unreachable: u32,
    /// The tiles still to walk, the next one last; `None` while it needs a path.
    path: Option<Vec<Cell>>,
}

impl Agent {
    /// Goals settled, reached or not.
    fn settled(&self) -> u32 {
        self.reached + self.unreachable
    }
}

/// The grid of the tile map, and its open tiles to draw starts and goals from.
pub struct Map {
    grid: NavGrid,
    open: Vec<Cell>,
}

impl Map {
    /// The grid of `tiles`.
    ///
    /// # Errors
    /// Rows of different lengths, a letter that is no tile, no open tile, or a size the grid
    /// refuses (`ATL-NAV-0001`).
    pub fn new(tiles: &Tiles) -> Result<Self> {
        let wrong = |what: String| AtlasError::InvalidArgument(format!("the tile map: {what}"));
        let width = tiles.rows.first().map_or(0, String::len);
        let mut costs = Vec::new();
        for (z, row) in tiles.rows.iter().enumerate() {
            if row.len() != width {
                return Err(wrong(format!(
                    "row {z} has {} tiles, not {width}",
                    row.len()
                )));
            }
            for letter in row.chars() {
                costs.push(match letter {
                    '#' => BLOCKED,
                    '.' => 1,
                    '~' => 3,
                    other => return Err(wrong(format!("`{other}` is not a tile"))),
                });
            }
        }
        let side = |n: usize| u32::try_from(n).map_err(|_| wrong("too large".to_owned()));
        let (width, height) = (side(width)?, side(tiles.rows.len())?);
        let origin = LocalTransform::default().0.translation;
        let grid = NavGrid::from_cells(origin, tiles.size, width, height, costs)?;
        let open: Vec<Cell> = (0..width * height)
            .map(|i| grid.cell_at(i))
            .filter(|&cell| grid.cost(cell) != Some(BLOCKED))
            .collect();
        if open.is_empty() {
            return Err(wrong("no open tile".to_owned()));
        }
        Ok(Self { grid, open })
    }

    /// The open tile a random number names.
    fn pick(&self, number: u32) -> Cell {
        self.open[number as usize % self.open.len()]
    }
}

/// The project's components and systems.
pub fn setup(project: &mut Project) {
    project.register::<Crowd>().register::<Tiles>();
    project.add(System::new("crowd", |ctx| {
        if ctx.resources.get::<Map>().is_none() {
            return make_world(ctx);
        }
        plan(ctx)?;
        walk(ctx)
    }));
}

/// A box of colour `rgb` and size `size`, metres.
fn look(rgb: [f64; 3], size: [f64; 3]) -> Look {
    Look {
        r: rgb[0],
        g: rgb[1],
        b: rgb[2],
        sx: size[0],
        sy: size[1],
        sz: size[2],
        shape: "cuboid".to_owned(),
    }
}

/// The first tick: the grid, the walls and the mud to see, and the agents on seeded tiles. Each
/// carries its `Look`, which the run draws.
fn make_world(ctx: &mut SimContext<'_>) -> Result<()> {
    let mut data = None;
    ctx.world
        .for_each::<(&Crowd, &Tiles)>(|_, (crowd, tiles)| {
            data = Some((crowd.clone(), tiles.clone()));
        })?;
    let Some((crowd, tiles)) = data else {
        return Ok(());
    };
    let map = Map::new(&tiles)?;
    let at = |cell| {
        let mut place = LocalTransform::default();
        place.0.translation = map.grid.center_of(cell);
        place
    };
    let wall = look([0.7, 0.7, 0.67], [1.0, 1.5, 1.0]);
    let mud = look([0.3, 0.2, 0.12], [1.0, 0.04, 1.0]);
    for (cost, piece) in [(BLOCKED, wall), (3, mud)] {
        let cells = (0..map.grid.width() * map.grid.height()).map(|i| map.grid.cell_at(i));
        let cells = cells.filter(|&cell| map.grid.cost(cell) == Some(cost));
        ctx.world
            .spawn_batch(cells.map(|cell| (at(cell), piece.clone())))?;
    }
    let agent_look = look([0.9, 0.45, 0.15], [0.5, 0.8, 0.5]);
    let rng = &mut ctx.rng;
    ctx.world.spawn_batch((0..crowd.agents).map(|i| {
        let start = map.pick(rng.next_u32());
        let agent = Agent {
            goal: map.pick(rng.next_u32()),
            reached: 0,
            unreachable: 0,
            path: None,
        };
        let id = SceneId(format!("ent_agent{i:04}"));
        (id, agent, at(start), agent_look.clone())
    }))?;
    ctx.resources.insert(map);
    Ok(())
}

/// Finds the paths of the first agents in line, at most `plans_per_tick` of them: all at once
/// would take many ticks' time. A goal no way leads to is counted, and the next one drawn.
fn plan(ctx: &mut SimContext<'_>) -> Result<()> {
    let Some(map) = ctx.resources.get::<Map>() else {
        return Ok(());
    };
    let (mut goals, mut most) = (0, 0);
    ctx.world.for_each::<(&Crowd,)>(|_, (crowd,)| {
        (goals, most) = (crowd.goals, crowd.plans_per_tick as usize);
    })?;
    let (mut line, mut queries) = (Vec::new(), Vec::new());
    ctx.world
        .for_each::<(&Agent, &LocalTransform)>(|entity, (agent, place)| {
            if line.len() < most && agent.path.is_none() && agent.settled() < goals {
                if let Some(from) = map.grid.cell_of(place.0.translation) {
                    line.push(entity);
                    queries.push(Query {
                        from,
                        to: agent.goal,
                    });
                }
            }
        })?;
    let paths = find_paths_batch(ctx.jobs, &map.grid, &queries, &QueryLimits::default())?;
    for (entity, path) in line.into_iter().zip(paths) {
        let Some(agent) = ctx.world.get_mut::<Agent>(entity) else {
            continue;
        };
        if let PathResult::Found(mut path) = path {
            path.reverse();
            agent.path = Some(path);
        } else {
            agent.unreachable += 1;
            agent.goal = map.pick(ctx.rng.next_u32());
        }
    }
    Ok(())
}

/// Every agent with a path goes on along it, slower where a tile costs more; one at its goal
/// counts it and draws the next. Then the crowd's counts.
fn walk(ctx: &mut SimContext<'_>) -> Result<()> {
    let Some(map) = ctx.resources.get::<Map>() else {
        return Ok(());
    };
    let (mut goals, mut speed) = (0, 0.0);
    ctx.world.for_each::<(&Crowd,)>(|_, (crowd,)| {
        (goals, speed) = (crowd.goals, crowd.speed);
    })?;
    let (mut reached, mut unreachable, mut resting) = (0, 0, 0);
    let (dt, rng) = (ctx.dt, &mut ctx.rng);
    ctx.world
        .for_each::<(&mut Agent, &mut LocalTransform)>(|_, (agent, place)| {
            if let Some(path) = &mut agent.path {
                let place = &mut place.0.translation;
                let mut time = dt;
                while let Some(&cell) = path.last() {
                    let way = map.grid.center_of(cell) - *place;
                    let cost = map.grid.cost(cell).unwrap_or(1);
                    let needed = way.length() * f64::from(cost) / speed;
                    if needed > time {
                        *place += way * (time / needed);
                        break;
                    }
                    time -= needed;
                    *place = map.grid.center_of(cell);
                    path.pop();
                }
                if path.is_empty() {
                    agent.path = None;
                    agent.reached += 1;
                    if agent.settled() < goals {
                        agent.goal = map.pick(rng.next_u32());
                    }
                }
            }
            reached += agent.reached;
            unreachable += agent.unreachable;
            resting += u32::from(agent.settled() == goals);
        })?;
    ctx.world.for_each::<(&mut Crowd,)>(|_, (crowd,)| {
        (crowd.reached, crowd.unreachable, crowd.resting) = (reached, unreachable, resting);
    })
}

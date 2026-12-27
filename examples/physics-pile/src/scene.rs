//! The pile: a ground and cubes in a world of either physics engine, stepped at a fixed rate.

use std::time::{Duration, Instant};

use atlas_core::Result;
use atlas_jobs::JobSystem;
use atlas_math::{Quat, Transform, Vec3};
use atlas_physics::own::OwnBackend;
use atlas_physics::rapier::{RapierBackend, PARALLEL};
use atlas_physics::{
    BodyDesc, BodyId, BodyKind, FixedStep, PhysicsBackend, PhysicsSettings, Shape,
};
use atlas_platform::{InputState, Key};

/// Half the side of a cube, metres.
pub const HALF: f64 = 0.5;
/// Half the thickness of the ground, whose top is at height 0.
pub const GROUND_THICK: f64 = 0.5;
/// From one cube of the start to the next: no two touch, however they are turned.
const SPACING: f64 = 1.75;
/// The most steps of one frame: a slow machine shows a slower fall and never falls behind.
const MAX_STEPS: u16 = 4;

/// Who steps the world.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Engine {
    Own,
    Rapier,
}

impl Engine {
    pub fn other(self) -> Self {
        match self {
            Self::Own => Self::Rapier,
            Self::Rapier => Self::Own,
        }
    }

    fn world(self, threads: usize) -> Result<Box<dyn PhysicsBackend>> {
        let settings = PhysicsSettings::default();
        Ok(match self {
            Self::Own => Box::new(OwnBackend::new(settings)?),
            Self::Rapier => Box::new(RapierBackend::with_threads(settings, threads)?),
        })
    }
}

/// A cube of the pile: where it was before the last step, and where it is.
#[derive(Clone, Copy, Debug)]
pub struct Cube {
    id: BodyId,
    pub before: (Vec3, Quat),
    pub now: (Vec3, Quat),
    pub asleep: bool,
}

/// What the title bar tells.
#[derive(Clone, Copy, Debug)]
pub struct Figures {
    /// The mean time of the last steps.
    pub step_ms: f64,
    pub awake: usize,
    pub asleep: usize,
    /// The threads a step runs on.
    pub threads: usize,
}

pub struct Scene {
    engine: Engine,
    world: Box<dyn PhysicsBackend>,
    /// The pool our engine is lent for each step; Rapier has its own.
    jobs: JobSystem,
    clock: FixedStep,
    /// How far the frame is from the last step to the next, 0 to 1.
    between: f64,
    cubes: Vec<Cube>,
    /// The cubes of the start.
    start: usize,
    /// A moving mean of the time of a step, milliseconds.
    step_ms: f64,
}

impl Scene {
    pub fn new(engine: Engine, cubes: usize, threads: usize) -> Result<Self> {
        let mut scene = Self {
            engine,
            world: engine.world(threads)?,
            jobs: JobSystem::new(threads)?,
            clock: FixedStep::new(MAX_STEPS)?,
            between: 0.0,
            cubes: Vec::new(),
            start: cubes,
            step_ms: 0.0,
        };
        scene.fill()?;
        Ok(scene)
    }

    /// Starts again with the cubes of the start, on `engine`.
    pub fn start(&mut self, engine: Engine) -> Result<()> {
        self.engine = engine;
        self.world = engine.world(self.jobs.threads())?;
        self.clock = FixedStep::new(MAX_STEPS)?;
        self.between = 0.0;
        self.cubes.clear();
        self.step_ms = 0.0;
        self.fill()
    }

    /// The ground and the block of cubes in the air over it.
    fn fill(&mut self) -> Result<()> {
        let half = self.ground_half();
        let slab = Shape::Box {
            half_extents: Vec3::new(half, GROUND_THICK, half),
        };
        let below = Vec3::new(0.0, -GROUND_THICK, 0.0);
        self.world
            .add_body(&BodyDesc::new(BodyKind::Static, slab, below))?;
        self.add_cubes(self.start, 2.0)
    }

    /// Does what the keys pressed in this frame ask: Space a layer, R again, B the other engine.
    pub fn press(&mut self, input: &InputState) -> Result<()> {
        if input.key_just_pressed(Key::Space) {
            self.drop_layer()?;
        }
        if input.key_just_pressed(Key::Char('R')) {
            self.start(self.engine)?;
        }
        if input.key_just_pressed(Key::Char('B')) {
            self.start(self.engine.other())?;
        }
        Ok(())
    }

    /// Drops a layer as wide as the start from above every cube.
    pub fn drop_layer(&mut self) -> Result<()> {
        let top = self.cubes.iter().map(|c| c.now.0.y).fold(0.0, f64::max);
        let side = self.side() as usize;
        self.add_cubes(side * side, top + 2.0 * SPACING)
    }

    /// Adds `count` cubes in layers from the height `low` up, each turned another way.
    fn add_cubes(&mut self, count: usize, low: f64) -> Result<()> {
        let side = self.side();
        let middle = f64::from(side - 1) / 2.0;
        let places = (0_u32..).flat_map(|y| {
            (0..side).flat_map(move |z| (0..side).map(move |x| [x, y, z].map(f64::from)))
        });
        for [x, y, z] in places.take(count) {
            let turn = 0.7 * x + 1.3 * y + 2.1 * z;
            let axis = Vec3::new(turn.sin(), 0.5, turn.cos()).normalize();
            let rotation = Quat::from_axis_angle(axis, turn);
            let at = Vec3::new(x - middle, y, z - middle) * SPACING + low * Vec3::Y;
            let shape = Shape::Box {
                half_extents: Vec3::splat(HALF),
            };
            let mut desc = BodyDesc::new(BodyKind::Dynamic, shape, at);
            desc.rotation = rotation;
            let id = self.world.add_body(&desc)?;
            let pose = (at, rotation);
            self.cubes.push(Cube {
                id,
                before: pose,
                now: pose,
                asleep: false,
            });
        }
        Ok(())
    }

    /// Runs the steps that `delta` makes due, and says how many. What a slow frame leaves over
    /// is dropped.
    pub fn advance(&mut self, delta: Duration) -> Result<u32> {
        let due = self
            .clock
            .advance(delta.as_secs_f64(), self.world.settings().dt)?;
        for _ in 0..due.steps {
            let from = Instant::now();
            self.world.step_on(&self.jobs)?;
            let ms = from.elapsed().as_secs_f64() * 1e3;
            self.step_ms += (ms - self.step_ms) * if self.step_ms > 0.0 { 0.1 } else { 1.0 };
            for cube in &mut self.cubes {
                let state = self.world.body(cube.id)?;
                cube.before = cube.now;
                cube.now = (state.position, state.rotation);
                cube.asleep = state.sleeping;
            }
        }
        self.between = due.alpha;
        Ok(due.steps)
    }

    pub fn engine(&self) -> Engine {
        self.engine
    }

    /// The cubes along one side of the block of the start.
    pub fn side(&self) -> u32 {
        let holds = |side: &u32| (*side as usize).pow(3) >= self.start;
        (1..=u32::from(u16::MAX)).find(holds).unwrap_or(1)
    }

    /// Half the side of the ground: wide enough for the pile and many layers more.
    pub fn ground_half(&self) -> f64 {
        60.0_f64.max(f64::from(self.side()) * 6.0)
    }

    pub fn cubes(&self) -> &[Cube] {
        &self.cubes
    }

    pub fn figures(&self) -> Figures {
        let asleep = self.cubes.iter().filter(|c| c.asleep).count();
        Figures {
            step_ms: self.step_ms,
            awake: self.cubes.len() - asleep,
            asleep,
            threads: if self.engine == Engine::Own || PARALLEL {
                self.jobs.threads()
            } else {
                1
            },
        }
    }

    /// Where `cube` is drawn: between its last two steps, so it moves smoothly at any frame rate.
    pub fn pose(&self, cube: &Cube) -> Transform {
        Transform {
            translation: cube.before.0.lerp(cube.now.0, self.between),
            rotation: cube.before.1.slerp(cube.now.1, self.between),
            ..Transform::default()
        }
    }
}

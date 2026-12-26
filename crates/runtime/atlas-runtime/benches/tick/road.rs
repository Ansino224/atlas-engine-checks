//! The whole road of a drawn entity, from what moves it to the bytes the graphics card gets, each
//! stage timed alone in the same run: the mover (a native system or a script), the transforms,
//! the rest of the tick, the extraction, the interpolation of two pictures (with its draw list:
//! what the cameras of the frame see) and the instances (checks, culling, runs and bytes, on the
//! null renderer), both with every entity in view and with one in ten.
//!
//! A case is named `road/<entities>/<what moves>/<who moves it>`. `cargo bench -p atlas-runtime
//! --bench tick` runs those of 10 000 and 100 000 entities before the other benchmarks. A filter
//! that starts with `road` runs only the cases whose name has it, and is the one way to those of
//! 1 000 000: `cargo bench -p atlas-runtime --bench tick -- road/1000000`. `ATLAS_BENCH_THREADS`
//! sets the worker threads (else the engine's own count).

use std::time::{Duration, Instant};

use atlas_ecs::Entity;
use atlas_math::{Real, Transform, Vec3};
use atlas_reflect::reflect;
use atlas_render::{Camera, DrawItem, Light, MeshData, NullRenderer, PictureCull, RenderBackend};
use atlas_rhi::TextureFormat;
use atlas_runtime::{Project, Renderable, SceneId, SimHost, Simulation, Snapshot};
use atlas_scene::{LocalTransform, WorldMatrix, PROPAGATE_SYSTEM};
use atlas_sim::System;

use crate::Folder;

const SIZES: [usize; 3] = [10_000, 100_000, 1_000_000];
/// The largest case a run without a filter takes.
const DEFAULT_MOST: usize = 100_000;
const NATIVE: &str = "bench.mover";
/// Metres per second along x.
const SPEED: f64 = 1.0;
const SCRIPT: &str = "void tick(const RoadMover& m, LocalTransform& t) {\n    \
                      if (m.speed != 0.0) { t.translation.x += m.speed * dt(); }\n}\n";
const STAGES: [&str; 8] = [
    "mover",
    "transforms",
    "rest",
    "extract",
    "interp.all",
    "interp.tenth",
    "inst.all",
    "inst.tenth",
];

/// What every entity of the road has, still or not, so all of them share their chunks.
#[derive(Clone, Debug, Default, PartialEq)]
struct RoadMover {
    speed: f64,
}
reflect!(RoadMover { speed: f64 });

#[derive(Clone, Copy, Debug, PartialEq)]
enum Moving {
    Nothing,
    /// One in a hundred, spread over every chunk.
    Scattered,
    /// One in a hundred, side by side.
    Grouped,
    Everything,
}

impl Moving {
    const ALL: [Self; 4] = [
        Self::Nothing,
        Self::Scattered,
        Self::Grouped,
        Self::Everything,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Nothing => "none",
            Self::Scattered => "scattered",
            Self::Grouped => "grouped",
            Self::Everything => "all",
        }
    }

    /// Whether entity `i` of `n` moves.
    fn has(self, i: usize, n: usize) -> bool {
        match self {
            Self::Nothing => false,
            Self::Scattered => i.is_multiple_of(100),
            Self::Grouped => i < n / 100,
            Self::Everything => true,
        }
    }
}

/// The entities the native system moves; `None`: every one, chunk by chunk.
struct Picked(Option<Vec<Entity>>);

/// Runs the cases the arguments ask for. Returns whether the other benchmarks run too.
pub fn run(arguments: &[String]) -> bool {
    let has = |flag: &str| arguments.iter().any(|a| a == flag);
    // `cargo test` runs a benchmark program without `--bench`, to see that it starts.
    if !has("--bench") || has("--list") {
        return true;
    }
    let filters: Vec<&String> = arguments.iter().filter(|a| !a.starts_with('-')).collect();
    let asked: Vec<&&String> = filters.iter().filter(|f| f.starts_with("road")).collect();
    if asked.is_empty() && !filters.is_empty() {
        return true;
    }
    let (first, last) = ("median ms (ns an entity)", "in view");
    print!("{first:<32}");
    for stage in STAGES {
        print!("{stage:>18}");
    }
    println!("{last:>18}");
    for n in SIZES {
        for moving in Moving::ALL {
            for scripted in [false, true] {
                let who = if scripted { "script" } else { "native" };
                let name = format!("road/{n}/{}/{who}", moving.name());
                let wanted = if asked.is_empty() {
                    n <= DEFAULT_MOST
                } else {
                    asked.iter().any(|f| name.contains(f.as_str()))
                        && (n <= DEFAULT_MOST || asked.iter().any(|f| f.contains("1000000")))
                };
                if wanted && case(&name, n, moving, scripted).is_none() {
                    println!("{name:<32}does not run");
                }
            }
        }
    }
    asked.is_empty()
}

/// Times one case and prints its line.
fn case(name: &str, n: usize, moving: Moving, scripted: bool) -> Option<()> {
    let samples = (1_000_000 / n).clamp(5, 20);
    let (mut host, last) = host(n, moving, scripted)?;
    let mut null = renderer()?;
    let light = light();
    let cameras = [overview(n), tenth(n)];
    let start = x_of(&host, last)?;
    let mut times: [Vec<Duration>; STAGES.len()] = std::array::from_fn(|_| Vec::new());
    let mut earlier = host.extract();
    let mut items: Vec<DrawItem> = Vec::new();
    let mut layers = Vec::new();
    let mut in_view = [0_usize; 2];
    // The first ticks grow the buffers and are not counted.
    for sample in 0..samples + 2 {
        let mut stages = [Duration::ZERO; STAGES.len()];
        let mut at = Instant::now();
        let stepped = host.sim_mut().step_observed_named(&mut |system, _| {
            let stage = match system {
                PROPAGATE_SYSTEM => 1,
                _ if system == NATIVE || system.starts_with("script:") => 0,
                _ => 2,
            };
            stages[stage] += at.elapsed();
            at = Instant::now();
        });
        stages[2] += at.elapsed();
        stepped.ok()?;
        let at = Instant::now();
        let later = host.extract();
        stages[3] = at.elapsed();
        for (view, (camera, seen)) in cameras.iter().zip(&mut in_view).enumerate() {
            let at = Instant::now();
            let between = Snapshot::interpolate(&earlier, &later, 0.5);
            let mut cull = PictureCull::default();
            cull.add_view(camera, 1.0, u32::MAX);
            between.fill_seen(&cull, &cube, &mut items, &mut layers);
            stages[4 + view] = at.elapsed();
            let at = Instant::now();
            let drawn = null.render(camera, &light, &items, [0.0; 4]).ok()?;
            stages[6 + view] = at.elapsed();
            *seen = drawn.instances;
        }
        earlier = later;
        if sample >= 2 {
            for (all, one) in times.iter_mut().zip(stages) {
                all.push(one);
            }
        }
    }
    let moved = x_of(&host, last)? > start;
    if moved != (moving == Moving::Everything) {
        println!("{name}: the entities did not move as asked");
        return None;
    }
    print!("{name:<32}");
    for all in &mut times {
        all.sort_unstable();
        let median = all.get(all.len() / 2)?.as_secs_f64();
        let one = median * 1.0e9 / n as f64;
        let cell = format!("{:.3} ({one:.1})", median * 1.0e3);
        print!("{cell:>18}");
    }
    let cell = format!("{}, {}", in_view[0], in_view[1]);
    println!("{cell:>18}");
    Some(())
}

/// The world x of `entity`.
fn x_of(host: &SimHost, entity: Entity) -> Option<f64> {
    let matrix = host.sim().world.get::<WorldMatrix>(entity)?;
    Some(matrix.0.w_axis.x)
}

/// The side of the square grid of `n` entities, two metres apart.
fn side(n: usize) -> f64 {
    (n as f64).sqrt().ceil()
}

fn place(i: usize, side: f64) -> Transform {
    let i = i as f64;
    Transform {
        translation: Vec3::new((i % side) * 2.0, 0.5, (i / side).floor() * 2.0),
        ..Transform::default()
    }
}

/// The bench project with `n` drawn entities on a grid and what moves them, stepped twice; and
/// the last entity, which only moves when every one does.
fn host(n: usize, moving: Moving, scripted: bool) -> Option<(SimHost, Entity)> {
    let threads = std::env::var("ATLAS_BENCH_THREADS").ok();
    let threads = threads.and_then(|t| t.parse::<usize>().ok());
    let tag = format!("road-{n}-{}-{scripted}", moving.name());
    let folder = Folder::new(&tag, scripted.then_some(SCRIPT))?;
    let mut host = folder.host(|project: &mut Project| {
        project.register::<RoadMover>();
        if !scripted {
            project.add(native());
        }
        if let Some(threads) = threads {
            project.threads(threads);
        }
    })?;
    let sim = host.sim_mut();
    let side = side(n);
    let rows = (0..n).map(|i| {
        let local = place(i, side);
        let speed = if moving.has(i, n) { SPEED } else { 0.0 };
        (
            SceneId(format!("ent_d{i:07}")),
            LocalTransform(local),
            WorldMatrix(local.matrix()),
            Renderable {
                mesh: 0,
                color: [1.0; 4],
            },
            RoadMover { speed },
        )
    });
    let entities = sim.world.spawn_batch(rows).ok()?;
    let last = *entities.last()?;
    sim.resources.insert(Picked(match moving {
        Moving::Everything => None,
        _ => Some(
            (0..n)
                .zip(&entities)
                .filter(|(i, _)| moving.has(*i, n))
                .map(|(_, e)| *e)
                .collect(),
        ),
    }));
    for _ in 0..2 {
        if let Err(error) = sim.step() {
            eprintln!("{tag} does not step: {error}");
            return None;
        }
    }
    Some((host, last))
}

/// The system that moves the picked entities, on one thread.
fn native() -> System {
    System::new(NATIVE, |ctx| {
        let step = Vec3::X * (SPEED * ctx.dt);
        let Some(Picked(picked)) = ctx.resources.get::<Picked>() else {
            return Ok(());
        };
        let world = &mut *ctx.world;
        match picked {
            None => {
                world.for_each_chunk::<(&RoadMover, &mut LocalTransform)>(|_, (_, locals)| {
                    for local in locals {
                        local.0.translation += step;
                    }
                })?;
            }
            Some(picked) => {
                for &entity in picked {
                    if let Some(local) = world.get_mut::<LocalTransform>(entity) {
                        local.0.translation += step;
                    }
                }
            }
        }
        Ok(())
    })
}

fn light() -> Light {
    Light {
        direction: Vec3::new(-0.3, -1.0, -0.2),
        ambient: 0.2,
    }
}

/// A camera high above the middle of the grid looking down, seeing all of it.
fn overview(n: usize) -> Camera {
    let middle = side(n);
    Camera::looking_at(
        Vec3::new(middle, middle * 2.0, middle + 1.0),
        Vec3::new(middle, 0.0, middle),
        Vec3::Y,
    )
}

/// A camera that looks straight down on the middle of the grid and sees a tenth of it.
fn tenth(n: usize) -> Camera {
    let middle = side(n);
    Camera {
        ortho_height: Some(2.0 * middle * 0.1_f64.sqrt()),
        ..Camera::looking_at(
            Vec3::new(middle, 100.0, middle),
            Vec3::new(middle, 0.0, middle),
            Vec3::Z,
        )
    }
}

/// The bounding sphere of the mesh the entities name.
fn cube(mesh: usize) -> Option<(Vec3, Real)> {
    (mesh == 0).then_some((Vec3::ZERO, 0.75_f64.sqrt()))
}

/// A null renderer with the mesh the entities name.
fn renderer() -> Option<NullRenderer> {
    let mut null = NullRenderer::new(TextureFormat::Rgba8UnormSrgb);
    null.add_mesh(&MeshData::cuboid([0.5; 3])).ok()?;
    Some(null)
}

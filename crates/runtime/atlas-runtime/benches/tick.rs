//! Runtime cost against the number of entities (audit 2026-11-28, O2 to O4): one project tick
//! (the project's physics, propagation and a following camera), the extract step, and the
//! interpolation of two snapshots, at 10 000 and 100 000 drawn entities that do not change.
//! `tick_bodies` adds one static body per ten entities, and `tick_pile` is a tick of a pile of boxes
//! that never sleep, its bodies written back every tick. Before them the cases of `tick/road.rs`:
//! entities that move, stage by stage from the system that moves them to the instance bytes; and
//! those of [`rest`]: a tick of bodies at rest, a hundredth of them moving and all of them moving,
//! the solver's step apart from ours. Run with `cargo bench -p atlas-runtime --bench tick`, and
//! only the cases of `rest` with a filter that starts so: `-- rest/100000`.

#[path = "tick/road.rs"]
mod road;

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use atlas_math::{Mat4, Transform, Vec3};
use atlas_runtime::physics::PHYSICS_SYSTEM;
use atlas_runtime::{
    run_project, Collider, Physics, Project, Renderable, RigidBody, SceneId, SimHost, Simulation,
    Snapshot,
};
use atlas_scene::{LocalTransform, WorldMatrix};

const SIZES: [usize; 2] = [10_000, 100_000];

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if road::run(&arguments) && rest(&arguments) {
        divan::main();
    }
}

const SCENE: &str = "//! atlas scene 1\n{ entities: [\n\
  { id: \"ent_player1\", transform: { position: [0.0, 0.0, 0.0] } },\n\
  { id: \"ent_camera1\", transform: { position: [0.0, 3.0, 6.0] }, \
    Camera: { priority: 1, fov_y: 60.0, near: 0.1, far: 1000.0, ortho_height: 0.0 },\n\
    CameraFollow: { target: \"ent_player1\", offset: { x: 0.0, y: 3.0, z: 6.0 }, half_life: 0.15 } },\n\
  { id: \"ent_floor\", transform: { position: [0.0, -0.5, 0.0] }, RigidBody: { kind: \"static\", ccd: false },\n\
    Collider: { shape: \"box\", half_extents: { x: 50.0, y: 0.5, z: 50.0 }, radius: 0.0, half_height: 0.0, \
    boxes: [], friction: 0.5, restitution: 0.0, density: 1000.0 } },\n\
  { id: \"ent_crate1\", transform: { position: [0.0, 2.0, 0.0] }, RigidBody: { kind: \"dynamic\", ccd: false },\n\
    Collider: { shape: \"box\", half_extents: { x: 0.5, y: 0.5, z: 0.5 }, radius: 0.0, half_height: 0.0, \
    boxes: [], friction: 0.5, restitution: 0.0, density: 1000.0 } },\n\
] }\n";

/// A project folder in the temporary directory, removed on drop.
struct Folder(PathBuf);

impl Folder {
    /// The bench project, with the script `script` when there is one.
    fn new(tag: &str, script: Option<&str>) -> Option<Self> {
        let dir =
            std::env::temp_dir().join(format!("atlas-runtime-bench-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scenes")).ok()?;
        std::fs::write(
            dir.join("project.atl"),
            "//! atlas project 1\n{ name: \"bench\", engine_api: \"0.1..0.2\", trust: \"full\", \
             entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
        )
        .ok()?;
        std::fs::write(dir.join("settings.atl"), "//! atlas settings 1\n{}\n").ok()?;
        std::fs::write(dir.join("scenes/main.atl"), SCENE).ok()?;
        if let Some(script) = script {
            std::fs::create_dir_all(dir.join("scripts")).ok()?;
            std::fs::write(dir.join("scripts/move.as"), script).ok()?;
        }
        Some(Self(dir))
    }

    /// The project loaded with what `setup` adds, not stepped yet.
    fn host(&self, setup: impl FnOnce(&mut Project)) -> Option<SimHost> {
        let run = run_project(&self.0, setup);
        if let Err(error) = &run {
            eprintln!("the bench project does not load: {error}");
        }
        Some(run.ok()?.into_host())
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn place(i: usize) -> Transform {
    let i = i as f64;
    Transform {
        translation: Vec3::new((i % 300.0) * 2.0, 1.0, (i / 300.0).floor() * 2.0),
        ..Transform::default()
    }
}

/// The bench project with `n` drawn entities (and `bodies` of them static bodies), stepped
/// twice so the bodies exist and the first-tick work is done.
fn host(n: usize, bodies: usize) -> Option<SimHost> {
    let folder = Folder::new(&format!("{n}-{bodies}"), None)?;
    let mut host = folder.host(|_| {})?;
    let world = &mut host.sim_mut().world;
    let drawn = |i: usize| {
        (
            SceneId(format!("ent_d{i:05}")),
            LocalTransform(place(i)),
            WorldMatrix(place(i).matrix()),
            Renderable {
                mesh: 0,
                color: [1.0, 1.0, 1.0, 1.0],
            },
        )
    };
    world.spawn_batch((bodies..n).map(drawn)).ok()?;
    world
        .spawn_batch((0..bodies).map(|i| {
            let (id, local, matrix, look) = drawn(i);
            (
                id,
                local,
                matrix,
                look,
                RigidBody::default(),
                Collider::default(),
            )
        }))
        .ok()?;
    let dt = host.sim().step_seconds();
    for _ in 0..2 {
        if let Err(error) = host.step(dt) {
            eprintln!("the bench project does not step: {error}");
            return None;
        }
    }
    Some(host)
}

#[divan::bench(args = SIZES, sample_count = 10, sample_size = 1)]
fn tick(bencher: divan::Bencher<'_, '_>, n: usize) {
    let Some(mut host) = host(n, 0) else {
        return;
    };
    let dt = host.sim().step_seconds();
    bencher.bench_local(|| host.step(dt));
}

#[divan::bench(args = SIZES, sample_count = 10, sample_size = 1)]
fn tick_bodies(bencher: divan::Bencher<'_, '_>, n: usize) {
    let Some(mut host) = host(n, n / 10) else {
        return;
    };
    let dt = host.sim().step_seconds();
    bencher.bench_local(|| host.step(dt));
}

/// The pile, `n` boxes in layers of ten by ten, after `ticks` ticks.
fn pile(n: usize, ticks: u32) -> Option<SimHost> {
    let mut host = host(0, 0)?;
    let boxes = (0..n).map(|i| {
        let (x, y, z) = (i % 10, i / 100, i / 10 % 10);
        let at = Vec3::new(x as f64, 4.0 + y as f64, z as f64);
        (
            SceneId(format!("ent_p{i:05}")),
            LocalTransform(Transform {
                translation: at * 1.01,
                ..Transform::default()
            }),
            RigidBody {
                can_sleep: false,
                ..RigidBody::default()
            },
            Collider::default(),
        )
    });
    host.sim_mut().world.spawn_batch(boxes).ok()?;
    let dt = host.sim().step_seconds();
    for _ in 0..ticks {
        host.step(dt).ok()?;
    }
    Some(host)
}

#[divan::bench(args = [100, 1_000], sample_count = 100, sample_size = 1)]
fn tick_pile(bencher: divan::Bencher<'_, '_>, n: usize) {
    let Some(mut host) = pile(n, 120) else {
        return;
    };
    let dt = host.sim().step_seconds();
    bencher.bench_local(|| host.step(dt));
}

#[divan::bench(args = SIZES, sample_count = 10, sample_size = 1)]
fn extract(bencher: divan::Bencher<'_, '_>, n: usize) {
    let Some(host) = host(n, 0) else {
        return;
    };
    bencher.bench_local(|| host.extract());
}

#[divan::bench(args = SIZES, sample_count = 10, sample_size = 1)]
fn interpolate(bencher: divan::Bencher<'_, '_>, n: usize) {
    let Some(mut host) = host(n, 0) else {
        return;
    };
    let earlier = host.extract();
    let world = &mut host.sim_mut().world;
    let moved: Vec<_> = world.iter_entities().collect();
    for entity in moved {
        if let Some(matrix) = world.get_mut::<WorldMatrix>(entity) {
            matrix.0 = Mat4::from_translation(Vec3::X) * matrix.0;
        }
    }
    let later = host.extract();
    bencher.bench_local(|| Snapshot::interpolate(&earlier, &later, 0.5));
}

/// Times the physics of a tick with bodies at rest, one in a hundred moving and all moving.
/// Returns whether the other benchmarks run too.
fn rest(arguments: &[String]) -> bool {
    let has = |flag: &str| arguments.iter().any(|a| a == flag);
    if !has("--bench") || has("--list") {
        return true;
    }
    let filters: Vec<&String> = arguments.iter().filter(|a| !a.starts_with('-')).collect();
    let asked = filters.iter().any(|f| f.starts_with("rest"));
    if !asked && !filters.is_empty() {
        return true;
    }
    println!(
        "fastest and median ms{:>25}{:>22}  hashes of the end",
        "ours", "the solver"
    );
    for n in SIZES {
        for (moving, one_in) in [("none", usize::MAX), ("scattered", 100), ("all", 1)] {
            let name = format!("rest/{n}/{moving}");
            let wanted = filters.is_empty() || filters.iter().any(|f| name.starts_with(f.as_str()));
            if wanted && rest_case(&name, n, one_in).is_none() {
                println!("{name:<24}does not run");
            }
        }
    }
    !asked
}

/// Times one case: `n` boxes on a floor, asleep but for one in `one_in`, which slides through the
/// air. Ours is the physics system of the tick without the solver's step, which is timed in an
/// extra one after each tick.
fn rest_case(name: &str, n: usize, one_in: usize) -> Option<()> {
    let mut host = host(0, 0)?;
    let sim = host.sim_mut();
    let floor = Collider {
        half_extents: Vec3::new(1_000.0, 0.5, 1_000.0),
        ..Collider::default()
    };
    let fixed = RigidBody {
        kind: "static".to_owned(),
        ..RigidBody::default()
    };
    let at = |x: f64, y: f64, z: f64| {
        LocalTransform(Transform {
            translation: Vec3::new(x, y, z),
            ..Transform::default()
        })
    };
    sim.world.spawn((at(0.0, -10.5, 0.0), fixed, floor)).ok()?;
    let moves = |i: usize| i.is_multiple_of(one_in) && one_in < n;
    let rows = (0..n).map(|i| {
        let (x, z) = ((i % 400) as f64 * 2.0, (i / 400) as f64 * 2.0);
        let moves = moves(i);
        let body = RigidBody {
            can_sleep: !moves,
            gravity_scale: if moves { 0.0 } else { 1.0 },
            ..RigidBody::default()
        };
        let y = if moves { 6.0 } else { -9.5 };
        (at(x - 400.0, y, z - 250.0), body, Collider::default())
    });
    let entities = sim.world.spawn_batch(rows).ok()?;
    sim.step().ok()?;
    let physics = sim.resources.get_mut::<Physics>()?;
    let bodies: Option<Vec<_>> = entities.iter().map(|e| physics.body_of(*e)).collect();
    let bodies = bodies?;
    for (_, body) in bodies.iter().enumerate().filter(|(i, _)| moves(*i)) {
        let velocity = Vec3::new(0.5, 0.0, 0.0);
        physics
            .backend_mut()
            .set_velocity(*body, velocity, Vec3::ZERO)
            .ok()?;
    }
    let mut asleep = false;
    for _ in 0..40 {
        for _ in 0..10 {
            sim.step().ok()?;
        }
        let physics = sim.resources.get::<Physics>()?;
        let sleeps = |body: &_| physics.backend().body(*body).is_ok_and(|b| b.sleeping);
        asleep = (0..n).zip(&bodies).all(|(i, b)| sleeps(b) != moves(i));
        if asleep {
            break;
        }
    }
    if !asleep {
        println!("{name}: the bodies do not come to rest");
        return None;
    }
    let (mut ours, mut solver) = (Vec::new(), Vec::new());
    for sample in 0..32 {
        let (mut at, mut all) = (Instant::now(), Duration::ZERO);
        let stepped = sim.step_observed_named(&mut |system, _| {
            if system == PHYSICS_SYSTEM {
                all = at.elapsed();
            }
            at = Instant::now();
        });
        stepped.ok()?;
        let physics = sim.resources.get_mut::<Physics>()?;
        let at = Instant::now();
        physics.backend_mut().step().ok()?;
        let step = at.elapsed();
        // The first ticks after the wait are not counted.
        if sample >= 2 {
            ours.push(all.saturating_sub(step));
            solver.push(step);
        }
    }
    print!("{name:<24}");
    for all in [&mut ours, &mut solver] {
        all.sort_unstable();
        let ms = |d: &Duration| d.as_secs_f64() * 1.0e3;
        let cell = format!("{:.3} {:.3}", ms(all.first()?), ms(all.get(all.len() / 2)?));
        print!("{cell:>22}");
    }
    // Two versions that do the same end in the same places, bit for bit.
    let mut places = DefaultHasher::new();
    for entity in &entities {
        let local = sim.world.get::<LocalTransform>(*entity)?.0;
        let numbers = local.translation.to_array().into_iter();
        for number in numbers.chain(local.rotation.to_array()) {
            number.to_bits().hash(&mut places);
        }
    }
    let state = sim.resources.get::<Physics>()?.state_hash();
    println!("  {state:016x} {:016x}", places.finish());
    Some(())
}
